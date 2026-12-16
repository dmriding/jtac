//! `jtac check` and `jtac status` under the clone's own gate. A check runs on what is on disk,
//! committed or not, and its result holds for the files it read, so one that passes before the
//! commit is still good after it.

use std::collections::BTreeMap;

use jtac_checks::{Files, Proof, ProofKey, Spec, absent, files, run};
use jtac_core::{GitOid, Outcome};
use jtac_gate::solo::{Check, Standing, stops};
use jtac_store::OnDisk;

use super::ledger::{Run, What};
use super::{Ask, Row, Solo, git, now, out, refuse};
use crate::Printed;
use crate::cli::CheckArgs;
use crate::refuse::Refusal;
use crate::repo::{self, Head};

/// How many paths a note names before it counts the rest.
const NAMED: usize = 5;

/// The checks not run for what this work tree does not hold, with what they read.
type Missing = BTreeMap<String, String>;

impl Solo<'_> {
    /// Run what the change still needs, then say whether a push of it would go.
    pub fn check(&self, a: &CheckArgs, head: &Head) -> Result<Printed, Refusal> {
        let flags = [
            ("--preview", a.preview),
            ("--base", a.base.is_some()),
            ("--push", a.push.is_some()),
        ];
        if let Some((flag, _)) = flags.iter().find(|(_, set)| *set) {
            return Err(refuse::flag(flag));
        }
        let known = &self.loaded.policy.checks;
        if let Some(id) = a.checks.iter().find(|id| !known.contains_key(*id)) {
            return Err(refuse::unknown(id, known.keys()));
        }
        if let Some(u) = crate::install::uninstalled(self.repo, &self.loaded.policy) {
            return Err(u.refusal(false));
        }
        let span = self.span(head)?;
        let here = self.on_disk()?;
        let rows = self.rows(span.tree, here.tree, &a.checks, &mut Vec::new())?;
        let mut notes = Vec::new();
        let (ran, missing, disk) = self.run_due(a, &rows, span.tree, &here, &mut notes)?;
        let mut main = Vec::new();
        if a.before {
            let after = self.on_disk()?;
            let rows = self.rows(span.tree, after.tree, &a.checks, &mut Vec::new())?;
            main = self.before(head, &span, &rows, &after, !a.checks.is_empty(), &mut notes)?;
        }
        let fresh = !ran.is_empty() || !main.is_empty();
        let ask = self.ask(&a.checks)?;
        let mut j = self.judge(head, disk, &ask)?;
        let commit = head.commit.hex();
        j.notes.extend(notes);
        j.missing = missing;
        if fresh {
            j.failing = self.failing(span.commit.as_deref(), &ran, &main);
        }
        if disk != head.tree {
            let mut sent = self.judge(head, head.tree, &ask)?;
            sent.failing = j.failing.clone();
            let sent = out::stops(&sent, self.store);
            j.loose = !sent.is_empty();
            let mut note = format!(
                "Not committed: {}. A push sends HEAD, without that",
                some(&self.changed(&head.tree, &disk)?)
            );
            if j.loose {
                let on: Vec<&str> = (sent.iter())
                    .map(|s| s.what.trim_end_matches(':'))
                    .collect();
                note.push_str(&format!(
                    ", and stops on: {}. Commit it and the answer stands, or set it aside and \
                     run `jtac check` again",
                    on.join("; ")
                ));
            }
            j.notes.push(note);
        }
        let mut shown = out::out("check", &j, self.store, &ran);
        if fresh {
            let pass = shown.pass;
            let base = span.commit.filter(|_| !main.is_empty());
            let kept = self.record(What::Check {
                commit,
                pass,
                ran,
                main,
                base,
            });
            shown.notes.extend(kept.err().map(|e| e.what));
        }
        Ok(Printed::verdict(out::render(&shown, a.json)?, shown.pass))
    }

    /// Run the checks due, in `rank` order, and give the tree the verdict judges. The first
    /// failure that stops the push ends the run unless `--keep-going`: a push it stops is told
    /// so in the time of that one check.
    fn run_due(
        &self,
        a: &CheckArgs,
        rows: &[Row],
        base: GitOid,
        here: &OnDisk,
        notes: &mut Vec<String>,
    ) -> Result<(Vec<Run>, Missing, GitOid), Refusal> {
        let last = self.last_runs().unwrap_or_default();
        let mut specs: Vec<&Spec> = (rows.iter().filter(|row| due(row, a)))
            .filter_map(|row| row.spec.as_ref())
            .collect();
        specs.sort_by_key(|spec| rank(&spec.id, &last));
        let (mut ran, mut missing, mut left) = (Vec::new(), BTreeMap::new(), Vec::new());
        let mut ended = None;
        for spec in specs {
            if ended.is_some() {
                left.push(spec.id.clone());
                continue;
            }
            let away = self.missing(&spec.id, here)?;
            if !away.is_empty() {
                missing.insert(spec.id.clone(), some(&away));
                continue;
            }
            let Some(one) = self.prove(spec, notes)? else {
                continue;
            };
            let failed = matches!(one.outcome, Outcome::Fail | Outcome::Error);
            ran.push(one);
            if failed && !a.keep_going {
                let tree = self.on_disk()?.tree;
                if self.ends(base, tree, &spec.id)? {
                    ended = Some((crate::output::plain(&spec.id), tree));
                }
            }
        }
        let Some((id, tree)) = ended else {
            return Ok((ran, missing, self.on_disk()?.tree));
        };
        if !left.is_empty() {
            let mut again = (a.checks.iter()).fold("jtac check".to_owned(), |s, c| {
                s + " " + &crate::output::plain(c)
            });
            again.push_str(if a.fresh { " --fresh" } else { "" });
            notes.push(format!(
                "`{id}` failed, so {} did not run. Fix it and run `{again}` again, or run \
                 `{again} --keep-going` to see them all now",
                some(&left)
            ));
        }
        Ok((ran, missing, tree))
    }

    /// Whether check `id` stops a push of `tree` by itself, as the push judges it: only that
    /// failure may end the run, so each check the run skips stands behind a stop. A push names
    /// no check, so one that reads nothing changed is untouched, whatever this run named.
    fn ends(&self, base: GitOid, tree: GitOid, id: &str) -> Result<bool, Refusal> {
        let rows = self.rows(base, tree, &[id.to_owned()], &mut Vec::new())?;
        let judged: Vec<Check> = (rows.into_iter())
            .filter(|r| !r.same)
            .map(|r| r.check)
            .collect();
        Ok(!stops(0, &judged, 0).is_empty())
    }

    /// Whether a push of HEAD would go, with nothing run.
    pub fn status(&self, head: &Head, json: bool) -> Result<Printed, Refusal> {
        let j = self.judge(head, head.tree, &self.ask(&[])?)?;
        let shown = out::out("status", &j, self.store, &[]);
        Ok(Printed::verdict(out::render(&shown, json)?, shown.pass))
    }

    /// What a plain `git push` from here would ask.
    pub(super) fn ask(&self, only: &[String]) -> Result<Ask, Refusal> {
        let branch = self.branch()?;
        let remote = repo::push_remote(self.repo, branch.as_deref()).map_err(git)?;
        Ok(Ask {
            only: only.to_vec(),
            remote: Some(remote),
            ..Ask::default()
        })
    }

    pub(super) fn on_disk(&self) -> Result<OnDisk, Refusal> {
        self.store.on_disk().map_err(|e| refuse::unnamed(&e))
    }

    /// What check `id` reads that this work tree does not hold: to run it would be to keep
    /// what it came to for files it never saw
    /// (`a_check_that_reads_what_is_not_checked_out_is_not_run`).
    pub(super) fn missing(&self, id: &str, here: &OnDisk) -> Result<Vec<String>, Refusal> {
        if here.absent.is_empty() {
            return Ok(Vec::new());
        }
        let (_, every) = self.read(id, here.tree)?;
        let reads = &self.loaded.matchers.reads;
        let read = |path: &&String| every || reads.reads(id, path);
        Ok(here.absent.iter().filter(read).cloned().collect())
    }

    /// What check `id` reads of `tree`, and whether that is every file.
    fn read(&self, id: &str, tree: GitOid) -> Result<(Files, bool), Refusal> {
        let reads = &self.loaded.matchers.reads;
        let (read, dead) = files(reads, id, tree, &self.listing(tree)?);
        Ok((read, !dead.is_empty()))
    }

    /// Run `spec` and keep what it came to. A pass whose files changed under it is no one
    /// tree's and is not kept; a failure is, for the files it started on, or the pass it
    /// disproved would stand. A program that is not here changes nothing already known, and is
    /// no run.
    fn prove(&self, spec: &Spec, notes: &mut Vec<String>) -> Result<Option<Run>, Refusal> {
        let reads = &self.loaded.matchers.reads;
        let before = self.on_disk()?.tree;
        let key = ProofKey::of(spec, self.read(&spec.id, before)?.0);
        let ran = run(spec, &self.ctx);
        let ts = now()?;
        if ran.absent {
            if !(self.store.proof(&key)).is_some_and(|p| p.stands(&key, "", ts)) {
                let body = absent(spec);
                let proof = Proof { key, body, ts };
                self.store.put_proof(&proof).map_err(Refusal::store)?;
            }
            return Ok(None);
        }
        let said = Run::of(
            spec,
            Some(key.files),
            ran.body.outcome,
            ran.body.duration_ms,
        );
        let after = self.on_disk()?.tree;
        let (read, every) = self.read(&spec.id, after)?;
        let moved = read != key.files;
        if moved {
            let mut paths = self.changed(&before, &after)?;
            paths.retain(|path| every || reads.reads(&spec.id, path));
            notes.push(format!(
                "{} changed while check `{}` ran and it reads it, so that run proves nothing: \
                 run `jtac check` again. A file the check itself writes goes in `.gitignore`, \
                 or in `.git/info/exclude` to keep that to this clone",
                some(&paths),
                spec.id
            ));
        }
        if moved && ran.body.outcome == Outcome::Pass {
            return Ok(Some(said));
        }
        for bytes in [&ran.stdout, &ran.stderr] {
            self.store.put_blob(bytes).map_err(Refusal::store)?;
        }
        let proof = Proof {
            key,
            body: ran.body,
            ts,
        };
        self.store.put_proof(&proof).map_err(Refusal::store)?;
        Ok(Some(said))
    }
}

/// Whether `check` runs a row's check now. A failure runs again, since what it reads may be
/// off this machine, and so does one whose program was not here. One that failed before the
/// change too waits to be named.
fn due(row: &Row, a: &CheckArgs) -> bool {
    match row.check.standing {
        Standing::Untouched => false,
        Standing::Unproved | Standing::Failed | Standing::Elsewhere => true,
        Standing::FailedBefore => a.fresh || !a.checks.is_empty(),
        Standing::Passed => a.fresh,
    }
}

/// Where check `id` comes in a run: one whose last run failed first, since that is what is
/// being fixed, then the quickest, then those never timed.
fn rank(id: &str, last: &BTreeMap<String, Run>) -> (bool, u64) {
    match last.get(id) {
        Some(r) => (!matches!(r.outcome, Outcome::Fail | Outcome::Error), r.ms),
        None => (true, u64::MAX),
    }
}

pub(super) fn some(paths: &[String]) -> String {
    let shown: Vec<String> = (paths.iter().take(NAMED))
        .map(|p| format!("`{}`", crate::output::plain(p)))
        .collect();
    match paths.len().saturating_sub(NAMED) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_that_failed_last_runs_first_then_the_quickest_then_the_untimed() {
        let run = |id: &str, outcome, ms| {
            (
                id.to_owned(),
                Run {
                    id: id.to_owned(),
                    outcome,
                    ms,
                    check: None,
                    files: None,
                },
            )
        };
        let last = BTreeMap::from([
            run("lint", Outcome::Pass, 36_000),
            run("format", Outcome::Pass, 2_000),
            run("unit", Outcome::Fail, 247_000),
            run("build", Outcome::Error, 40_000),
        ]);
        let mut ids = ["build", "format", "lint", "new", "older", "unit"];
        ids.sort_by_key(|id| rank(id, &last));
        assert_eq!(ids, ["build", "unit", "format", "lint", "new", "older"]);
    }
}
