//! `jtac check` and `jtac status` under the clone's own gate. A check runs on what is on disk,
//! committed or not, and its result holds for the files it read, so one that passes before the
//! commit is still good after it.

use jtac_checks::{Files, Proof, ProofKey, Spec, files, run, specs};
use jtac_core::{GitOid, Outcome};
use jtac_gate::solo::Standing;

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
        let rows = self.rows(span.tree, self.on_disk()?, &a.checks, &mut Vec::new())?;
        let mut ran = Vec::new();
        let mut notes = Vec::new();
        for row in &rows {
            if let (Some(spec), true) = (&row.spec, due(row, a)) {
                ran.push(self.prove(spec, &mut notes)?);
            }
        }
        let disk = self.on_disk()?;
        let mut j = self.judge(head, disk, &self.ask(&a.checks)?)?;
        let commit = head.commit.hex();
        j.notes.extend(notes);
        let loose = self.loose(head, &disk)?;
        j.loose = !loose.is_empty();
        if j.loose {
            j.notes.push(format!(
                "this is about what is on disk, and a push sends commits. Not committed: {}. \
                 Commit that and the answer stands, or set it aside and run `jtac check` again",
                some(&loose)
            ));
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
    fn ask(&self, only: &[String]) -> Result<Ask, Refusal> {
        let branch = self.branch()?;
        let remote = repo::push_remote(self.repo, branch.as_deref()).map_err(git)?;
        Ok(Ask {
            only: only.to_vec(),
            remote: Some(remote),
            ..Ask::default()
        })
    }

    pub(super) fn on_disk(&self) -> Result<GitOid, Refusal> {
        self.store.on_disk().map_err(|e| refuse::unnamed(&e))
    }

    /// What check `id` reads of `tree`, and whether that is every file.
    fn read(&self, id: &str, tree: GitOid) -> Result<(Files, bool), Refusal> {
        let reads = &self.loaded.matchers.reads;
        let (read, dead) = files(reads, id, tree, &self.listing(tree)?);
        Ok((read, !dead.is_empty()))
    }

    /// Run `spec` and keep what it came to. A pass whose files changed under it is no one
    /// tree's and is not kept; a failure is, for the files it started on, or the pass it
    /// disproved would stand. A program that is not here changes nothing already known.
    fn prove(&self, spec: &Spec, notes: &mut Vec<String>) -> Result<Run, Refusal> {
        let before = self.on_disk()?;
        let key = ProofKey::of(spec, self.read(&spec.id, before)?.0);
        let mut ran = run(spec, &self.ctx);
        let ts = now()?;
        if ran.absent {
            ran.body.outcome = Outcome::Skipped;
        }
        let said = Run {
            id: spec.id.clone(),
            outcome: ran.body.outcome,
            ms: ran.body.duration_ms,
        };
        if ran.absent && (self.store.proof(&key)).is_some_and(|p| p.stands(&key, "", ts)) {
            return Ok(said);
        }
        let after = self.on_disk()?;
        let (read, every) = self.read(&spec.id, after)?;
        let moved = read != key.files;
        if moved {
            let reads = &self.loaded.matchers.reads;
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
            return Ok(said);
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
        Ok(said)
    }

    /// The files a check reads that are on disk and not in HEAD, whether or not the change
    /// touches them: what is undone on disk and not in a commit is still pushed
    /// (`a_break_undone_on_disk_alone_is_not_cleared`).
    fn loose(&self, head: &Head, disk: &GitOid) -> Result<Vec<String>, Refusal> {
        if head.tree == *disk {
            return Ok(Vec::new());
        }
        let reads = &self.loaded.matchers.reads;
        let (was, is) = (self.listing(head.tree)?, self.listing(*disk)?);
        let ids: Vec<String> = (specs(&self.loaded.policy).into_iter())
            .map(|s| s.id)
            .filter(|id| files(reads, id, head.tree, &was).0 != files(reads, id, *disk, &is).0)
            .collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let all = self.changed(&head.tree, disk)?;
        let read: Vec<String> = (all.iter())
            .filter(|p| ids.iter().any(|id| reads.reads(id, p)))
            .cloned()
            .collect();
        Ok(if read.is_empty() { all } else { read })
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
