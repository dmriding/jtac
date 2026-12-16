//! `jtac check --before` under the clone's own gate (DESIGN.md section 11.11): a check run on
//! origin's default branch, in a work tree beside the clone's, says whether it fails without
//! the change. What it comes to counts for that change alone.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use jtac_checks::diff::git::git_with;
use jtac_checks::{CAPTURE_CAP, Context, Proof, ProofKey, Spec, files, run};
use jtac_core::{GitOid, Outcome};
use jtac_gate::solo::Standing;
use jtac_store::OnDisk;

use super::{Row, Solo, Span, git, now, refuse};
use crate::output::plain;
use crate::reason::shown;
use crate::refuse::Refusal;
use crate::repo::{self, Head};

/// In the side tree's git dir: jtac made the tree, so resetting and cleaning it takes nobody's
/// work (`a_path_jtac_did_not_make_is_never_cleaned`).
const MARK: &str = "jtac-before";

/// The lines of an install's output a refusal shows.
const TAIL: usize = 5;

impl Solo<'_> {
    /// Run the checks named, or each that failed on this change, on main's commit; what each
    /// came to is a note, and the verdict that follows reads it.
    pub(super) fn before(
        &self,
        head: &Head,
        span: &Span,
        rows: &[Row],
        here: &OnDisk,
        named: bool,
        notes: &mut Vec<String>,
    ) -> Result<(), Refusal> {
        let Some(base) = &span.commit else {
            return Err(refuse::no_main());
        };
        let failed = |r: &&Row| named || (r.check.standing == Standing::Failed && !r.same);
        let due: Vec<&Spec> = (rows.iter().filter(failed))
            .filter_map(|r| r.spec.as_ref())
            .collect();
        if due.is_empty() {
            notes.push("no check failed on this change, so none ran on main".to_owned());
            return Ok(());
        }
        let ctx = Context {
            cwd: self.side(base)?,
            capture_cap: CAPTURE_CAP,
        };
        let scoped = due
            .iter()
            .any(|s| s.before_env.values().any(|v| v.contains("{head}")));
        let change = match scoped {
            true => self.commit_of(head, &here.tree)?,
            false => head.commit.hex(),
        };
        let reads = &self.loaded.matchers.reads;
        let (was, is) = (self.listing(span.tree)?, self.listing(here.tree)?);
        for spec in due {
            let key = ProofKey::before(
                spec,
                files(reads, &spec.id, span.tree, &was).0,
                files(reads, &spec.id, here.tree, &is).0,
            );
            let ran = run(&spec.before(base, &change), &ctx);
            let id = plain(&spec.id);
            if ran.absent {
                notes.push(format!(
                    "`{id}` did not run on main: its program is not here"
                ));
                continue;
            }
            for bytes in [&ran.stdout, &ran.stderr] {
                self.store.put_blob(bytes).map_err(Refusal::store)?;
            }
            let came = match ran.body.outcome {
                Outcome::Pass => "passes",
                _ => "fails",
            };
            let mut note = format!("`{id}` {came} on main at {}", &base[..12]);
            if came == "passes" && spec.before_env.is_empty() {
                note.push_str(
                    ". Where the change picks what it runs, as an affected-only run does, main \
                     ran its own pick: give the check `before_env`",
                );
            }
            notes.push(note);
            let ts = now()?;
            let proof = Proof {
                key,
                body: ran.body,
                ts,
            };
            self.store.put_proof(&proof).map_err(Refusal::store)?;
        }
        Ok(())
    }

    /// The work tree main's commit `base` runs in: made beside the clone the first time, else
    /// reset and cleaned of all but what the install makes; then installed, with no `GIT_DIR`
    /// a hook set to aim the install's git at this clone.
    fn side(&self, base: &str) -> Result<PathBuf, Refusal> {
        let g = |dir: &Path, args: &[&str]| git_with(dir, args, None, &[]).map_err(git);
        let path = match repo::config(self.repo, "jtac.beforetree").map_err(git)? {
            Some(dir) => self.repo.join(dir),
            None => {
                let common = g(
                    self.repo,
                    &["rev-parse", "--path-format=absolute", "--git-common-dir"],
                )?;
                beside(Path::new(text(&common).as_str()))
            }
        };
        let install = self.loaded.policy.install.as_ref();
        if path.exists() {
            let ours = g(&path, &["rev-parse", "--absolute-git-dir"])
                .is_ok_and(|dir| Path::new(&text(&dir)).join(MARK).is_file());
            if !ours {
                return Err(refuse::not_side(&path));
            }
            g(&path, &["checkout", "-q", "--detach", "--force", base])?;
            let mut clean = vec!["clean", "-ffdxq"];
            for made in install.iter().flat_map(|i| &i.makes) {
                clean.extend(["-e", made]);
            }
            g(&path, &clean)?;
        } else {
            let at = path.to_string_lossy();
            g(
                self.repo,
                &["worktree", "add", "-q", "--force", "--detach", &at, base],
            )?;
            let dir = text(&g(&path, &["rev-parse", "--absolute-git-dir"])?);
            std::fs::write(Path::new(&dir).join(MARK), b"").map_err(|e| {
                refuse::side_install("git worktree add", &path, &format!("left no mark: {e}"))
            })?;
        }
        let Some(install) = install else {
            return Ok(path);
        };
        let run = shown(&install.run);
        let fail = |why: String| refuse::side_install(&run, &path, &why);
        let out = Command::new(&install.run[0])
            .args(&install.run[1..])
            .current_dir(&path)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .output()
            .map_err(|e| fail(format!("did not start: {e}")))?;
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            let lines: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
            let tail = lines[lines.len().saturating_sub(TAIL)..].join("\n  | ");
            let code = out
                .status
                .code()
                .map_or("a signal".to_owned(), |c| c.to_string());
            return Err(fail(format!("exited {code}:\n  | {tail}\n")));
        }
        match crate::install::uninstalled(&path, &self.loaded.policy) {
            Some(u) => Err(fail(format!("ran, and {}", u.what()))),
            None => Ok(path),
        }
    }

    /// A commit of `tree`, for `{head}`: HEAD where it is HEAD's tree, else one written over
    /// HEAD with a fixed author and date, so the same tree is the same commit.
    fn commit_of(&self, head: &Head, tree: &GitOid) -> Result<String, Refusal> {
        if *tree == head.tree {
            return Ok(head.commit.hex());
        }
        let who = [
            ("GIT_AUTHOR_NAME", "jtac"),
            ("GIT_AUTHOR_EMAIL", "jtac@localhost"),
            ("GIT_AUTHOR_DATE", "@0 +0000"),
            ("GIT_COMMITTER_NAME", "jtac"),
            ("GIT_COMMITTER_EMAIL", "jtac@localhost"),
            ("GIT_COMMITTER_DATE", "@0 +0000"),
        ];
        let (tree, parent) = (tree.hex(), head.commit.hex());
        let args = [
            "commit-tree",
            "--no-gpg-sign",
            &tree,
            "-p",
            &parent,
            "-m",
            "jtac: the work tree",
        ];
        let out = git_with(self.repo, &args, None, &who).map_err(git)?;
        Ok(text(&out))
    }
}

/// Beside the clone whose git dir is `common`: `<clone>.jtac-base`, or `<dir>.jtac-base` for a
/// bare one, so every work tree of a clone shares one.
fn beside(common: &Path) -> PathBuf {
    let clone = match common.file_name() {
        Some(name) if name == ".git" => common.parent().unwrap_or(common),
        _ => common,
    };
    let mut name = clone.file_name().map(OsString::from).unwrap_or_default();
    name.push(".jtac-base");
    clone.with_file_name(name)
}

fn text(out: &[u8]) -> String {
    String::from_utf8_lossy(out).trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_side_tree_sits_beside_the_clone_every_work_tree_shares() {
        let rows = [
            (
                "/workspace/example-app/.git",
                "/workspace/example-app.jtac-base",
            ),
            (
                "/workspace/example-app.git",
                "/workspace/example-app.git.jtac-base",
            ),
        ];
        for (common, want) in rows {
            assert_eq!(beside(Path::new(common)), Path::new(want), "{common}");
        }
    }
}
