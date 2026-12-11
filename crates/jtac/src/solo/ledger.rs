//! The clone's record (DESIGN.md section 11.11), `<git common dir>/jtac/ledger.jsonl`: one
//! line for each push judged, each run of checks and each reason given. It says what happened
//! and scores no one, and it is read back for one thing, the reasons.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as _;

use jtac_checks::diff::Finding;
use jtac_core::{Outcome, Ts};
use serde::{Deserialize, Serialize};

use super::{Ask, Noted, Solo, now, refuse};
use crate::Printed;
use crate::output::plain;
use crate::refuse::Refusal;
use crate::repo::Head;

const FILE: &str = "ledger.jsonl";

const V: u32 = 1;

const DAY: i64 = 86_400;

/// How many days a reason holds: the same finding on a branch name used again is a new call.
const REASON_DAYS: i64 = 30;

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
}

/// A finding someone answers for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Asked {
    pub rule: String,
    pub path: String,
    pub message: String,
}

impl Asked {
    pub fn of(f: &Finding) -> Self {
        Self {
            rule: f.rule.id().to_owned(),
            path: f.path.clone(),
            message: f.message.clone(),
        }
    }

    fn line(&self) -> String {
        plain(&format!("{} {}: {}", self.rule, self.path, self.message))
    }

    /// Whether a reason for one is a reason for the other: the counts in a message move with
    /// every edit, and a file that was too long at 812 lines is not a new one at 815. One in
    /// backticks is part of a name.
    pub fn same(&self, other: &Self) -> bool {
        let words = |s: &str| -> Vec<String> {
            let count = |part: &str| part.replace(|c: char| c.is_ascii_digit(), "");
            (s.split('`').enumerate())
                .map(|(i, part)| {
                    if i % 2 == 0 {
                        count(part)
                    } else {
                        part.to_owned()
                    }
                })
                .collect()
        };
        self.rule == other.rule
            && self.path == other.path
            && words(&self.message) == words(&other.message)
    }
}

impl Solo<'_> {
    /// Add `what` to the record. One write of one line, so two sessions do not interleave.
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
        let mut line = serde_json::to_string(&entry).map_err(Refusal::internal)?;
        line.push('\n');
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

    /// Each of `findings` with the reason last given for it under one of `names`.
    pub fn answered(
        &self,
        findings: Vec<Finding>,
        names: &[String],
    ) -> Result<Vec<Noted>, Refusal> {
        let mut given: Vec<(Asked, String)> = Vec::new();
        if !findings.is_empty() {
            let from = now()?.timestamp().as_second() - REASON_DAYS * DAY;
            for e in self.recorded()?.0 {
                let late = e.ts.timestamp().as_second() < from;
                if let What::Because {
                    branch,
                    reason,
                    findings,
                } = e.what
                    && !late
                    && names.contains(&branch)
                {
                    given.extend(findings.into_iter().map(|f| (f, reason.clone())));
                }
            }
        }
        let why = |f: &Finding| {
            let asked = Asked::of(f);
            let last = given.iter().rev().find(|(one, _)| one.same(&asked));
            last.map(|(_, reason)| reason.clone())
        };
        Ok((findings.into_iter())
            .map(|finding| Noted {
                reason: why(&finding),
                finding,
            })
            .collect())
    }

    /// `jtac because`: keep `reason` for each finding of what is on disk that has none.
    pub fn because(&self, head: &Head, reason: &str, json: bool) -> Result<Printed, Refusal> {
        let reason = reason.trim().to_owned();
        if reason.is_empty() {
            return Err(refuse::no_reason());
        }
        let j = self.judge(head, self.on_disk()?, &Ask::default())?;
        let open = j.noted.iter().filter(|n| n.reason.is_none());
        let findings: Vec<Asked> = open.map(|n| Asked::of(&n.finding)).collect();
        let what = What::Because {
            branch: self.name(head)?,
            reason,
            findings,
        };
        let text = match json {
            true => crate::render::json(&Said {
                v: V,
                command: "because",
                what: &what,
            })?,
            false => said(&what),
        };
        if matches!(&what, What::Because { findings, .. } if !findings.is_empty()) {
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

/// What `jtac because` did, for a person.
fn said(what: &What) -> String {
    let What::Because {
        branch,
        reason,
        findings,
    } = what
    else {
        unreachable!("only a reason is said");
    };
    let mut s = String::new();
    if findings.is_empty() {
        let _ = writeln!(s, "nothing on {} needs a reason: none kept", plain(branch));
        return s;
    }
    let _ = writeln!(s, "kept on {}: {}", plain(branch), plain(reason));
    for f in findings {
        let _ = writeln!(s, "  {}", f.line());
    }
    let _ = writeln!(
        s,
        "It is on record as yours, and a reader of the change may ask. It clears no secret and \
         no failed check."
    );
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
                let _ = writeln!(s, "     {}", f.line());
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
        "fence" => "a protected branch".to_owned(),
        other => plain(other),
    }
}

fn failed(outcome: Outcome) -> bool {
    matches!(outcome, Outcome::Fail | Outcome::Error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(rule: &str, path: &str, message: &str) -> Asked {
        Asked {
            rule: rule.into(),
            path: path.into(),
            message: message.into(),
        }
    }

    #[test]
    fn a_reason_holds_for_the_same_finding_at_another_count_and_for_no_other() {
        let one = asked("JT-SIZE-001", "a.ts", "812 lines, cap 800");
        let rows = [
            (asked("JT-SIZE-001", "a.ts", "1015 lines, cap 800"), true),
            (asked("JT-SIZE-001", "b.ts", "812 lines, cap 800"), false),
            (asked("JT-SIZE-002", "a.ts", "812 lines, cap 800"), false),
            (asked("JT-SIZE-001", "a.ts", "other words"), false),
        ];
        for (other, want) in rows {
            assert_eq!(one.same(&other), want, "{other:?}");
        }
        let gone = |name: &str| asked("JT-TEST-001", "a.ts", &format!("test `{name}` removed"));
        assert!(!gone("adds 1").same(&gone("adds 2")));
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
                findings: vec![asked("JT-TEST-001", "a.ts", "gone")],
            })
        };
        let run = |outcome| Run {
            id: "web".into(),
            outcome,
            ms: 60_500,
        };
        let entries = [
            push(true, &[]),
            push(false, &["secret", "secret", "failed"]),
            entry(What::Check {
                commit: "abc".into(),
                pass: false,
                ran: vec![run(Outcome::Pass), run(Outcome::Fail)],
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
}
