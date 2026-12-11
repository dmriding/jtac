//! What the clone's own gate shows: one structure for `check` and `status`, the text and the
//! `--json` from it, and the hook's lines.

use std::fmt::Write;

use jtac_checks::diff::Rule;
use jtac_core::{GitOid, Sha256Digest};
use jtac_gate::solo::{Standing, Stop};
use jtac_store::Store;
use serde::Serialize;

use super::ledger::Run;
use super::{Judged, Noted, Row, Secret};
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
        Stop::Secret(i) => secret(&j.secrets[*i]),
        Stop::Failed(id) => match j.rows.iter().find(|r| r.check.id == *id) {
            Some(row) => failed(row, j, store),
            None => unreachable!("a stop names a row"),
        },
        Stop::Unproved(ids) => unproved(ids, j),
        Stop::Unsaid(n) => unsaid(*n, j),
    };
    j.stops.iter().map(one).collect()
}

fn secret(s: &Secret) -> StopOut {
    let f = &s.finding;
    let line = finding_line(f.rule.id(), f.severity, &plain(&f.path), f.line, &f.message);
    let (place, how) = match &s.commit {
        Some(commit) => {
            let short = &commit[..12];
            (
                format!("commit {short}"),
                format!(
                    "Take it out of commit {short} itself, since a push sends that too: \
                     `GIT_SEQUENCE_EDITOR='sed -i.bak 1s/pick/edit/' git rebase -i {short}^` \
                     stops there; take the line out, `git commit -a --amend --no-edit`, then \
                     `git rebase --continue`. Read it from the environment or a secret store, \
                     and replace the credential if it was real."
                ),
            )
        }
        None => (
            "the work tree".to_owned(),
            "Take it out before you commit; read it from the environment or a secret store."
                .to_owned(),
        ),
    };
    StopOut {
        kind: "secret",
        what: format!("{line}, in {place}"),
        why: Rule::Sec001.reason().to_owned(),
        how,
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
    let before = match &j.span.commit {
        Some(base) => format!(
            " If it fails without this change too, show it: commit or stash, `git switch \
             --detach {}`, `jtac check {id}`, `git switch -`; jtac then lets it through and \
             says so.",
            &base[..12]
        ),
        None => String::new(),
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
    StopOut {
        kind: "failed",
        what: format!("check `{id}` failed on these files, exit {exit}"),
        why: "CI runs it too, so the push would spend a CI run to say the same.".to_owned(),
        how: format!("Run `{argv}`, fix what it reports, then `jtac check {id}`.{before}"),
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
        how: match j.here {
            true => "Run `jtac check`: it runs these and no others.".to_owned(),
            false => format!(
                "Check out {}, in this work tree or another, and run `jtac check` there: it \
                 runs these and no others.",
                &j.commit.hex()[..12]
            ),
        },
        output: Vec::new(),
    }
}

fn unsaid(n: usize, j: &Judged) -> StopOut {
    let open = j.noted.iter().filter(|n| n.reason.is_none());
    let say = "`jtac because \"<reason>\"`, in words a reviewer would accept, and it goes. If the \
               change should not do this, undo it; do not reword the code to hide it.";
    StopOut {
        kind: "unsaid",
        what: match n {
            1 => "one thing here needs a reason:".to_owned(),
            n => format!("{n} things here need a reason:"),
        },
        why: "Each can be right, and whoever reads this change will ask. The reason is kept in \
              this clone's ledger with the change, and whoever gives it answers for it."
            .to_owned(),
        how: match j.here {
            true => format!("Say why: {say}"),
            false => format!("Check out {}, then say why: {say}", &j.commit.hex()[..12]),
        },
        output: open.map(noted).collect(),
    }
}

/// A finding on one line, with the reason given for it.
pub fn noted(n: &Noted) -> String {
    let f = &n.finding;
    let line = finding_line(f.rule.id(), f.severity, &f.path, f.line, &f.message);
    match &n.reason {
        Some(reason) => plain(&format!("{line}; because: {reason}")),
        None => plain(&line),
    }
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
