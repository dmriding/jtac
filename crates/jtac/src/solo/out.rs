//! What the clone's own gate shows: one structure for `check` and `status`, the text and the
//! `--json` from it, and the hook's lines.

use std::fmt::Write;

use jtac_checks::diff::{Finding, Rule};
use jtac_checks::git::quoted;
use jtac_core::{GitOid, Outcome, Sha256Digest};
use jtac_gate::solo::{Standing, Stop};
use jtac_store::Store;
use serde::Serialize;

use super::ledger::Run;
use super::{Judged, Noted, Row, Secret};
use crate::install::Uninstalled;
use crate::output::plain;
use crate::reason::{finding_line, shown};
use crate::refuse::Refusal;

/// Lines of each stream of a failed check to show.
const TAIL: usize = 20;

/// The printed structure.
#[derive(Debug, Serialize)]
pub struct Out {
    v: u32,
    command: &'static str,
    /// `solo`: no commit holds the policy.
    mode: &'static str,
    banner: &'static str,
    /// Whether a push would go; with checks named, whether those pass.
    pub pass: bool,
    commit: GitOid,
    base: Option<String>,
    from: String,
    checks: Vec<CheckOut>,
    stops: Vec<StopOut>,
    noted: Vec<Noted>,
    pub notes: Vec<String>,
}

#[derive(Debug, Serialize)]
struct CheckOut {
    id: String,
    required: bool,
    standing: &'static str,
    /// `standing`, for a person.
    said: String,
    /// This command ran it.
    ran: bool,
    exit: Option<i32>,
    duration_ms: Option<u64>,
    argv: Vec<String>,
}

/// One thing that stops the push, in three parts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StopOut {
    pub kind: &'static str,
    pub what: String,
    pub why: String,
    pub how: String,
    /// The end of what a failed check printed; the findings with no reason.
    pub output: Vec<String>,
}

pub fn out(command: &'static str, j: &Judged, store: &Store, ran: &[Run]) -> Out {
    let passed = |r: &Row| r.check.standing == Standing::Passed;
    let pass = j.stops.is_empty() && (!j.named || j.rows.iter().all(passed));
    Out {
        v: 1,
        command,
        mode: "solo",
        banner: match pass {
            false => "ABORT",
            true if j.named || j.loose => "PASS",
            true => "CLEARED HOT",
        },
        pass,
        commit: j.commit,
        base: j.span.commit.clone(),
        from: j.span.from.clone(),
        checks: j.rows.iter().map(|r| check(r, ran)).collect(),
        stops: stops(j, store),
        noted: j.noted.clone(),
        notes: j.notes.clone(),
    }
}

fn check(r: &Row, ran: &[Run]) -> CheckOut {
    let body = r.proof.as_ref().map(|p| &p.body);
    CheckOut {
        id: r.check.id.clone(),
        required: r.check.required,
        standing: r.check.standing.word(),
        said: word(r),
        ran: ran.iter().any(|one| one.id == r.check.id),
        exit: body.map(|b| b.exit),
        duration_ms: body.map(|b| b.duration_ms),
        argv: r.spec.as_ref().map(|s| s.argv.clone()).unwrap_or_default(),
    }
}

/// Every stop of `j` in three parts.
pub fn stops(j: &Judged, store: &Store) -> Vec<StopOut> {
    let one = |stop: &Stop| match stop {
        Stop::Secret(i) => secret(&j.secrets[*i], j),
        Stop::Failed(id) => match j.rows.iter().find(|r| r.check.id == *id) {
            Some(row) => failed(row, j, store),
            None => unreachable!("a stop names a row"),
        },
        Stop::Unproved(ids) => unproved(ids, j),
        Stop::Unsaid(n) => unsaid(*n, j),
    };
    let check = |s: &&Stop| matches!(s, Stop::Failed(_) | Stop::Unproved(_));
    let (checks, rest): (Vec<&Stop>, Vec<&Stop>) = j.stops.iter().partition(check);
    let mut stops: Vec<StopOut> = match &j.uninstalled {
        Some(u) if !checks.is_empty() => {
            let mut stops = vec![uninstalled(u)];
            stops.extend(rest.into_iter().map(one));
            stops
        }
        _ => j.stops.iter().map(one).collect(),
    };
    if !j.here {
        for stop in &mut stops {
            stop.how = format!(
                "First check out the branch at {}, here or in another work tree: this is about \
                 that. {}",
                &j.commit.hex()[..12],
                stop.how
            );
        }
    }
    stops
}

fn secret(s: &Secret, j: &Judged) -> StopOut {
    let back = s.back.as_ref().or(j.span.commit.as_ref());
    let (place, how) = match (&s.commit, back) {
        (Some(commit), Some(back)) => (
            format!("commit {}", &commit[..12]),
            format!(
                "Take it out of that commit, since a push sends every one: `git reset --soft \
                 {}` takes the branch back to before it and keeps your work, staged; take the \
                 line out, `git add` the file, and commit again.{}",
                &back[..12],
                match s.again {
                    true => " Then make the merges that came after it again.",
                    false => "",
                }
            ),
        ),
        (Some(commit), None) => (
            format!("commit {}", &commit[..12]),
            "Start the history again without it, since a push sends every commit: `git checkout \
             --orphan <new-branch>` keeps your work, staged; take the line out, `git add` the \
             file, commit, and push that branch."
                .to_owned(),
        ),
        (None, _) => (
            "the work tree".to_owned(),
            "Take it out before you commit.".to_owned(),
        ),
    };
    StopOut {
        kind: "secret",
        what: format!("{}, in {place}", found(&s.finding)),
        why: Rule::Sec001.reason().to_owned(),
        how: format!(
            "{how} Read it from the environment or a secret store, and replace the credential \
             if it was real. If it is none, a person can say so in a terminal of their own: \
             `jtac because --secret {} \"<reason>\"`.",
            quoted(&s.place(), "<commit>:<path>:<line>")
        ),
        output: Vec::new(),
    }
}

fn failed(row: &Row, j: &Judged, store: &Store) -> StopOut {
    let id = plain(&row.check.id);
    let body = row.proof.as_ref().map(|p| &p.body);
    let argv = row
        .spec
        .as_ref()
        .map(|s| shown(&s.argv))
        .unwrap_or_default();
    let exit = body.map_or(0, |b| b.exit);
    if row.same {
        return StopOut {
            kind: "failed",
            what: format!("check `{id}` failed, exit {exit}, and not by this change"),
            why: "The change leaves every file the check reads as it was. The failure is on \
                  record, so a change that does touch one goes through with it."
                .to_owned(),
            how: format!("Go back to your branch and push; `{argv}` is another change's to fix."),
            output: Vec::new(),
        };
    }
    let main = row.main.as_ref().map(|p| p.body.outcome);
    let to_end = body.is_some_and(|b| b.outcome == Outcome::Fail);
    let keeps = (j.failing.get(&row.check.id)).filter(|_| to_end && main.is_none());
    let before = match (&j.span.commit, main) {
        (Some(base), None) => format!(
            " If it fails on main too, `jtac check --before {id}` runs it there, at {}, and jtac \
             lets it through.",
            &base[..12]
        ),
        (Some(base), Some(Outcome::Pass)) => format!(
            " It passes on main at {}, so the failure is this change's.",
            &base[..12]
        ),
        (Some(base), Some(_)) => format!(
            " It fails on main at {} too, but here it did not run to its end: a timeout, a \
             signal or a program that did not start is this change's.",
            &base[..12]
        ),
        (None, _) => String::new(),
    };
    let tail = |sha: Option<&Sha256Digest>| -> Vec<String> {
        let bytes = sha.and_then(|s| store.blob(s).ok().flatten());
        let text = String::from_utf8_lossy(&bytes.unwrap_or_default()).into_owned();
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        let from = lines.len().saturating_sub(TAIL);
        lines[from..].iter().map(|l| plain(l)).collect()
    };
    let mut output = tail(body.map(|b| &b.stdout.sha));
    output.extend(tail(body.map(|b| &b.stderr.sha)));
    let mut what = format!("check `{id}` failed on these files, exit {exit}");
    let fix = format!("`{argv}`, fix what it reports, then `jtac check {id}`");
    let how = match (keeps, &j.span.commit) {
        (Some(k), Some(base)) => {
            let (runs, versions, trees) = (k.runs, k.versions, k.trees);
            let _ = write!(
                what,
                ", and keeps failing here: its last {runs} runs, on {versions} versions of the \
                 files it reads"
            );
            if trees > 1 {
                let _ = write!(what, ", in {trees} work trees of this clone");
            }
            format!(
                "Before you change code for it, run `jtac check --before {id}`: a failure that \
                 outlasts edits to what it reads can be main's or this machine's, and one that \
                 fails on main at {} too is let through. If main passes it, the failure is this \
                 change's: run {fix}.",
                &base[..12]
            )
        }
        _ => format!("Run {fix}.{before}"),
    };
    StopOut {
        kind: "failed",
        what,
        why: "CI runs it too, so the push would spend a CI run to say the same.".to_owned(),
        how,
        output,
    }
}

fn unproved(ids: &[String], j: &Judged) -> StopOut {
    let named: Vec<String> = ids.iter().map(|id| format!("`{}`", plain(id))).collect();
    StopOut {
        kind: "unproved",
        what: format!("not run on these files yet: {}", named.join(", ")),
        why: "A push leaves once this machine has seen the checks its change can break pass, \
              so CI has nothing left to find."
            .to_owned(),
        how: match ids.iter().find_map(|id| Some((id, j.missing.get(id)?))) {
            None if j.stops.iter().any(|s| matches!(s, Stop::Failed(_))) => {
                "Fix what failed above, then run `jtac check`: a failure ends the run before \
                 these."
                    .to_owned()
            }
            None => "Run `jtac check`: it runs these and no others.".to_owned(),
            Some((id, paths)) => format!(
                "Check `{}` reads {paths}, which this work tree does not hold. Bring it with \
                 `git submodule update --init --recursive` or `git sparse-checkout add <dir>`. \
                 If the check does not read it, name what it does read in its `reads` and the \
                 rest under `[files] unchecked`: a file no list names is every check's. Then \
                 run `jtac check`.",
                plain(id)
            ),
        },
        output: Vec::new(),
    }
}

/// Every check stop of a tree without its install, as one: a failure kept for the same files
/// may be one that install would cure (`a_push_from_a_tree_without_its_install_names_only_it`).
fn uninstalled(u: &Uninstalled) -> StopOut {
    StopOut {
        kind: "uninstalled",
        what: format!("no check can run: {}", u.what()),
        why: crate::install::WHY.to_owned(),
        how: u.how(false),
        output: Vec::new(),
    }
}

fn unsaid(n: usize, j: &Judged) -> StopOut {
    let open = j.noted.iter().filter(|n| n.reason.is_none());
    StopOut {
        kind: "unsaid",
        what: match n {
            1 => "one thing here needs a reason:".to_owned(),
            n => format!("{n} things here need a reason:"),
        },
        why: "Each can be right, and whoever reads this change will ask. The reason is kept in \
              this clone's ledger with the change, and whoever gives it answers for it."
            .to_owned(),
        how:
            "Say why: `jtac because \"<reason>\"`, in words a reviewer would accept, and it goes. \
              If the change should not do this, undo it; do not reword the code to hide it."
                .to_owned(),
        output: open.map(noted).collect(),
    }
}

/// A finding on one line, with the reason given for it.
pub fn noted(n: &Noted) -> String {
    let line = found(&n.finding);
    match &n.reason {
        Some(reason) => format!("{line}; because: {}", plain(reason)),
        None => line,
    }
}

/// A finding on one line.
pub fn found(f: &Finding) -> String {
    let line = finding_line(f.rule.id(), f.severity, &f.path, f.line, &f.message);
    plain(&line)
}

/// Where one check stands, for a person.
fn word(r: &Row) -> String {
    let exit = r.proof.as_ref().map_or(0, |p| p.body.exit);
    let optional = if r.check.required {
        ""
    } else {
        " (not required)"
    };
    let said = match (r.check.standing, &r.spec) {
        (Standing::Untouched, _) => "not touched by this change".to_owned(),
        (Standing::Passed, _) => "passed".to_owned(),
        (Standing::Failed, _) => format!("failed, exit {exit}"),
        (Standing::FailedBefore, _) => {
            format!("failed, exit {exit}, as it did before this change")
        }
        (Standing::Unproved, _) => "not run on these files".to_owned(),
        (Standing::Elsewhere, None) => "not proven here: CI runs it".to_owned(),
        (Standing::Elsewhere, Some(spec)) => {
            format!(
                "not proven here: no `{}` on this machine",
                plain(&spec.argv[0])
            )
        }
    };
    format!("{said}{optional}")
}

/// `o` as JSON, or as text.
pub fn render(o: &Out, json: bool) -> Result<String, Refusal> {
    if json {
        return crate::render::json(o);
    }
    let mut s = String::new();
    let head = &o.commit.hex()[..12];
    let _ = match (o.banner, o.stops.len()) {
        ("PASS", _) => writeln!(s, "PASS, and not yet cleared to push"),
        ("CLEARED HOT", _) => writeln!(s, "CLEARED HOT: nothing stops a push of {head}"),
        (_, 0) => writeln!(s, "ABORT: not every check named has passed"),
        (_, n) => writeln!(s, "ABORT: {n} to clear before a push"),
    };
    let base = o.base.as_deref().map_or("", |b| &b[..12]);
    let _ = writeln!(s, "  since   {} {base}", o.from);
    for (i, stop) in o.stops.iter().enumerate() {
        let _ = writeln!(s, "  {}. {}", i + 1, stop.what);
        for line in &stop.output {
            let _ = writeln!(s, "     | {line}");
        }
        let _ = writeln!(s, "     why  {}", stop.why);
        let _ = writeln!(s, "     fix  {}", stop.how);
    }
    let _ = writeln!(s, "  checks");
    for c in &o.checks {
        let time = match (c.ran, c.duration_ms) {
            (true, Some(ms)) => format!(" {ms}ms"),
            _ => String::new(),
        };
        let _ = writeln!(s, "     {} {}{time}", plain(&c.id), c.said);
    }
    for n in o.noted.iter().filter(|n| n.reason.is_some()) {
        let _ = writeln!(s, "  noted   {}", noted(n));
    }
    for note in &o.notes {
        let _ = writeln!(s, "  note    {note}");
    }
    Ok(s)
}

/// The one line of a push that goes: what was proved, and what was not.
pub fn gone(j: &Judged) -> String {
    let said: Vec<String> = (j.rows.iter())
        .filter(|r| r.check.standing != Standing::Untouched)
        .map(|r| format!("`{}` {}", plain(&r.check.id), word(r)))
        .collect();
    match said.is_empty() {
        true => "cleared: the change touches no check's files".to_owned(),
        false => format!("cleared: {}", said.join("; ")),
    }
}
