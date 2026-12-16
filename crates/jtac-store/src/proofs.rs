//! `proofs/<key name hex>`: the last run of a check on the files it read (DESIGN.md section
//! 11.11), and the tree those files make on disk.

use std::path::Path;

use jtac_checks::git::{GitError, git_in, git_with};
use jtac_checks::{Proof, ProofKey};
use jtac_core::{GitOid, canonical_bytes, from_canonical};

use crate::{Store, StoreError, fs};

const GITLINK: &[u8] = b"160000 ";

/// What is on disk.
pub struct OnDisk {
    /// The tree a commit of it would hold.
    pub tree: GitOid,
    /// The files and submodules of that tree this work tree does not hold.
    pub absent: Vec<String>,
}

impl Store {
    /// The run kept under `key`. One that cannot be read is a miss.
    pub fn proof(&self, key: &ProofKey) -> Option<Proof> {
        let path = self.dir.join("proofs").join(fs::hex(&key.name().ok()?));
        from_canonical(&std::fs::read(path).ok()?).ok()
    }

    /// Keep `proof` in place of the last run under its key.
    pub fn put_proof(&self, proof: &Proof) -> Result<(), StoreError> {
        let name = fs::hex(&proof.key.name()?);
        fs::write(
            &self.dir.join("proofs").join(name),
            &canonical_bytes(proof)?,
        )
    }

    /// What a check run now reads, under the names git will give it. The tree is built in an
    /// index of its own, so neither the clone's nor HEAD moves, and its objects belong to no
    /// ref, so no push carries them. An ignored file, one only this clone excludes, and another
    /// repository inside this one are not in it. The copy keeps its source's time: git reads a file as edited by it when the edit
    /// came within one tick of the index.
    pub fn on_disk(&self) -> Result<OnDisk, StoreError> {
        std::fs::create_dir_all(&self.dir).map_err(StoreError::io(&self.dir))?;
        let scratch = tempfile::tempdir_in(&self.dir).map_err(StoreError::io(&self.dir))?;
        let index = scratch.path().join("index");
        let args = ["rev-parse", "--path-format=absolute", "--git-path", "index"];
        let own = git_with(&self.repo, &args, None, &[])?;
        let own = String::from_utf8_lossy(&own);
        let own = Path::new(own.trim_end_matches(['\n', '\r']));
        if own.exists() {
            std::fs::copy(own, &index).map_err(StoreError::io(own))?;
            let when = std::fs::metadata(own).and_then(|m| m.modified());
            std::fs::File::options()
                .write(true)
                .open(&index)
                .and_then(|copy| copy.set_modified(when?))
                .map_err(StoreError::io(&index))?;
        }
        let at = index.to_string_lossy();
        let (hex, absent) = written(&self.repo, &at)?;
        let format = if hex.len() == 40 { "sha1" } else { "sha256" };
        let tree = format!("{format}:{hex}")
            .parse()
            .map_err(|_| StoreError::Output {
                what: format!("`git write-tree` answered `{hex}`"),
            })?;
        Ok(OnDisk { tree, absent })
    }
}

/// Bring the index at `index` to what is on disk and write its tree; with it, what is absent.
/// Every mark that hides a file from git is cleared first where the file is there: the check
/// reads the disk, whatever the index says of it
/// (`a_file_git_was_told_to_hide_is_read_as_it_is_on_disk`).
fn written(repo: &Path, index: &str) -> Result<(String, Vec<String>), GitError> {
    let run = |args: &[&str], stdin: Option<&[u8]>| {
        let args = [&["-c", "core.sparseCheckout=false"], args].concat();
        git_with(repo, &args, stdin, &[("GIT_INDEX_FILE", index)])
    };
    let entries = run(&["ls-files", "-s", "-v", "-z"], None)?;
    let mut hidden = Vec::new();
    let mut links = Vec::new();
    let mut absent = Vec::new();
    for entry in entries.split(|b| *b == 0).filter(|e| !e.is_empty()) {
        let path = entry.splitn(2, |b| *b == b'\t').nth(1).unwrap_or_default();
        let name = String::from_utf8_lossy(path).into_owned();
        let at = repo.join(&name);
        let link = entry.get(2..).is_some_and(|e| e.starts_with(GITLINK));
        let sparse = matches!(entry[0], b'S' | b's') && at.symlink_metadata().is_err();
        if sparse || (link && at.is_dir() && !checked_out(&at)?) {
            absent.push(name);
            continue;
        }
        if matches!(entry[0], b'S' | b'a'..=b'z') {
            hidden.extend([path, b"\0"].concat());
        }
        if link {
            links.push(name);
        }
    }
    if !hidden.is_empty() {
        for mark in ["--no-assume-unchanged", "--no-skip-worktree"] {
            run(&["update-index", mark, "-z", "--stdin"], Some(&hidden))?;
        }
    }
    run(&["add", "-u"], None)?;
    let others = run(&["ls-files", "-o", "--exclude-standard", "-z"], None)?;
    let mut new = Vec::new();
    for path in others.split(|b| *b == 0).filter(|p| !p.is_empty()) {
        if !path.ends_with(b"/") {
            new.extend([path, b"\0"].concat());
        }
    }
    if !new.is_empty() {
        let args = ["update-index", "--add", "--remove", "-z", "--stdin"];
        run(&args, Some(&new))?;
    }
    if !links.is_empty() {
        mark_edited(&run, &links)?;
    }
    let hex = run(&["write-tree", "--missing-ok"], None)?;
    Ok((String::from_utf8_lossy(&hex).trim().to_owned(), absent))
}

/// What of its index the work tree at `repo` does not hold as its index has it: an entry
/// sparse checkout or an index bit hides, a submodule not checked out, and what `git status`
/// says differs (`a_check_main_is_not_held_whole_for_is_not_run_there`).
pub fn unheld(repo: &Path) -> Result<Vec<String>, GitError> {
    let nul = |out: Vec<u8>| -> Vec<Vec<u8>> {
        (out.split(|b| *b == 0).filter(|e| !e.is_empty()))
            .map(<[u8]>::to_vec)
            .collect()
    };
    let mut out = Vec::new();
    for entry in nul(git_in(repo, &["ls-files", "-s", "-v", "-z"], &[])?) {
        let path = entry.splitn(2, |b| *b == b'\t').nth(1).unwrap_or_default();
        let name = String::from_utf8_lossy(path).into_owned();
        let link = entry.get(2..).is_some_and(|e| e.starts_with(GITLINK));
        if entry[0] != b'H' || (link && !checked_out(&repo.join(&name))?) {
            out.push(name);
        }
    }
    let status = [
        "status",
        "--porcelain",
        "-z",
        "--untracked-files=no",
        "--ignore-submodules=none",
    ];
    for entry in nul(git_in(repo, &status, &[])?) {
        out.push(String::from_utf8_lossy(entry.get(3..).unwrap_or_default()).into_owned());
    }
    Ok(out)
}

/// Whether the submodule at `at` is checked out, and each one inside it
/// (`a_check_that_reads_what_is_not_checked_out_is_not_run`).
fn checked_out(at: &Path) -> Result<bool, GitError> {
    if !at.join(".git").exists() {
        return Ok(false);
    }
    if !at.join(".gitmodules").exists() {
        return Ok(true);
    }
    let dir = at.join(".git");
    let env = [
        ("GIT_DIR", &*dir.to_string_lossy()),
        ("GIT_WORK_TREE", &*at.to_string_lossy()),
    ];
    let entries = git_with(at, &["ls-files", "-s", "-z"], None, &env)?;
    for entry in (entries.split(|b| *b == 0)).filter(|e| e.starts_with(GITLINK)) {
        let path = entry.splitn(2, |b| *b == b'\t').nth(1).unwrap_or_default();
        let inner = at.join(&*String::from_utf8_lossy(path));
        if inner.is_dir() && !checked_out(&inner)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// A submodule with edits of its own has no commit to name, so it is given one nothing holds:
/// what a check made of it is kept for no tree anyone could push. What git does not track
/// there is not an edit, or a build in it would stop every push.
fn mark_edited(
    run: &impl Fn(&[&str], Option<&[u8]>) -> Result<Vec<u8>, GitError>,
    links: &[String],
) -> Result<(), GitError> {
    let mut args = vec![
        "--literal-pathspecs",
        "diff-files",
        "--name-only",
        "--ignore-submodules=untracked",
        "-z",
        "--",
    ];
    args.extend(links.iter().map(String::as_str));
    let edited = run(&args, None)?;
    let width = run(&["rev-parse", "HEAD"], None)?.trim_ascii().len();
    for path in edited.split(|b| *b == 0).filter(|p| !p.is_empty()) {
        let path = String::from_utf8_lossy(path);
        let entry = format!("160000,{},{path}", "1".repeat(width));
        run(&["update-index", "--cacheinfo", &entry], None)?;
    }
    Ok(())
}
