//! Gather a change set from git: `diff --raw` names each path and blob, `cat-file` reads the
//! blobs. Impure, argv arrays only (DESIGN.md section 8); which base to diff against is the
//! caller's (section 10.3).

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::JoinHandle;

use super::batch::each;
use super::change::{Blob, Change};

/// A git call that could not answer. Every variant refuses; nothing falls back to an empty
/// change set, because a diff that silently found nothing would pass every rule.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    /// `git` did not start.
    #[error("could not run `{}`: {source}", argv.join(" "))]
    Spawn {
        /// The call.
        argv: Vec<String>,
        /// The OS error.
        source: std::io::Error,
    },
    /// `git` exited non-zero.
    #[error("`{}` exited {}: {stderr}", argv.join(" "), status.map_or("by signal".to_owned(), |s| s.to_string()))]
    Failed {
        /// The call.
        argv: Vec<String>,
        /// Exit code, `None` on a signal.
        status: Option<i32>,
        /// Its stderr, first line.
        stderr: String,
    },
    /// `cat-file --batch` output this reader could not follow, or an object it does not have.
    #[error("git cat-file --batch: {what}")]
    Batch {
        /// What was wrong.
        what: String,
    },
    /// `diff --raw -z` output this reader could not follow.
    #[error("unreadable `git diff --raw` entry: {entry}")]
    Raw {
        /// The entry.
        entry: String,
    },
}

const SUBMODULE: &str = "160000";

/// Every file that differs between `base` and `tip` in `repo`, renames paired. A submodule side
/// is absent, so a path that became or replaced a gitlink reads as deleted or added; an absent
/// side is all zeroes in either object format.
pub fn changes(repo: &Path, base: &str, tip: &str) -> Result<Vec<Change>, GitError> {
    changes_in(repo, base, tip, None)
}

/// [`changes`], of those only the ones at a path in `only`. Renames are paired first, and a
/// path git names in bytes is matched as this reader shows it, so no pathspec does it
/// (`a_secret_in_a_merge_is_found_whatever_its_path_and_not_for_a_rename`).
pub fn changes_in(
    repo: &Path,
    base: &str,
    tip: &str,
    only: Option<&[String]>,
) -> Result<Vec<Change>, GitError> {
    let args = [
        "diff",
        "--raw",
        "-M",
        "-z",
        "--no-abbrev",
        "--no-color",
        "--end-of-options",
        base,
        tip,
        "--",
    ];
    let raw = git(repo, &args)?;
    let mut fields = raw
        .split(|&b| b == 0)
        .map(|f| String::from_utf8_lossy(f).into_owned());
    let mut raw = Vec::new();
    while let Some(entry) = fields.next() {
        if entry.is_empty() {
            continue;
        }
        let parts: Vec<&str> = entry
            .strip_prefix(':')
            .unwrap_or_default()
            .split(' ')
            .collect();
        let [old_mode, new_mode, old_sha, new_sha, status] = parts[..] else {
            return Err(GitError::Raw { entry });
        };
        let renamed = status.starts_with('R');
        let first = fields.next().ok_or_else(|| GitError::Raw {
            entry: entry.clone(),
        })?;
        let (from, path) = if renamed {
            let to = fields.next().ok_or_else(|| GitError::Raw {
                entry: entry.clone(),
            })?;
            (Some(first), to)
        } else {
            (None, first)
        };
        if only.is_some_and(|only| !only.contains(&path)) {
            continue;
        }
        let side = |mode: &str, sha: &str| {
            let none = sha.bytes().all(|b| b == b'0') || mode == SUBMODULE;
            (!none).then(|| sha.to_owned())
        };
        raw.push((path, from, side(old_mode, old_sha), side(new_mode, new_sha)));
    }
    let shas: Vec<String> = (raw.iter())
        .flat_map(|(_, _, old, new)| [old, new])
        .flatten()
        .cloned()
        .collect();
    let mut read = Vec::with_capacity(shas.len());
    each(repo, &shas, |object| {
        read.push(object.map(|o| Blob::of(&o.bytes)));
    })?;
    let mut blobs = read.into_iter().zip(&shas);
    let mut blob = |side: Option<String>| match side.and_then(|_| blobs.next()) {
        None => Ok(None),
        Some((Some(blob), _)) => Ok(Some(blob)),
        Some((None, sha)) => Err(GitError::Batch {
            what: format!("this clone does not hold {sha}"),
        }),
    };
    raw.into_iter()
        .map(|(path, from, old, new)| {
            Ok(Change {
                path,
                from,
                old: blob(old)?,
                new: blob(new)?,
            })
        })
        .collect()
}

/// The merge base of `a` and `b`.
pub fn merge_base(repo: &Path, a: &str, b: &str) -> Result<String, GitError> {
    let out = git(repo, &["merge-base", "--end-of-options", a, b])?;
    Ok(String::from_utf8_lossy(&out).trim().to_owned())
}

/// Run `git` with `args` in `repo` and return its stdout. A non-zero exit is an error
/// carrying the first stderr line; the caller that expects one matches on `Failed`.
pub fn git(repo: &Path, args: &[&str]) -> Result<Vec<u8>, GitError> {
    git_with(repo, args, None, &[])
}

/// [`git`] with bytes on stdin (closed when `None`) and `env` on top of the inherited one.
pub fn git_with(
    repo: &Path,
    args: &[&str],
    stdin: Option<&[u8]>,
    env: &[(&str, &str)],
) -> Result<Vec<u8>, GitError> {
    answer(args, git_output(repo, args, stdin, env)?)
}

/// The variables that name the repository, index and objects git acts on.
pub const AIMS: [&str; 6] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
];

/// [`git_with`] on the repository at `repo` alone: of [`AIMS`], only `env`'s reach it, so a
/// hook's `GIT_DIR` aims it at no other
/// (`a_git_dir_in_the_environment_never_aims_before_at_the_clone`).
pub fn git_in(repo: &Path, args: &[&str], env: &[(&str, &str)]) -> Result<Vec<u8>, GitError> {
    let mut cmd = command(repo, args, &[]);
    for name in AIMS {
        cmd.env_remove(name);
    }
    let out = (cmd.envs(env.iter().copied()).stdin(Stdio::null()).output())
        .map_err(|source| unspawned(args, source))?;
    answer(args, out)
}

fn answer(args: &[&str], out: std::process::Output) -> Result<Vec<u8>, GitError> {
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(GitError::Failed {
            argv: argv(args),
            status: out.status.code(),
            stderr: stderr.lines().next().unwrap_or_default().to_owned(),
        });
    }
    Ok(out.stdout)
}

/// [`git_with`] returning the whole output whatever the exit, for a caller that reads
/// stdout on failure too (`push --porcelain`). Only a spawn failure is an error. Stdin is
/// fed from a thread while the output drains, so a child that fills stdout before it reads
/// its input (`cat-file --batch`) cannot deadlock; a child that exits early is its own
/// answer, not a broken pipe. Replace refs are never followed, the commit graph is never
/// read, and a partial clone never fetches an object on demand: a `git replace --graft` or an
/// edited graph file would show a history the root does not name, and a reader of evidence
/// must not touch the network (`a_replace_graft_does_not_hide_the_change`). `GIT_CONFIG` is
/// dropped: it steers `git config` alone, and a config read must see what `git push` sees
/// (`a_mirror_push_is_refused_because_git_hides_its_deletions`). `GIT_ICASE_PATHSPECS`
/// and `GIT_GLOB_PATHSPECS` are dropped: a path is read as written, where `icase` matches
/// another file and `ls-tree` refuses both
/// (`a_pathspec_variable_in_the_environment_changes_no_reading`).
pub fn git_output(
    repo: &Path,
    args: &[&str],
    stdin: Option<&[u8]>,
    env: &[(&str, &str)],
) -> Result<std::process::Output, GitError> {
    let mut child = command(repo, args, env)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .spawn()
        .map_err(|source| unspawned(args, source))?;
    let feeder = stdin.map(|bytes| feed(&mut child, bytes.to_vec()));
    let out = child
        .wait_with_output()
        .map_err(|source| unspawned(args, source))?;
    if let Some(feeder) = feeder
        && let Err(e) = feeder.join().expect("the feeder thread does not panic")
        && e.kind() != std::io::ErrorKind::BrokenPipe
    {
        return Err(unspawned(args, e));
    }
    Ok(out)
}

/// [`git_with`] with its stdout handed to `read` as it comes. What `read` refuses is the
/// answer, whatever the exit; an exit that is not zero is one too.
pub(crate) fn streamed(
    repo: &Path,
    args: &[&str],
    stdin: Vec<u8>,
    read: impl FnOnce(&mut dyn BufRead) -> Result<(), GitError>,
) -> Result<(), GitError> {
    let mut child = command(repo, args, &[])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|source| unspawned(args, source))?;
    let feeder = feed(&mut child, stdin);
    let mut pipe = child.stderr.take().expect("stderr was piped");
    let stderr = std::thread::spawn(move || {
        let mut said = Vec::new();
        let _ = pipe.read_to_end(&mut said);
        said
    });
    let mut out = BufReader::new(child.stdout.take().expect("stdout was piped"));
    let got = read(&mut out);
    drop(out);
    let status = child.wait().map_err(|source| unspawned(args, source))?;
    let _ = feeder.join();
    let stderr = stderr.join().unwrap_or_default();
    if got.is_ok() && status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&stderr);
    let failed = GitError::Failed {
        argv: argv(args),
        status: status.code(),
        stderr: stderr.lines().next().unwrap_or_default().to_owned(),
    };
    match status.success() || stderr.is_empty() {
        true => got.and(Err(failed)),
        false => Err(failed),
    }
}

fn unspawned(args: &[&str], source: std::io::Error) -> GitError {
    GitError::Spawn {
        argv: argv(args),
        source,
    }
}

fn feed(child: &mut Child, bytes: Vec<u8>) -> JoinHandle<std::io::Result<()>> {
    let mut pipe = child.stdin.take().expect("stdin was piped");
    std::thread::spawn(move || pipe.write_all(&bytes))
}

fn command(repo: &Path, args: &[&str], env: &[(&str, &str)]) -> Command {
    let mut cmd = Command::new("git");
    cmd.args(["-c", "core.commitGraph=false"])
        .args(args)
        .current_dir(repo)
        .env_remove("GIT_CONFIG")
        .env_remove("GIT_ICASE_PATHSPECS")
        .env_remove("GIT_GLOB_PATHSPECS")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .envs(env.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

/// `word` as one `sh` argument inside a backtick span: as is when every character is plain,
/// single-quoted otherwise, and `placeholder` when it holds a backtick, which no span can
/// show, starts with `-`, which quoting does not stop git from reading as an option, holds
/// a control character other than tab, which quoting does not stop from ending a line, or
/// holds U+FFFD, the mark of bytes already lost. A ref, remote or path git accepts can hold
/// `$(`, `;`, `#`, a quote or a backtick, and a message that names a command to run must
/// not hand them to the shell or let them end the span
/// (`roots_skips_a_ref_the_writer_would_not_write_with_a_note`).
pub fn quoted(word: &str, placeholder: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./:@+,%".contains(c);
    if word.starts_with('-')
        || word.contains('`')
        || word.contains('\u{fffd}')
        || word.chars().any(|c| c.is_control() && c != '\t')
    {
        placeholder.to_owned()
    } else if !word.is_empty() && word.chars().all(plain) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

fn argv(args: &[&str]) -> Vec<String> {
    std::iter::once("git")
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect()
}
