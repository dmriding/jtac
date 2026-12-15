//! `jtac check` and `jtac status` under the clone's own gate. A check runs on what is on disk,
//! committed or not, and its result holds for the files it read, so one that passes before the
//! commit is still good after it.

use std::collections::BTreeMap;

use jtac_checks::{Files, Proof, ProofKey, Spec, absent, files, run};
use jtac_core::{GitOid, Outcome};
use jtac_gate::solo::Standing;
use jtac_store::OnDisk;

use super::ledger::{Run, What};
use super::{Ask, Row, Solo, git, now, out, refuse};
use crate::Printed;
use crate::cli::CheckArgs;
use crate::refuse::Refusal;
use crate::repo::{self, Head};

/// How many paths a note names before it counts the rest.
const NAMED: usize = 5;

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
        let span = self.span(head)?;
        let here = self.on_disk()?;
        let rows = self.rows(span.tree, here.tree, &a.checks, &mut Vec::new())?;
        let mut missing = BTreeMap::new();
        let mut ran = Vec::new();
        let mut notes = Vec::new();
        for row in &rows {
            let (Some(spec), true) = (&row.spec, due(row, a)) else {
                continue;
            };
            let away = self.missing(&spec.id, &here)?;
            match away.is_empty() {
                true => ran.extend(self.prove(spec, &mut notes)?),
                false => drop(missing.insert(spec.id.clone(), some(&away))),
            }
        }
        let disk = self.on_disk()?.tree;
        let ask = self.ask(&a.checks)?;
        let mut j = self.judge(head, disk, &ask)?;
        let commit = head.commit.hex();
        j.notes.extend(notes);
        j.missing = missing;
        if disk != head.tree {
            let sent = out::stops(&self.judge(head, head.tree, &ask)?, self.store);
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
        if !ran.is_empty() {
            let pass = shown.pass;
            let kept = self.record(What::Check { commit, pass, ran });
            shown.notes.extend(kept.err().map(|e| e.what));
        }
        Ok(Printed::verdict(out::render(&shown, a.json)?, shown.pass))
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
    fn missing(&self, id: &str, here: &OnDisk) -> Result<Vec<String>, Refusal> {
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
        let said = Run {
            id: spec.id.clone(),
            outcome: ran.body.outcome,
            ms: ran.body.duration_ms,
        };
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

fn some(paths: &[String]) -> String {
    let shown: Vec<String> = (paths.iter().take(NAMED))
        .map(|p| format!("`{}`", crate::output::plain(p)))
        .collect();
    match paths.len().saturating_sub(NAMED) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}
