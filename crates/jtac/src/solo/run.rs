//! `jtac check` and `jtac status` under the clone's own gate. A check runs on what is on disk,
//! committed or not, and its result holds for the files it read, so one that passes before the
//! commit is still good after it.

use jtac_checks::{Proof, ProofKey, Ran, Spec, absent, run};
use jtac_core::GitOid;
use jtac_gate::solo::Standing;

use super::{Judged, Row, Solo, now, out, refuse};
use crate::Printed;
use crate::cli::CheckArgs;
use crate::refuse::Refusal;
use crate::repo::Head;

/// How many paths a note names before it counts the rest.
const NAMED: usize = 5;

/// Nothing a remote already holds is leaving again.
fn unpushed() -> Vec<String> {
    vec!["--not".to_owned(), "--remotes".to_owned()]
}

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
                notes.extend(self.prove(spec)?);
                ran.push(spec.id.clone());
            }
        }
        let disk = self.on_disk()?;
        let mut j = self.judge(head, disk, &a.checks, &unpushed())?;
        j.notes.extend(notes);
        j.notes.extend(self.uncommitted(head, &disk, &j)?);
        let shown = out::out("check", &j, self.store, &ran, !a.checks.is_empty());
        Ok(Printed::verdict(out::render(&shown, a.json)?, shown.pass))
    }

    /// Whether a push of HEAD would go, with nothing run.
    pub fn status(&self, head: &Head, json: bool) -> Result<Printed, Refusal> {
        let j = self.judge(head, head.tree, &[], &unpushed())?;
        let shown = out::out("status", &j, self.store, &[], false);
        Ok(Printed::verdict(out::render(&shown, json)?, shown.pass))
    }

    fn on_disk(&self) -> Result<GitOid, Refusal> {
        self.store.on_disk().map_err(Refusal::store)
    }

    /// Run `spec` and keep what it came to, unless a file it reads changed under it: that run
    /// is no one tree's. Returns the note that says so.
    fn prove(&self, spec: &Spec) -> Result<Option<String>, Refusal> {
        let before = self.on_disk()?;
        let ran = match super::here(self.repo, &spec.argv[0]) {
            true => run(spec, &self.ctx),
            false => Ran {
                body: absent(spec),
                stdout: Vec::new(),
                stderr: Vec::new(),
            },
        };
        let after = self.on_disk()?;
        let reads = &self.loaded.matchers.reads;
        let mut moved = self.changed(&before, &after)?;
        moved.retain(|path| reads.reads(&spec.id, path));
        if !moved.is_empty() {
            return Ok(Some(format!(
                "{} changed while check `{}` ran and it reads it, so that run counts for \
                 nothing: run `jtac check` again. A file the check itself writes goes in \
                 `.gitignore`, or in `.git/info/exclude` to keep that to this clone",
                some(&moved),
                spec.id
            )));
        }
        for bytes in [&ran.stdout, &ran.stderr] {
            self.store.put_blob(bytes).map_err(Refusal::store)?;
        }
        let listing = match reads.any() {
            true => crate::repo::listing(self.repo, &after).map_err(super::git)?,
            false => Vec::new(),
        };
        let (files, _) = jtac_checks::files(reads, &spec.id, after, &listing);
        let proof = Proof {
            key: ProofKey::of(spec, files),
            body: ran.body,
            ts: now()?,
        };
        self.store.put_proof(&proof).map_err(Refusal::store)?;
        Ok(None)
    }

    /// The note for a pass that is not yet a commit's: the hook judges commits.
    fn uncommitted(
        &self,
        head: &Head,
        disk: &GitOid,
        j: &Judged,
    ) -> Result<Option<String>, Refusal> {
        let reads = &self.loaded.matchers.reads;
        let counted: Vec<&str> = (j.rows.iter())
            .filter(|r| !matches!(r.check.standing, Standing::Untouched | Standing::Elsewhere))
            .map(|r| r.check.id.as_str())
            .collect();
        let mut paths = self.changed(&head.tree, disk)?;
        paths.retain(|p| counted.iter().any(|id| reads.reads(id, p)));
        Ok((!paths.is_empty()).then(|| {
            format!(
                "not committed, and a check above read it: {}. A push sends commits: commit that \
                 and the pass stands, or set it aside and run `jtac check` again",
                some(&paths)
            )
        }))
    }
}

/// Whether `check` runs a row's check now. A failure runs again: what it reads may be off
/// this machine. One that failed before the change too waits to be named.
fn due(row: &Row, a: &CheckArgs) -> bool {
    match row.check.standing {
        Standing::Untouched | Standing::Elsewhere => false,
        Standing::Unproved | Standing::Failed => true,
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
