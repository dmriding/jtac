//! `jtac check --before` under the clone's own gate (DESIGN.md section 11.11): a check run on
//! origin's default branch, in a work tree beside the clone's, says whether it fails without
//! the change. What it comes to counts for that change alone.

use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::process::Command;

use jtac_checks::git::{AIMS, git_in};
use jtac_checks::{
    CAPTURE_CAP, Context, Proof, ProofKey, Ran, Spec, files, output_reaped, run_reaped,
};
use jtac_core::{GitOid, Outcome};
use jtac_gate::solo::Standing;
use jtac_store::{OnDisk, unheld};

use super::ledger::Run;
use super::run::some;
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
    /// came to is a note, and the verdict that follows reads it. Each runs in main's tree made
    /// anew, so nothing a check before it wrote is read as main's
    /// (`a_check_that_writes_in_mains_tree_leaves_nothing_for_the_next`); only a run to its
    /// end, on every file it reads as main has it, is kept. What each came to is returned for
    /// the ledger, `skipped` where it showed nothing of main.
    pub(super) fn before(
        &self,
        head: &Head,
        span: &Span,
        rows: &[Row],
        here: &OnDisk,
        named: bool,
        notes: &mut Vec<String>,
    ) -> Result<Vec<Run>, Refusal> {
        let failed = |r: &&Row| named || (r.check.standing == Standing::Failed && !r.same);
        let due: Vec<&Spec> = (rows.iter().filter(failed))
            .filter_map(|r| r.spec.as_ref())
            .collect();
        if due.is_empty() {
            notes.push("no check failed on this change, so none ran on main".to_owned());
            return Ok(Vec::new());
        }
        let Some(base) = &span.commit else {
            return Err(refuse::no_main());
        };
        let common = self.common()?;
        let _turn = turn(&common)?;
        let scoped = due
            .iter()
            .any(|s| s.before_env.values().any(|v| v.contains("{head}")));
        let change = match scoped {
            true => self.commit_of(head, &here.tree)?,
            false => head.commit.hex(),
        };
        let reads = &self.loaded.matchers.reads;
        let (was, is) = (self.listing(span.tree)?, self.listing(here.tree)?);
        let mut kept = Vec::new();
        let nothing = |spec: &Spec| Run::of(spec, None, Outcome::Skipped, 0);
        for (n, spec) in due.iter().enumerate() {
            let id = plain(&spec.id);
            let cwd = match self.side(base, &common) {
                Ok(cwd) => cwd,
                Err(e) if n > 0 => {
                    let rest: Vec<String> = (due[n..].iter())
                        .map(|s| format!("`{}`", plain(&s.id)))
                        .collect();
                    let why = e.what.trim_end_matches(['.', '\n']);
                    let show = if rest.len() == 1 { "shows" } else { "show" };
                    notes.push(format!("{} {show} nothing of main: {why}", rest.join(", ")));
                    kept.extend(due[n..].iter().map(|s| nothing(s)));
                    return Ok(kept);
                }
                Err(e) => return Err(e),
            };
            let ctx = Context {
                cwd,
                capture_cap: CAPTURE_CAP,
            };
            if let Some(why) = self.unlike(&ctx.cwd, base, span.tree, &spec.id)? {
                notes.push(format!("`{id}` shows nothing of main: {why}"));
                kept.push(nothing(spec));
                continue;
            }
            let ran = run_reaped(&spec.before(base, &change), &ctx);
            let came = match came(&ran) {
                Ok(came) => came,
                Err(why) => {
                    notes.push(format!("`{id}` shows nothing of main: {why}"));
                    kept.push(nothing(spec));
                    continue;
                }
            };
            for bytes in [&ran.stdout, &ran.stderr] {
                self.store.put_blob(bytes).map_err(Refusal::store)?;
            }
            let mut note = format!("`{id}` {came} on main at {}", &base[..12]);
            if came == "passes" && spec.before_env.is_empty() {
                note.push_str(
                    ". Where the change picks what it runs, as an affected-only run does, main \
                     ran its own pick: give the check `before_env`",
                );
            }
            notes.push(note);
            let proof = Proof {
                key: ProofKey::before(
                    spec,
                    files(reads, &spec.id, span.tree, &was).0,
                    files(reads, &spec.id, here.tree, &is).0,
                ),
                body: ran.body,
                ts: now()?,
            };
            self.store.put_proof(&proof).map_err(Refusal::store)?;
            kept.push(Run::of(
                spec,
                None,
                proof.body.outcome,
                proof.body.duration_ms,
            ));
        }
        Ok(kept)
    }

    /// Why the tree at `side` cannot show check `id` main's commit `base`, if it cannot: the
    /// install moved it to another commit or wrote what `id` reads, or sparse checkout or a
    /// submodule leaves it short (`a_file_mains_install_edits_shows_nothing_of_main`).
    fn unlike(
        &self,
        side: &Path,
        base: &str,
        tree: GitOid,
        id: &str,
    ) -> Result<Option<String>, Refusal> {
        if text(&git_in(side, &["rev-parse", "HEAD"], &[]).map_err(git)?) != base {
            return Ok(Some("the tree there is at another commit".to_owned()));
        }
        let held = OnDisk {
            tree,
            absent: unheld(side).map_err(git)?,
        };
        let lacks = self.missing(id, &held)?;
        Ok((!lacks.is_empty()).then(|| {
            format!(
                "it reads {}, which the tree there does not hold as main has it",
                some(&lacks)
            )
        }))
    }

    /// This clone's git dir, which every work tree of it shares.
    fn common(&self) -> Result<PathBuf, Refusal> {
        let args = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
        let out = jtac_checks::git::git(self.repo, &args).map_err(git)?;
        Ok(PathBuf::from(text(&out)))
    }

    /// The work tree main's commit `base` runs in, made anew for each check: added to the
    /// clone at `common` the first time, else reset and cleaned of all but what the install
    /// makes; then installed. No git it runs takes a repository from the environment.
    fn side(&self, base: &str, common: &Path) -> Result<PathBuf, Refusal> {
        let g = |dir: &Path, args: &[&str]| git_in(dir, args, &[]).map_err(git);
        let path = match repo::config(self.repo, "jtac.beforetree").map_err(git)? {
            Some(dir) => self.repo.join(dir),
            None => beside(common),
        };
        let install = self.loaded.policy.install.as_ref();
        if path.exists() {
            if !ours(&path, common) {
                return Err(refuse::not_side(&path));
            }
            g(&path, &["checkout", "-q", "--detach", "--force", base])?;
            let spared: Vec<String> = (install.iter().flat_map(|i| &i.makes))
                .map(|made| format!("/{made}"))
                .collect();
            let mut clean = vec!["clean", "-ffdxq"];
            for made in &spared {
                clean.extend(["-e", made]);
            }
            g(&path, &clean)?;
        } else {
            let (at, clone) = (path.to_string_lossy(), common.to_string_lossy());
            let add = ["worktree", "add", "-q", "--detach", &at, base];
            git_in(self.repo, &add, &[("GIT_DIR", &clone)])
                .map_err(|e| refuse::side_taken(&path, &e.to_string()))?;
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
        let mut cmd = Command::new(&install.run[0]);
        cmd.args(&install.run[1..]).current_dir(&path);
        for name in AIMS {
            cmd.env_remove(name);
        }
        let out = output_reaped(cmd).map_err(|e| fail(format!("did not start: {e}")))?;
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            let lines: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
            let tail = lines[lines.len().saturating_sub(TAIL)..].join("\n  | ");
            let code = out
                .status
                .code()
                .map_or("a signal".to_owned(), |c| c.to_string());
            return Err(fail(match tail.is_empty() {
                true => format!("exited {code}"),
                false => format!("exited {code}:\n  | {tail}\n"),
            }));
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
        let out = jtac_checks::git::git_with(self.repo, &args, None, &who).map_err(git)?;
        Ok(text(&out))
    }
}

/// What a run on main says of it, or why it says nothing: a run cut short or never started
/// is no failure of main's (`a_run_on_main_cut_short_lets_nothing_through`).
fn came(ran: &Ran) -> Result<&'static str, &'static str> {
    match ran.body.outcome {
        _ if ran.absent => Err("its program is not here"),
        Outcome::Pass => Ok("passes"),
        Outcome::Fail => Ok("fails"),
        _ => Err("it did not run to its end"),
    }
}

/// Whether `path` is the top of a work tree jtac added to the clone at `common` and marked:
/// no other is reset or cleaned (`a_path_jtac_did_not_make_is_never_cleaned`).
fn ours(path: &Path, common: &Path) -> bool {
    let args = [
        "rev-parse",
        "--path-format=absolute",
        "--absolute-git-dir",
        "--show-toplevel",
    ];
    let Ok(out) = git_in(path, &args, &[]) else {
        return false;
    };
    let out = text(&out);
    let lines: Vec<&str> = out.lines().collect();
    let [dir, top] = lines.as_slice() else {
        return false;
    };
    let same = |a: &Path, b: &Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
    let dir = Path::new(dir);
    same(Path::new(top), path)
        && dir
            .parent()
            .is_some_and(|up| same(up, &common.join("worktrees")))
        && dir.join(MARK).is_file()
}

/// One `--before` at a time in a clone, from the reset of main's tree to the last result
/// kept: a reset or clean under a running check would be kept as main's failure
/// (`only_one_before_runs_in_a_clone_at_a_time`).
fn turn(common: &Path) -> Result<File, Refusal> {
    let at = common.join("jtac").join("before.lock");
    let io = |e: std::io::Error| Refusal::store(format!("{}: {e}", at.display()));
    std::fs::create_dir_all(common.join("jtac")).map_err(io)?;
    let file = (File::options().create(true).truncate(false).write(true))
        .open(&at)
        .map_err(io)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(refuse::busy()),
        Err(TryLockError::Error(e)) => Err(io(e)),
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
