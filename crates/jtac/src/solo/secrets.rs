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
    /// The commit to go back to before it, where every one since has one parent.
    pub back: Option<String>,
    /// What and where.
    pub finding: Finding,
    /// What it is of, to know it again by. Never shown and never written down.
    pub text: String,
}

impl Secret {
    /// Where it is, as `jtac because --secret` takes it.
    pub fn place(&self) -> String {
        format!("{}:{}", self.finding.path, self.finding.line)
    }

    /// Whether the remote holds this very line already: anywhere in what `held` names, or in
    /// this file on any branch of `remote`. To be moved, copied or rebased is not to leak. A
    /// key of many lines is not looked for, and a search that fails found nothing.
    pub fn known(&self, repo: &Path, held: &[String], remote: Option<&str>) -> bool {
        if self.text.contains('\n') {
            return false;
        }
        let found = |revs: &[String], path: Option<&str>| {
            let mut args = vec!["--literal-pathspecs", "grep", "-qF", "-f", "-"];
            args.extend(revs.iter().map(String::as_str));
            args.push("--");
            args.extend(path);
            !revs.is_empty() && git_with(repo, &args, Some(self.text.as_bytes()), &[]).is_ok()
        };
        if found(held, None) {
            return true;
        }
        let Some(remote) = remote else {
            return false;
        };
        let under = format!("refs/remotes/{remote}/");
        let refs = git(repo, &["for-each-ref", "--format=%(refname)", &under]);
        let refs = String::from_utf8_lossy(&refs.unwrap_or_default()).into_owned();
        let refs: Vec<String> = refs.lines().map(str::to_owned).collect();
        (refs.chunks(REFS)).any(|some| found(some, Some(&self.finding.path)))
    }
}

/// How many refs one command line names.
const REFS: usize = 200;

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
    let rows: Vec<(&str, Vec<&str>)> = (listed.lines())
        .map(|line| line.split_once(' ').unwrap_or((line, "")))
        .map(|(commit, parents)| (commit, parents.split_whitespace().collect()))
        .collect();
    let merge = rows.iter().rposition(|(_, parents)| parents.len() > 1);
    let mut out = Vec::new();
    for (i, (commit, parents)) in rows.iter().enumerate() {
        let own = match parents.len() > 1 {
            true => Some(merged(repo, commit)?),
            false => None,
        };
        if own.as_ref().is_some_and(Vec::is_empty) {
            continue;
        }
        let from: Vec<String> = match parents.is_empty() {
            true => vec![empty_tree(repo)?],
            false => parents.iter().map(|p| (*p).to_owned()).collect(),
        };
        let mut found: Option<Vec<(Finding, String)>> = None;
        for parent in &from {
            let these = secrets(&changes_in(repo, parent, commit, own.as_deref())?);
            found = Some(match found {
                None => these,
                Some(all) => all.into_iter().filter(|f| these.contains(f)).collect(),
            });
        }
        let back = (parents.first()).filter(|_| merge.is_none_or(|m| i > m));
        let secret = |(finding, text)| Secret {
            commit: Some((*commit).to_owned()),
            back: back.map(|p| (*p).to_owned()),
            finding,
            text,
        };
        out.extend(found.unwrap_or_default().into_iter().map(secret));
    }
    if *tree != tip.tree {
        let found = secrets(&changes(repo, &commit, &tree.hex())?);
        out.extend(found.into_iter().map(|(finding, text)| Secret {
            commit: None,
            back: None,
            finding,
            text,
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
