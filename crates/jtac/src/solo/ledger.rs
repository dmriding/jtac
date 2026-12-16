//! The clone's record (DESIGN.md section 11.11), `<git common dir>/jtac/ledger.jsonl`: one
//! line for each push judged, each run of checks and each reason given. It says what happened
//! and scores no one, and it is read back for the reasons, the order checks run in and the
//! checks that keep failing.

use std::collections::{BTreeMap, BTreeSet};

use super::secrets;
use std::fmt::Write as _;
use std::io::Write as _;

use jtac_checks::diff::{Finding, Rule};
use jtac_checks::{Files, Spec};
use jtac_core::{Outcome, Sha256Digest, Ts};
use serde::{Deserialize, Serialize};

use super::{Secret, Solo, now, out, refuse};
use crate::Printed;
use crate::cli::BecauseArgs;
use crate::output::plain;
use crate::refuse::Refusal;
use crate::repo::{self, Head};

const FILE: &str = "ledger.jsonl";

const V: u32 = 1;

const DAY: i64 = 86_400;

/// How many days a reason holds: the same finding on a branch name used again is a new call.
const REASON_DAYS: i64 = 30;

/// Runs in a row, and the versions of its files they ran on, that make a failure one that
/// keeps failing here.
const RUNS: usize = 3;
const VERSIONS: usize = 2;

/// A check's last runs in the clone, every one failed to its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Streak {
    pub runs: usize,
    /// The versions of the files it reads that they ran on.
    pub versions: usize,
    /// The work trees they ran in.
    pub trees: usize,
}

/// One line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    v: u32,
    pub ts: Ts,
    /// The jtac that wrote it.
    pub jtac: String,
    /// The work tree it ran in.
    pub worktree: String,
    /// The agent-session marker it ran under, when one was set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(flatten)]
    pub what: What,
}

/// What happened.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum What {
    /// A ref the hook judged. Cleared is jtac's word: the remote may refuse it, or the hook
    /// another ref of the same push.
    Push {
        remote: Option<String>,
        remote_ref: String,
        tip: String,
        base: Option<String>,
        cleared: bool,
        ms: u64,
        /// Each check and where it stood.
        checks: BTreeMap<String, String>,
        /// What stopped it: `fence`, `secret`, `failed`, `unproved`, `unsaid`.
        stops: Vec<String>,
        findings: Vec<Asked>,
    },
    /// Checks `jtac check` ran.
    Check {
        commit: String,
        pass: bool,
        ran: Vec<Run>,
        /// What `--before` came to on main's commit: `skipped` where it showed nothing there.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        main: Vec<Run>,
        /// That commit, where `main` holds a run.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<String>,
    },
    /// A reason `jtac because` was given.
    Because {
        /// The branch, or the commit where none was checked out.
        branch: String,
        reason: String,
        findings: Vec<Asked>,
    },
}

/// One run of one check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    pub outcome: Outcome,
    pub ms: u64,
    /// The check as the policy runs it, here and on main, by digest: an edit makes it another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<Sha256Digest>,
    /// The files it read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Files>,
}

impl Run {
    /// A run of `spec` on `files`.
    pub fn of(spec: &Spec, files: Option<Files>, outcome: Outcome, ms: u64) -> Self {
        Self {
            id: spec.id.clone(),
            outcome,
            ms,
            check: jtac_core::canonical_digest(&(&spec.argv, &spec.env, &spec.before_env)).ok(),
            files,
        }
    }
}

/// A finding someone answers for, without the words of it: a message can quote the line it is
/// of, and that line can hold a secret
/// (`the_ledger_never_holds_the_text_of_what_was_found`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub rule: String,
    pub path: String,
    /// What was found there, by digest.
    pub about: Sha256Digest,
}

impl Asked {
    /// The counts in a message move with every edit, and a file that was too long at 812 lines
    /// is not a new one at 815, so they are left out. One in backticks is part of a name.
    pub fn of(f: &Finding) -> Self {
        let count = |part: &str| part.replace(|c: char| c.is_ascii_digit(), "");
        let parts = f.message.split('`').enumerate();
        let words: Vec<String> = parts
            .map(|(i, part)| match i % 2 {
                0 => count(part),
                _ => part.to_owned(),
            })
            .collect();
        Self::about(f, &words.join("`"))
    }

    pub fn secret(s: &Secret) -> Self {
        Self::about(&s.finding, &s.text)
    }

    fn about(f: &Finding, what: &str) -> Self {
        Self {
            rule: f.rule.id().to_owned(),
            path: f.path.clone(),
            about: Sha256Digest::of(what.as_bytes()),
        }
    }
}

/// Each reason on record, with the branch it was given on.
#[derive(Default)]
pub struct Reasons(Vec<(String, Asked, String)>);

impl Reasons {
    /// The one last given for `asked` under one of `names`. What a string is does not change
    /// with the branch it is on.
    pub fn of(&self, asked: &Asked, names: &[String]) -> Option<String> {
        let here = |on: &String| asked.rule == Rule::Sec001.id() || names.contains(on);
        let given = |(on, one, _): &&(String, Asked, String)| one == asked && here(on);
        (self.0.iter().rev().find(given)).map(|(_, _, reason)| reason.clone())
    }
}

impl Solo<'_> {
    /// Add `what` to the record. One write of one line, so two sessions do not interleave; the
    /// line brings its own newline, so one cut short by a crash costs no other.
    pub fn record(&self, what: What) -> Result<(), Refusal> {
        let path = self.store.dir().join(FILE);
        let entry = Entry {
            v: V,
            ts: now()?,
            jtac: env!("CARGO_PKG_VERSION").to_owned(),
            worktree: self.repo.to_string_lossy().into_owned(),
            agent: crate::agent::here().map(str::to_owned),
            what,
        };
        let entry = serde_json::to_string(&entry).map_err(Refusal::internal)?;
        let line = format!("\n{entry}");
        std::fs::create_dir_all(self.store.dir())
            .and_then(|()| {
                std::fs::File::options()
                    .create(true)
                    .append(true)
                    .open(&path)
            })
            .and_then(|mut file| file.write_all(line.as_bytes()))
            .map_err(|e| refuse::ledger(&path, &e))
    }

    /// The record, oldest first, and how many lines of it this jtac does not read.
    fn recorded(&self) -> Result<(Vec<Entry>, usize), Refusal> {
        let path = self.store.dir().join(FILE);
        let text = match std::fs::read(&path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(refuse::ledger(&path, &e)),
        };
        let mut unread = 0;
        let read = |line: &str| {
            let entry = serde_json::from_str(line).ok().filter(|e: &Entry| e.v == V);
            unread += usize::from(entry.is_none());
            entry
        };
        let lines = text.lines().filter(|l| !l.trim().is_empty());
        Ok((lines.filter_map(read).collect(), unread))
    }

    /// Each check's last run on record.
    pub fn last_runs(&self) -> Result<BTreeMap<String, Run>, Refusal> {
        let mut last = BTreeMap::new();
        for e in self.recorded()?.0 {
            if let What::Check { ran, .. } = e.what {
                last.extend(ran.into_iter().map(|r| (r.id.clone(), r)));
            }
        }
        Ok(last)
    }

    /// The checks that keep failing here for a change from `base`, with `ran`, then `main`,
    /// as the newest runs. A record that cannot be read names none: the failure stops the
    /// push either way.
    pub fn failing(
        &self,
        base: Option<&str>,
        ran: &[Run],
        main: &[Run],
    ) -> BTreeMap<String, Streak> {
        let entries = self.recorded().map(|(e, _)| e).unwrap_or_default();
        let mut seen: Vec<Seen> = Vec::new();
        let mut add = |tree: &str, ran: &[Run], main: &[Run], at: Option<&str>| {
            seen.extend(ran.iter().map(|r| Seen::Here(r.clone(), tree.to_owned())));
            seen.extend((main.iter()).map(|r| Seen::Main(r.clone(), at.is_some() && at == base)));
        };
        for e in &entries {
            if let What::Check {
                ran, main, base, ..
            } = &e.what
            {
                add(&e.worktree, ran, main, base.as_deref());
            }
        }
        add(&self.repo.to_string_lossy(), ran, main, base);
        keeps_failing(&seen)
    }

    /// Every reason that still holds.
    pub fn reasons(&self) -> Result<Reasons, Refusal> {
        let from = now()?.timestamp().as_second() - REASON_DAYS * DAY;
        let mut out = Reasons::default();
        for e in self.recorded()?.0 {
            let late = e.ts.timestamp().as_second() < from;
            if let What::Because {
                branch,
                reason,
                findings,
            } = e.what
                && !late
            {
                let each = findings.into_iter();
                out.0
                    .extend(each.map(|f| (branch.clone(), f, reason.clone())));
            }
        }
        Ok(out)
    }

    /// `jtac because`: keep the reason for each finding that has none, on disk or in HEAD, since
    /// a push is stopped by the one and the next by the other. With `--secret`, for that string
    /// alone, wherever it is pushed (`a_reason_for_a_secret_is_for_its_string_wherever_it_goes`).
    pub fn because(&self, head: &Head, a: &BecauseArgs) -> Result<Printed, Refusal> {
        let reason = a.reason.trim().to_owned();
        if reason.is_empty() {
            return Err(refuse::no_reason());
        }
        let mut open: Vec<(Asked, String)> = Vec::new();
        if let Some(at) = &a.secret {
            if let Some(marker) = crate::agent::here() {
                return Err(refuse::a_persons(at, marker));
            }
            let disk = self.on_disk()?.tree;
            let s = secrets::named(self.repo, head, &disk, at).map_err(super::git)?;
            let s = s.ok_or_else(|| refuse::no_secret(at))?;
            open.push((Asked::secret(&s), out::found(&s.finding)));
        } else {
            let ask = self.ask(&[])?;
            let trees = BTreeSet::from([head.tree.hex(), self.on_disk()?.tree.hex()]);
            for tree in trees {
                let tree = repo::oid(&self.format, &tree).map_err(super::git)?;
                let j = self.judge(head, tree, &ask)?;
                for n in j.noted.iter().filter(|n| n.reason.is_none()) {
                    if !open.iter().any(|(one, _)| *one == n.asked) {
                        open.push((n.asked.clone(), out::noted(n)));
                    }
                }
            }
        }
        let branch = self.name(head)?;
        let text = match open.is_empty() {
            true => format!("nothing on {} needs a reason: none kept\n", plain(&branch)),
            false => said(&branch, &reason, &open),
        };
        let what = What::Because {
            branch,
            reason,
            findings: open.iter().map(|(asked, _)| asked.clone()).collect(),
        };
        let text = match a.json {
            true => crate::render::json(&Said {
                v: V,
                command: "because",
                what: &what,
            })?,
            false => text,
        };
        if !open.is_empty() {
            self.record(what)?;
        }
        Ok(Printed::verdict(text, true))
    }

    /// `jtac ledger`: the last `days` of the record.
    pub fn ledger(&self, days: u32, json: bool) -> Result<Printed, Refusal> {
        let (mut entries, unread) = self.recorded()?;
        let from = now()?.timestamp().as_second() - i64::from(days) * DAY;
        entries.retain(|e| e.ts.timestamp().as_second() >= from);
        let tally = Tally::of(&entries);
        let text = if json {
            crate::render::json(&Shown {
                v: V,
                command: "ledger",
                days,
                tally,
                unread,
                entries,
            })?
        } else {
            tally.text(days, unread, &entries)
        };
        Ok(Printed::verdict(text, true))
    }
}

#[derive(Serialize)]
struct Said<'a> {
    v: u32,
    command: &'static str,
    #[serde(flatten)]
    what: &'a What,
}

fn said(branch: &str, reason: &str, open: &[(Asked, String)]) -> String {
    let mut s = format!("kept on {}: {}\n", plain(branch), plain(reason));
    for (_, line) in open {
        let _ = writeln!(s, "  {line}");
    }
    s.push_str("It is on record as yours, and a reader of the change may ask.\n");
    s
}

#[derive(Serialize)]
struct Shown {
    v: u32,
    command: &'static str,
    days: u32,
    #[serde(flatten)]
    tally: Tally,
    /// Lines this jtac cannot read, a later one's say.
    unread: usize,
    entries: Vec<Entry>,
}

/// The counts of a stretch of the record.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
struct Tally {
    cleared: usize,
    stopped: usize,
    /// How many of the stopped each kind of stop was on.
    stops: BTreeMap<String, usize>,
    runs: usize,
    /// How many of them failed.
    failed: usize,
    /// What the runs took.
    run_ms: u64,
    /// What judging the pushes took.
    push_ms: u64,
}

impl Tally {
    fn of(entries: &[Entry]) -> Self {
        let mut t = Self::default();
        for e in entries {
            match &e.what {
                What::Push {
                    cleared, ms, stops, ..
                } => {
                    t.push_ms += ms;
                    match cleared {
                        true => t.cleared += 1,
                        false => t.stopped += 1,
                    }
                    for stop in stops.iter().collect::<BTreeSet<_>>() {
                        *t.stops.entry(stop.clone()).or_default() += 1;
                    }
                }
                What::Check { ran, .. } => {
                    t.runs += ran.len();
                    t.failed += ran.iter().filter(|r| failed(r.outcome)).count();
                    t.run_ms += ran.iter().map(|r| r.ms).sum::<u64>();
                }
                What::Because { .. } => {}
            }
        }
        t
    }

    fn text(&self, days: u32, unread: usize, entries: &[Entry]) -> String {
        let mut s = String::new();
        let secs = |ms: u64| format!("{}m {:02}s", ms / 60_000, ms / 1000 % 60);
        let _ = writeln!(s, "the last {days} days of this clone");
        let _ = writeln!(
            s,
            "  pushes  {} cleared, {} stopped",
            self.cleared, self.stopped
        );
        for (kind, n) in &self.stops {
            let _ = writeln!(s, "     {n} on {}", of(kind));
        }
        let _ = writeln!(
            s,
            "  checks  {} run in {}, {} failed",
            self.runs,
            secs(self.run_ms),
            self.failed
        );
        let _ = writeln!(s, "  hook    {} in all", secs(self.push_ms));
        if unread > 0 {
            let _ = writeln!(
                s,
                "  note    {unread} lines this jtac cannot read are not counted"
            );
        }
        for e in entries {
            let What::Because {
                branch,
                reason,
                findings,
            } = &e.what
            else {
                continue;
            };
            let _ = writeln!(s, "  {} on {}: {}", e.ts, plain(branch), plain(reason));
            for f in findings {
                let _ = writeln!(s, "     {}", plain(&format!("{} {}", f.rule, f.path)));
            }
        }
        s
    }
}

/// What a push stopped on, for a person.
fn of(kind: &str) -> String {
    match kind {
        "secret" => "a secret".to_owned(),
        "failed" => "a check that failed".to_owned(),
        "unproved" => "a check that had not run".to_owned(),
        "unsaid" => "a reason not given".to_owned(),
        "uninstalled" => "an install that had not run".to_owned(),
        "fence" => "a protected branch".to_owned(),
        other => plain(other),
    }
}

fn failed(outcome: Outcome) -> bool {
    matches!(outcome, Outcome::Fail | Outcome::Error)
}

/// A run on record.
enum Seen {
    /// In the work tree named.
    Here(Run, String),
    /// What `--before` came to, and whether at the base the change has now.
    Main(Run, bool),
}

/// One check's failures so far, newest first.
struct Count {
    check: Option<Sha256Digest>,
    runs: usize,
    files: Vec<Files>,
    trees: BTreeSet<String>,
}

/// The checks that keep failing in the clone (DESIGN.md section 11.11), from `seen` oldest
/// first. A run or an answer is of the check only under its newest command. The trap: an
/// answer of main's at this base, but a failure, ends the naming, or each fix the change tries
/// is sent to main again (`a_check_that_keeps_failing_here_names_before_until_main_answers`).
fn keeps_failing(seen: &[Seen]) -> BTreeMap<String, Streak> {
    let mut open: BTreeMap<&str, Count> = BTreeMap::new();
    let mut ended = BTreeSet::new();
    for one in seen.iter().rev() {
        let (Seen::Here(run, _) | Seen::Main(run, _)) = one;
        let id = run.id.as_str();
        if ended.contains(id) {
            continue;
        }
        match one {
            Seen::Main(run, _) if run.outcome == Outcome::Fail => {}
            Seen::Main(run, now) => {
                ended.insert(id);
                let same = open.get(id).is_none_or(|c| c.check == run.check);
                if *now && same {
                    open.remove(id);
                }
            }
            Seen::Here(run, tree) => {
                let c = open.entry(id).or_insert_with(|| Count {
                    check: run.check,
                    runs: 0,
                    files: Vec::new(),
                    trees: BTreeSet::new(),
                });
                match (run.outcome, run.check, run.files) {
                    (Outcome::Fail, Some(check), Some(files)) if c.check == Some(check) => {
                        c.runs += 1;
                        if !c.files.contains(&files) {
                            c.files.push(files);
                        }
                        c.trees.insert(tree.clone());
                    }
                    _ => {
                        ended.insert(id);
                    }
                }
            }
        }
    }
    let streak = |c: Count| Streak {
        runs: c.runs,
        versions: c.files.len(),
        trees: c.trees.len(),
    };
    (open.into_iter())
        .map(|(id, c)| (id.to_owned(), streak(c)))
        .filter(|(_, s)| s.runs >= RUNS && s.versions >= VERSIONS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(rule: Rule, path: &str, message: &str) -> Asked {
        Asked::of(&Finding {
            rule,
            severity: jtac_core::Severity::Major,
            path: path.into(),
            line: 0,
            message: message.into(),
            preexisting: None,
        })
    }

    #[test]
    fn a_reason_holds_for_the_same_finding_at_another_count_and_for_no_other() {
        let one = asked(Rule::Size001, "a.ts", "812 lines, cap 800");
        let rows = [
            (asked(Rule::Size001, "a.ts", "1015 lines, cap 800"), true),
            (asked(Rule::Size001, "b.ts", "812 lines, cap 800"), false),
            (asked(Rule::Size002, "a.ts", "812 lines, cap 800"), false),
            (asked(Rule::Size001, "a.ts", "other words"), false),
        ];
        for (other, want) in rows {
            assert_eq!(one == other, want, "{other:?}");
        }
        let gone = |name: &str| asked(Rule::Test001, "a.ts", &format!("test `{name}` removed"));
        assert_ne!(gone("adds 1"), gone("adds 2"));
    }

    #[test]
    fn a_line_reads_back_and_the_tally_counts_each_kind_once() {
        let entry = |what| Entry {
            v: V,
            ts: "2026-10-10T18:30:00Z".parse().unwrap(),
            jtac: "0.0.0".into(),
            worktree: "/workspace/example-app".into(),
            agent: None,
            what,
        };
        let push = |cleared, stops: &[&str]| {
            entry(What::Push {
                remote: Some("origin".into()),
                remote_ref: "refs/heads/feature".into(),
                tip: "abc".into(),
                base: None,
                cleared,
                ms: 400,
                checks: BTreeMap::new(),
                stops: stops.iter().map(|s| (*s).to_owned()).collect(),
                findings: vec![asked(Rule::Test001, "a.ts", "gone")],
            })
        };
        let run = |outcome| Run {
            id: "web".into(),
            outcome,
            ms: 60_500,
            check: Some(Sha256Digest::of(b"argv")),
            files: Some(Files::Read(Sha256Digest::of(b"files"))),
        };
        let entries = [
            push(true, &[]),
            push(false, &["secret", "secret", "failed"]),
            entry(What::Check {
                commit: "abc".into(),
                pass: false,
                ran: vec![run(Outcome::Pass), run(Outcome::Fail)],
                main: vec![run(Outcome::Pass)],
                base: Some("def".into()),
            }),
            entry(What::Because {
                branch: "feature".into(),
                reason: "moved".into(),
                findings: Vec::new(),
            }),
        ];
        for e in &entries {
            let line = serde_json::to_string(e).unwrap();
            assert_eq!(serde_json::from_str::<Entry>(&line).unwrap(), *e, "{line}");
        }
        let mut old: serde_json::Value = serde_json::to_value(&entries[2]).unwrap();
        for field in ["main", "base"] {
            old.as_object_mut().unwrap().remove(field);
        }
        for run in old["ran"].as_array_mut().unwrap() {
            run.as_object_mut()
                .unwrap()
                .retain(|k, _| ["id", "outcome", "ms"].contains(&k.as_str()));
        }
        let line = old.to_string();
        let What::Check {
            ran, main, base, ..
        } = serde_json::from_str::<Entry>(&line).unwrap().what
        else {
            panic!("{line}");
        };
        let unsaid = (ran[0].check, ran[0].files, main.is_empty(), base);
        assert_eq!(
            unsaid,
            (None, None, true, None),
            "a line from 0.2.55 reads: {line}"
        );
        let t = Tally::of(&entries);
        assert_eq!((t.cleared, t.stopped, t.runs, t.failed), (1, 1, 2, 1));
        assert_eq!(
            t.stops,
            BTreeMap::from([("failed".into(), 1), ("secret".into(), 1)])
        );
        assert_eq!((t.run_ms, t.push_ms), (121_000, 800));
        let text = t.text(7, 0, &entries);
        assert!(text.contains("2 run in 2m 01s, 1 failed\n"), "{text}");
        assert!(text.contains("1 on a check that failed\n"), "{text}");
        assert!(text.contains("on feature: moved"), "{text}");
    }

    #[test]
    fn a_run_is_of_another_check_once_its_command_or_variables_change() {
        let spec = Spec {
            id: "web".into(),
            argv: vec!["make".into()],
            timeout: std::time::Duration::from_secs(1),
            env: BTreeMap::new(),
            before_env: BTreeMap::new(),
        };
        let check = |s: &Spec| Run::of(s, None, Outcome::Fail, 0).check;
        let var = || BTreeMap::from([("BASE".to_owned(), "{base}".to_owned())]);
        let edits = [
            Spec {
                argv: vec!["make".into(), "test".into()],
                ..spec.clone()
            },
            Spec {
                env: var(),
                ..spec.clone()
            },
            Spec {
                before_env: var(),
                ..spec.clone()
            },
        ];
        assert!(check(&spec).is_some());
        for edit in &edits {
            assert_ne!(check(&spec), check(edit), "{edit:?}");
        }
    }

    /// Each run is `<check><outcome><files><command>/<tree>`, oldest first: `wFa` is `web`
    /// failed on files `a`, `wFa2` under another command, `wFa0` a line from before commands
    /// were kept, `wFa/x` in work tree `x`; `aE` an `api` run cut short, `P` a pass. `mP` is
    /// `web` passing on main at another base, `MP` at this one, `S` showing nothing there.
    #[test]
    fn a_check_keeps_failing_after_three_runs_failed_to_their_end_on_two_versions_of_its_files() {
        let streak = |runs, versions| {
            Some(Streak {
                runs,
                versions,
                trees: 1,
            })
        };
        let rows = [
            ("wFa wFa wFb", streak(3, 2)),
            ("wFa wFa wFa", None),
            ("wFa wFb", None),
            ("wFa wPa wFb wFc", None),
            ("wFa wFb wEc wFc", None),
            ("wFa wFb wFc wPc", None),
            ("wFa aPa wFb aEb wFb", streak(3, 2)),
            ("wPa wFa wFb wFc wFc", streak(4, 3)),
            ("wFa wFb wFb mP", None),
            ("wFa wFb mP wFc wFc", None),
            ("wFa mP wFb wFc wFc", streak(3, 2)),
            ("wFa MP wFb wFc wFc wFd", None),
            ("wFa MP wFb2 wFc2 wFd2", streak(3, 3)),
            ("wFa wFb MS wFc wFd wFd", None),
            ("wFa wFb mS wFc wFd wFd", streak(3, 2)),
            ("wFa wFa mF wFb", streak(3, 2)),
            ("wFa wFb MF wFc", streak(3, 3)),
            ("wFa2 wFb2 wFc", None),
            ("wFa wFb2 wFc2 wFd2", streak(3, 3)),
            ("wFa0 wFb0 wFc", None),
            (
                "wFa/x wFb/y wFb/y",
                Some(Streak {
                    runs: 3,
                    versions: 2,
                    trees: 2,
                }),
            ),
            ("", None),
        ];
        for (seq, want) in rows {
            let seen = |one: &str| {
                let (one, tree) = one.split_once('/').unwrap_or((one, "t"));
                let b = one.as_bytes();
                let outcome = match b[1] {
                    b'F' => Outcome::Fail,
                    b'P' => Outcome::Pass,
                    b'S' => Outcome::Skipped,
                    _ => Outcome::Error,
                };
                let id = if b[0] == b'a' { "api" } else { "web" };
                let command = one.get(3..).filter(|c| !c.is_empty()).unwrap_or("1");
                let run = Run {
                    id: id.into(),
                    outcome,
                    ms: 1,
                    check: (command != "0").then(|| Sha256Digest::of(command.as_bytes())),
                    files: one
                        .get(2..3)
                        .map(|f| Files::Read(Sha256Digest::of(f.as_bytes()))),
                };
                match b[0] {
                    b'm' | b'M' => Seen::Main(run, b[0] == b'M'),
                    _ => Seen::Here(run, tree.to_owned()),
                }
            };
            let got = keeps_failing(&seq.split_whitespace().map(seen).collect::<Vec<_>>());
            assert_eq!(got.get("web").copied(), want, "{seq}");
            assert!(!got.contains_key("api"), "{seq}");
        }
    }
}
