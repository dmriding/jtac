//! Every secret a push would carry: a push publishes each commit, so one a later commit takes
//! out still leaves (`a_secret_a_later_commit_took_out_still_stops_the_push`).

use std::path::Path;

use jtac_checks::diff::Finding;
use jtac_checks::diff::git::{GitError, changes, changes_in, git, git_with};
use jtac_checks::diff::secrets;
use jtac_checks::git::git as run;
use jtac_core::GitOid;

use crate::repo::Head;

/// One secret, and where it would leave from.
pub struct Secret {
    /// The commit that adds it; `None` for a line on disk no commit holds.
    pub commit: Option<String>,
    /// The commit to go back to before it.
    pub back: Option<String>,
    /// A merge came after it, so `back` is where the branch left what the remote holds, and
    /// what was merged is to be merged again.
    pub again: bool,
    /// What and where.
    pub finding: Finding,
    /// What it is of, to know it again by. Never shown and never written down.
    pub text: String,
}

impl Secret {
    /// Where it is, as `jtac because --secret` takes it: the commit too, since a later one
    /// can put another string on the same line.
    pub fn place(&self) -> String {
        let at = format!("{}:{}", self.finding.path, self.finding.line);
        match &self.commit {
            Some(commit) => format!("{}:{at}", &commit[..12]),
            None => at,
        }
    }

    /// Whether the remote holds this very line already: anywhere in what `held` names, or in
    /// this file on any branch of `remote`. To be moved, copied or rebased is not to leak; a
    /// line that holds it and more is another (`a_line_the_remote_holds_part_of_is_new`). A key
    /// of many lines is not looked for, and a search that fails found nothing.
    pub fn known(&self, repo: &Path, held: &[String], remote: Option<&str>) -> bool {
        if self.text.contains('\n') {
            return false;
        }
        let found = |revs: &[String], path: Option<&str>| {
            let mut args = vec![
                "--literal-pathspecs",
                "grep",
                "-hIF",
                "--no-color",
                "--no-line-number",
                "--no-column",
                "-f",
                "-",
            ];
            args.extend(revs.iter().map(String::as_str));
            args.push("--");
            args.extend(path);
            let out = match revs.is_empty() {
                true => return false,
                false => git_with(repo, &args, Some(self.text.as_bytes()), &[]),
            };
            let out = String::from_utf8_lossy(&out.unwrap_or_default()).into_owned();
            out.lines().any(|line| line.trim() == self.text)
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

/// The secret `at` names, as [`Secret::place`] spells it: read in that commit, or on disk over
/// `head`, never from what a push would carry, so it is the same string whatever the remote.
pub fn named(
    repo: &Path,
    head: &Head,
    disk: &GitOid,
    at: &str,
) -> Result<Option<Secret>, GitError> {
    let hex = |c: &str| c.len() >= 7 && c.bytes().all(|b| b.is_ascii_hexdigit());
    let (commit, rest) = match at.split_once(':').filter(|(c, _)| hex(c)) {
        Some((c, rest)) => {
            let spec = format!("{c}^{{commit}}");
            let out = run(repo, &["rev-parse", "--verify", "--quiet", &spec]);
            (out.ok(), rest)
        }
        None => (None, at),
    };
    let found: Vec<Secret> = match commit {
        Some(out) => {
            let commit = String::from_utf8_lossy(&out).trim().to_owned();
            let listed = run(repo, &["rev-list", "--parents", "-n1", &commit])?;
            let listed = String::from_utf8_lossy(&listed).into_owned();
            let parents: Vec<&str> = listed.split_whitespace().skip(1).collect();
            (added(repo, &commit, &parents)?.into_iter())
                .map(|(finding, text)| secret(Some(&commit), None, finding, text))
                .collect()
        }
        None => (secrets(&changes(repo, &head.commit.hex(), &disk.hex())?).into_iter())
            .map(|(finding, text)| secret(None, None, finding, text))
            .collect(),
    };
    let here = |s: &Secret| format!("{}:{}", s.finding.path, s.finding.line) == rest;
    Ok(found.into_iter().find(here))
}

fn secret(commit: Option<&str>, back: Option<&str>, finding: Finding, text: String) -> Secret {
    Secret {
        commit: commit.map(str::to_owned),
        back: back.map(str::to_owned),
        again: false,
        finding,
        text,
    }
}

/// What `commit` adds that none of `parents` holds. A merge is read only in its own files, or a
/// merge of the default branch would answer for every commit on it.
fn added(repo: &Path, commit: &str, parents: &[&str]) -> Result<Vec<(Finding, String)>, GitError> {
    let own = match parents.len() > 1 {
        true => Some(merged(repo, commit)?),
        false => None,
    };
    if own.as_ref().is_some_and(Vec::is_empty) {
        return Ok(Vec::new());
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
    Ok(found.unwrap_or_default())
}

/// What `tip` and the uncommitted `tree` over it add.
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
    let mut left = commit.as_str();
    while let Some((_, parents)) = rows.iter().find(|(c, _)| *c == left) {
        let Some(first) = parents.first() else { break };
        left = first;
    }
    let left = (!rows.iter().any(|(c, _)| *c == left)).then_some(left);
    let mut out = Vec::new();
    for (i, (commit, parents)) in rows.iter().enumerate() {
        let again = merge.is_some_and(|m| i <= m);
        let back = match again {
            true => left,
            false => parents.first().copied(),
        };
        let found = added(repo, commit, parents)?.into_iter();
        out.extend(found.map(|(finding, text)| Secret {
            again: again && back.is_some(),
            ..secret(Some(commit), back, finding, text)
        }));
    }
    if *tree != tip.tree {
        let found = secrets(&changes(repo, &commit, &tree.hex())?);
        out.extend(
            found
                .into_iter()
                .map(|(f, text)| secret(None, None, f, text)),
        );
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
