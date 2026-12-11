//! Every secret a push would carry: a push publishes each commit, so one a later commit takes
//! out still leaves (`a_secret_a_later_commit_took_out_still_stops_the_push`).

use std::path::Path;

use jtac_checks::diff::Finding;
use jtac_checks::diff::git::{GitError, changes, changes_in, git, git_with};
use jtac_checks::diff::secrets;
use jtac_core::GitOid;

use crate::repo::Head;

/// One secret, and where it would leave from.
pub struct Secret {
    /// The commit that adds it; `None` for a line on disk no commit holds.
    pub commit: Option<String>,
    /// What and where.
    pub finding: Finding,
}

/// What `tip` and the uncommitted `tree` over it add. A merge is read for what it holds that
/// none of its parents does, or a merge of the default branch would answer for every commit
/// on it.
pub fn leaving(
    repo: &Path,
    tip: &Head,
    tree: &GitOid,
    not: &[String],
) -> Result<Vec<Secret>, GitError> {
    let commit = tip.commit.hex();
    let mut args = vec![
        "rev-list",
        "--parents",
        "--topo-order",
        "--reverse",
        &commit,
    ];
    args.extend(not.iter().map(String::as_str));
    let listed = String::from_utf8_lossy(&git(repo, &args)?).into_owned();
    let mut out = Vec::new();
    for line in listed.lines() {
        let (commit, parents) = line.split_once(' ').unwrap_or((line, ""));
        let parents: Vec<&str> = parents.split_whitespace().collect();
        let own = match parents.len() > 1 {
            true => merged(repo, commit)?,
            false => Vec::new(),
        };
        if parents.len() > 1 && own.is_empty() {
            continue;
        }
        let from: Vec<String> = match parents.is_empty() {
            true => vec![empty_tree(repo)?],
            false => parents.into_iter().map(str::to_owned).collect(),
        };
        let mut found: Option<Vec<Finding>> = None;
        for parent in &from {
            let these = secrets(&changes_in(repo, parent, commit, &own)?);
            found = Some(match found {
                None => these,
                Some(all) => all.into_iter().filter(|f| these.contains(f)).collect(),
            });
        }
        out.extend(found.unwrap_or_default().into_iter().map(|finding| Secret {
            commit: Some(commit.to_owned()),
            finding,
        }));
    }
    if *tree != tip.tree {
        let found = secrets(&changes(repo, &commit, &tree.hex())?);
        out.extend(found.into_iter().map(|finding| Secret {
            commit: None,
            finding,
        }));
    }
    Ok(out)
}

/// The tree that holds nothing, in this repository's format.
pub fn empty_tree(repo: &Path) -> Result<String, GitError> {
    let args = ["hash-object", "-t", "tree", "--stdin"];
    let hex = git_with(repo, &args, Some(b""), &[])?;
    Ok(String::from_utf8_lossy(&hex).trim().to_owned())
}

/// The files of a merge that are none of its parents'.
fn merged(repo: &Path, commit: &str) -> Result<Vec<String>, GitError> {
    let args = [
        "diff-tree",
        "-c",
        "-r",
        "-z",
        "--name-only",
        "--no-commit-id",
        commit,
    ];
    let out = git(repo, &args)?;
    let path = |p: &[u8]| String::from_utf8_lossy(p).into_owned();
    Ok((out.split(|b| *b == 0))
        .filter(|p| !p.is_empty())
        .map(path)
        .collect())
}
