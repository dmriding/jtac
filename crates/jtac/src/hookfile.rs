//! The `pre-push` file `jtac init` installs (DESIGN.md section 11.3, hook rules): `#!/bin/sh`,
//! the version marker, and an `exec` of this binary by absolute path in single quotes. A file
//! jtac did not write is never edited or read for meaning: its owner gets the lines to add
//! and `--keep-hook` to say they are there, since no reading proves a line is reached. A hook
//! git cannot execute is a gate that is not there, so execute access is judged with the
//! bytes, the way git's own `access(X_OK)` does (`only_a_file_jtac_wrote_is_kept_or_rewritten`).

use std::path::{Path, PathBuf};

use jtac_checks::git::git;

use crate::init::ask;
use crate::refuse::Refusal;

/// Line 2 of every hook file jtac writes.
pub const MARKER: &str = "# jtac-hook v1";

/// The first git that runs a hook named in its config, and runs it before the hooks
/// directory's, so another tool that owns that directory keeps it.
pub const CONFIG_HOOKS: (u32, u32) = (2, 54);

/// The name jtac's hook has in git config: `hook.jtac.command` and `hook.jtac.event`.
pub const CONFIG_NAME: &str = "jtac";

/// What is at the hook's path now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// Nothing.
    Absent,
    /// A regular file with these bytes, and whether git can run it.
    File {
        /// Its bytes.
        bytes: Vec<u8>,
        /// This user has execute access; always true where there is no such thing.
        executable: bool,
    },
    /// A symlink to a regular file, and whether git can run it: git follows the link.
    Link {
        /// This user has execute access through the link.
        executable: bool,
    },
    /// A directory, a dangling symlink, or anything else jtac did not write.
    Other,
}

/// What init does at the hook's path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Install {
    /// The file is already the one init would write.
    Keep,
    /// Nothing is there.
    Write,
    /// A hook jtac wrote, naming a binary that moved.
    Rewrite,
    /// The right file, not executable.
    Chmod,
    /// A file jtac did not write, kept on `--keep-hook`.
    Foreign,
}

/// The `exec` line that hands git's arguments and stdin to `jtac hook pre-push`.
pub fn exec_line(exe: &str) -> String {
    format!("exec '{exe}' hook pre-push \"$@\"")
}

/// The lines that run jtac in a shell hook someone else wrote. Git's ref lines can be read
/// once, so they are saved, judged, then handed to the rest of the script
/// (`a_foreign_hook_shares_gits_ref_lines_with_jtac`). bash carries on past a failed `exec`
/// redirection, where the rest would read no lines and pass.
fn chain_lines(exe: &str) -> String {
    format!(
        "refs=$(cat) || exit 1\n\
         printf '%s\\n' \"$refs\" | '{exe}' hook pre-push \"$@\" || exit 1\n\
         [ -z \"$refs\" ] || exec <<JTAC_REFS || exit 1\n\
         $refs\n\
         JTAC_REFS\n"
    )
}

/// `exe` as both hooks put it, in single quotes, which a quote in the path would end early
/// (`a_quote_in_the_path_is_refused_for_the_file_and_the_config_entry`).
fn quotable(exe: &str) -> Result<&str, Refusal> {
    match exe.contains('\'') {
        true => Err(Refusal::init_hook_path(exe)),
        false => Ok(exe),
    }
}

/// The whole file for `exe`.
pub fn script(exe: &str) -> Result<String, Refusal> {
    Ok(format!(
        "#!/bin/sh\n{MARKER}\n{}\n",
        exec_line(quotable(exe)?)
    ))
}

/// Keep, write, rewrite, or chmod; `None` when the file is not one jtac wrote, unless `keep`
/// says the owner put jtac's lines in it, which is kept as `Foreign` only when git can run
/// it. A file with the marker and anything beyond the three lines was edited by hand and is
/// not rewritten.
pub fn judge(found: &Found, want: &str, keep: bool) -> Option<Install> {
    let (bytes, executable) = match found {
        Found::Absent => return Some(Install::Write),
        Found::Other => return None,
        Found::Link { executable } => {
            return (keep && *executable).then_some(Install::Foreign);
        }
        Found::File { bytes, executable } => (bytes, *executable),
    };
    if bytes == want.as_bytes() {
        return Some(if executable {
            Install::Keep
        } else {
            Install::Chmod
        });
    }
    if ours(bytes) {
        Some(Install::Rewrite)
    } else if keep && executable {
        Some(Install::Foreign)
    } else {
        None
    }
}

/// What `hook.jtac.command` runs: git hands it the hook's arguments and stdin.
pub fn command(exe: &str) -> Result<String, Refusal> {
    Ok(format!("'{}' hook pre-push", quotable(exe)?))
}

/// `major.minor` of `git version`'s line, as Linux, macOS and Windows builds spell it.
pub fn version(line: &str) -> (u32, u32) {
    let number = line.split_whitespace().nth(2).unwrap_or_default();
    let mut parts = number.split('.').map(|p| p.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

/// Whether the git here runs hooks named in config.
pub fn config_hooks(repo: &Path) -> Result<bool, Refusal> {
    let out = git(repo, &["version"]).map_err(|e| Refusal::repository(&e.into()))?;
    Ok(version(&String::from_utf8_lossy(&out)) >= CONFIG_HOOKS)
}

/// Whether git runs a hook named `jtac` at a push. `git hook list` prints the bare name only
/// for one it will run, so config that disables it or resets its events is git's to judge,
/// not read here by hand (`setup_says_set_up_only_where_git_runs_the_hook`).
pub fn listed(repo: &Path) -> Result<bool, Refusal> {
    let args = ["hook", "list", "-z", "pre-push"];
    let out = crate::repo::probe(repo, &args, 1).map_err(|e| Refusal::repository(&e))?;
    Ok(out.is_some_and(|o| o.split('\0').any(|name| name == CONFIG_NAME)))
}

/// Every `hook.jtac.command` value, in the clone's own config or in all of git's, in the
/// order git reads them: the last is the one it runs.
pub fn commands(repo: &Path, local: bool) -> Result<Vec<String>, Refusal> {
    let key = format!("hook.{CONFIG_NAME}.command");
    let mut args = vec!["config", "-z", "--get-all", &key];
    if local {
        args.insert(1, "--local");
    }
    let Some(out) = crate::repo::probe(repo, &args, 1).map_err(|e| Refusal::repository(&e))? else {
        return Ok(Vec::new());
    };
    let values = out.strip_suffix('\0').unwrap_or(&out);
    Ok(values.split('\0').map(str::to_owned).collect())
}

/// Whether `command` is one [`command`] wrote.
pub fn runs_jtac(command: &str) -> bool {
    command.starts_with('\'') && command.ends_with("' hook pre-push")
}

/// Whether `command` is someone's own hook: an empty one runs nothing and is nobody's.
pub fn foreign(command: &str) -> bool {
    !command.is_empty() && !runs_jtac(command)
}

/// Whether a hook file is the three lines jtac writes.
fn ours(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let lines: Vec<&str> = text.lines().collect();
    matches!(lines[..], ["#!/bin/sh", marker, exec]
        if (marker == "# jtac-hook" || marker.starts_with("# jtac-hook "))
            && exec.starts_with("exec '")
            && exec.ends_with("' hook pre-push \"$@\""))
}

/// The hook a push from this clone meets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Met {
    /// The file jtac writes.
    Jtac,
    /// Someone else's, which may or may not run jtac.
    Foreign,
    /// None that git can run.
    Nothing,
}

/// Which hook git runs for a push from `repo`: jtac's entry in config first, where git lists
/// it and the command it takes for it is jtac's.
pub fn met(repo: &Path) -> Result<Met, Refusal> {
    if config_hooks(repo)?
        && listed(repo)?
        && commands(repo, false)?.last().is_some_and(|c| runs_jtac(c))
    {
        return Ok(Met::Jtac);
    }
    let dir = dir(repo)?;
    if !dir.is_dir() {
        return Ok(Met::Nothing);
    }
    Ok(match read(&dir.join("pre-push"))? {
        Found::File {
            bytes,
            executable: true,
        } if ours(&bytes) => Met::Jtac,
        Found::File {
            executable: true, ..
        }
        | Found::Link { executable: true } => Met::Foreign,
        _ => Met::Nothing,
    })
}

/// The hooks directory git runs from, `core.hooksPath` honoured, as a path from `repo`.
pub fn dir(repo: &Path) -> Result<PathBuf, Refusal> {
    let out = git(repo, &["rev-parse", "--git-path", "hooks"])
        .map_err(|e| Refusal::repository(&e.into()))?;
    Ok(repo.join(String::from_utf8_lossy(&out).trim_end_matches(['\n', '\r'])))
}

/// This binary by absolute path with `/` separators, as `sh` reads it on every platform.
pub fn exe() -> Result<String, Refusal> {
    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|e| Refusal::exe(&e))?;
    let text = exe
        .to_str()
        .ok_or_else(|| Refusal::init_hook_path(&exe.to_string_lossy()))?;
    let text = match text.strip_prefix(r"\\?\") {
        Some(rest) => rest
            .strip_prefix(r"UNC\")
            .map_or(rest.to_owned(), |r| format!(r"\\{r}")),
        None => text.to_owned(),
    };
    Ok(text.replace('\\', "/"))
}

/// What is at `path`, not following a symlink.
pub fn read(path: &Path) -> Result<Found, Refusal> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Found::Absent),
        Err(e) => Err(Refusal::init_io("the pre-push hook", path, &e)),
        Ok(m) if m.is_file() => std::fs::read(path)
            .map(|bytes| Found::File {
                bytes,
                executable: executable(path),
            })
            .map_err(|e| Refusal::init_io("the pre-push hook", path, &e)),
        Ok(m) if m.is_symlink() && path.metadata().is_ok_and(|t| t.is_file()) => Ok(Found::Link {
            executable: executable(path),
        }),
        Ok(_) => Ok(Found::Other),
    }
}

/// `access(X_OK)`, git's own test: an execute bit this user does not hold is not one
/// (`a_hook_git_cannot_execute_is_made_executable`).
#[cfg(unix)]
fn executable(path: &Path) -> bool {
    rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_ok()
}

#[cfg(not(unix))]
fn executable(_: &Path) -> bool {
    true
}

/// Write `text` at `path`, executable, creating the hooks directory.
pub fn write(path: &Path, text: &str) -> Result<(), Refusal> {
    let io = |e: std::io::Error| Refusal::init_io("the pre-push hook", path, &e);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    std::fs::write(path, text).map_err(io)?;
    chmod(path)
}

/// Make `path` executable where a mode exists.
pub fn chmod(path: &Path) -> Result<(), Refusal> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| Refusal::init_io("the pre-push hook", path, &e))?;
    }
    let _ = path;
    Ok(())
}

impl Refusal {
    /// A hook file at the path that jtac did not write, or one `--keep-hook` names that git
    /// cannot run.
    pub fn init_foreign_hook(path: &Path, exe: &str) -> Self {
        let path = path.to_string_lossy();
        ask(
            format!("`{path}` exists and jtac did not write it."),
            "jtac never edits or reads a hook it did not write: the file is someone's own gate, \
             rewriting it would drop whatever it enforces, and no reading proves a line in it \
             is reached. Do not delete it to get past this.",
            format!(
                "Put the lines below at the top of `{path}`, under its `#!` line and before \
                 anything reads stdin, remove any other line there that runs jtac, make it \
                 executable, then run `jtac init --keep-hook`, \
                 which keeps the file unread; `git push` of a commit with no root must then \
                 be refused. A hook that is not a shell script runs jtac the same way: git's \
                 ref lines on its stdin, and no push when it exits non-zero.\n{}",
                chain_lines(exe)
            ),
        )
    }

    /// The binary's path cannot sit inside a single-quoted shell string.
    pub fn init_hook_path(exe: &str) -> Self {
        ask(
            format!("the jtac binary's path `{exe}` holds a single quote or is not UTF-8."),
            "The hook runs jtac by absolute path inside single quotes, so git runs this binary \
             and no other; a quote would end the string and run the rest as shell.",
            "Move the jtac binary to a directory whose path has no quote, then run the same \
             `jtac init` again from there.",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_versions_are_read_as_every_platform_spells_them() {
        for (line, want) in [
            ("git version 2.54.0", (2, 54)),
            ("git version 2.53.1\n", (2, 53)),
            ("git version 2.39.3 (Apple Git-145)", (2, 39)),
            ("git version 2.45.1.windows.1", (2, 45)),
            ("git version 3.0.0", (3, 0)),
            ("not git", (0, 0)),
        ] {
            assert_eq!(version(line), want, "{line}");
        }
        assert!(version("git version 3.0.0") >= CONFIG_HOOKS);
    }

    const EXE: &str = "/workspace/bin/jtac";

    #[test]
    fn the_script_is_the_shebang_the_marker_and_a_quoted_exec() {
        assert_eq!(
            script(EXE).unwrap(),
            "#!/bin/sh\n# jtac-hook v1\nexec '/workspace/bin/jtac' hook pre-push \"$@\"\n"
        );
        let r = script("/workspace/it's/jtac").unwrap_err();
        assert!(r.what.contains("single quote"), "{r:?}");
    }

    #[test]
    fn a_quote_in_the_path_is_refused_for_the_file_and_the_config_entry() {
        assert!(runs_jtac(&command(EXE).unwrap()));
        assert!(!runs_jtac("make lint"));
        for made in [
            script("/workspace/it's/jtac"),
            command("/workspace/it's/jtac"),
        ] {
            assert!(made.unwrap_err().what.contains("single quote"));
        }
    }

    #[test]
    fn only_a_file_jtac_wrote_is_kept_or_rewritten() {
        let want = script(EXE).unwrap();
        let moved = script("/workspace/old/jtac").unwrap();
        let file = |s: &str| Found::File {
            bytes: s.as_bytes().to_vec(),
            executable: true,
        };
        let plain = |s: &str| Found::File {
            bytes: s.as_bytes().to_vec(),
            executable: false,
        };
        let integrated = format!("#!/bin/sh\necho mine\n{}\n", exec_line(EXE));
        assert_eq!(
            judge(&file(&integrated), &want, true),
            Some(Install::Foreign)
        );
        assert_eq!(judge(&plain(&integrated), &want, true), None);
        assert_eq!(judge(&Found::Other, &want, true), None);
        let link = |executable| Found::Link { executable };
        assert_eq!(judge(&link(true), &want, true), Some(Install::Foreign));
        assert_eq!(judge(&link(false), &want, true), None);
        assert_eq!(judge(&link(true), &want, false), None);
        assert_eq!(judge(&plain(&want), &want, true), Some(Install::Chmod));
        let rows = [
            (Found::Absent, Some(Install::Write)),
            (file(&want), Some(Install::Keep)),
            (plain(&want), Some(Install::Chmod)),
            (file(&integrated), None),
            (plain(&moved), Some(Install::Rewrite)),
            (file(&moved), Some(Install::Rewrite)),
            (file(&moved.replace("v1", "v2")), Some(Install::Rewrite)),
            (file(&moved.replace('\n', "\r\n")), Some(Install::Rewrite)),
            (file(&format!("{moved}echo extra\n")), None),
            (file(&moved.replace("# jtac-hook v1", "# mine")), None),
            (
                file(&moved.replace("# jtac-hook v1", "# jtac-hookery")),
                None,
            ),
            (file(&moved.replace("#!/bin/sh", "#!/bin/bash")), None),
            (file(&moved.replace("pre-push", "pre-commit")), None),
            (file("#!/bin/sh\nexit 0\n"), None),
            (
                Found::File {
                    bytes: vec![0xff, 0xfe],
                    executable: true,
                },
                None,
            ),
            (Found::Other, None),
        ];
        for (found, install) in rows {
            assert_eq!(judge(&found, &want, false), install, "{found:?}");
        }
    }

    #[test]
    fn the_running_binary_is_absolute_with_forward_slashes() {
        let exe = exe().unwrap();
        assert!(!exe.contains('\\'), "{exe}");
        assert!(
            Path::new(&exe).is_absolute() || exe.starts_with("//"),
            "{exe}"
        );
    }
}
