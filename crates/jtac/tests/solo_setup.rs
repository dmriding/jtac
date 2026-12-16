//! `jtac init --solo` against throwaway repositories (DESIGN.md section 11.11).

use jtac_testkit::Repo;

fn jtac(repo: &Repo, args: &[&str]) -> (i32, String, String) {
    let out = repo.command(env!("CARGO_BIN_EXE_jtac"), args);
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn push(repo: &Repo) -> (i32, String) {
    let out = repo.command("git", &["push", "origin", "feature"]);
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn status(repo: &Repo) -> String {
    repo.git(&["status", "--porcelain", "--ignored=no"])
}

/// A clone of a remote with one commit on `main`, on branch `feature`.
fn cloned() -> (Repo, Repo) {
    let origin = Repo::bare(&[]);
    let seed = Repo::clone_of(&origin);
    seed.write(".gitignore", b"*.profraw\n");
    seed.write("web/a.txt", b"good\n");
    seed.commit("base");
    seed.git(&["push", "-q", "origin", "HEAD:refs/heads/main"]);
    let repo = Repo::clone_of(&origin);
    repo.git(&["switch", "-qc", "feature"]);
    (origin, repo)
}

fn config_hooks(repo: &Repo) -> bool {
    let line = repo.git(&["version"]);
    let number = line
        .split_whitespace()
        .nth(2)
        .unwrap_or_default()
        .to_owned();
    let mut parts = number.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) >= (2, 54)
}

fn leak(repo: &Repo) {
    let key = format!("key = \"{}{}\"\n", "AKIA", "ABCDEFGHIJKLMNOP");
    repo.write("src/a.py", key.as_bytes());
    repo.commit("leak");
}

#[cfg(unix)]
fn executable(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(not(unix))]
fn executable(_: &std::path::Path) {}

#[test]
fn setup_writes_nothing_git_status_shows_and_remove_takes_the_hook_out() {
    let (_origin, repo) = cloned();
    if !config_hooks(&repo) {
        let (code, _, err) = jtac(&repo, &["init", "--solo"]);
        assert_eq!(code, 2);
        assert!(err.contains("Install git 2.54 or later"), "{err}");
        assert!(!repo.path().join(".git/jtac/policy.toml").exists());
        return;
    }
    let (code, said, _) = jtac(&repo, &["init", "--solo", "--dry-run"]);
    assert_eq!(code, 0);
    assert!(said.contains("would write"), "{said}");
    assert!(!repo.path().join(".git/jtac/policy.toml").exists());
    let (code, said, err) = jtac(&repo, &["init", "--solo"]);
    assert_eq!(code, 0, "{err}");
    let policy = std::fs::read_to_string(repo.path().join(".git/jtac/policy.toml")).unwrap();
    assert!(policy.contains("version = 3"), "{policy}");
    assert!(
        said.contains("next: Make the checks the ones CI runs"),
        "{said}"
    );
    assert_eq!(status(&repo), "");
    leak(&repo);
    let (code, err) = push(&repo);
    assert_ne!(code, 0);
    assert!(err.contains("JT-SEC-001"), "{err}");
    let (_, again, _) = jtac(&repo, &["init", "--solo"]);
    assert!(!again.contains("wrote"), "{again}");
    let (code, said, _) = jtac(&repo, &["init", "--solo", "--remove"]);
    assert_eq!(code, 0);
    assert!(said.contains("removed"), "{said}");
    assert!(said.contains(".git/jtac"), "{said}");
    assert_eq!(status(&repo), "");
    assert_eq!(push(&repo).0, 0, "no hook, no gate");
}

const THEIRS: &str = "#!/bin/sh\n[ ! -e STOP ] || { echo the team says no >&2; exit 1; }\n";

/// Setup where a push already runs another hook, at `theirs`: jtac's goes in config, both
/// run, a push of nothing is known to be jtac's, and `--remove` leaves the other as it was.
#[cfg(unix)]
fn both_hooks_run(repo: &Repo, theirs: &std::path::Path) {
    let (code, said, err) = jtac(repo, &["init", "--solo"]);
    if !config_hooks(repo) {
        assert_eq!(code, 2, "{said}");
        assert!(err.contains("Install git 2.54 or later"), "{err}");
        return;
    }
    assert_eq!(code, 0, "{err}");
    assert!(said.contains("hook.jtac"), "{said}");
    assert_eq!(status(repo), "");
    leak(repo);
    let (code, err) = push(repo);
    assert_ne!(code, 0);
    assert!(err.contains("JT-SEC-001"), "{err}");
    repo.git(&["reset", "-q", "--hard", "HEAD^"]);
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("clean");
    repo.write("STOP", b"");
    let (code, err) = push(repo);
    assert_ne!(code, 0);
    assert!(err.contains("the team says no"), "{err}");
    std::fs::remove_file(repo.path().join("STOP")).unwrap();
    assert_eq!(push(repo).0, 0);
    let (code, err) = push(repo);
    assert_eq!(code, 0);
    assert!(!err.contains("judged nothing"), "jtac's hook ran: {err}");
    jtac(repo, &["init", "--solo", "--remove"]);
    let left = repo.command("git", &["config", "--get-regexp", "^hook\\."]);
    assert_eq!(left.status.code(), Some(1), "{left:?}");
    assert_eq!(std::fs::read_to_string(theirs).unwrap(), THEIRS);
}

/// A tool such as husky owns `core.hooksPath`, in the tracked files, and puts it back on
/// every install.
#[cfg(unix)]
#[test]
fn setup_leaves_git_status_empty_and_the_teams_hook_running() {
    let (_origin, repo) = cloned();
    let theirs = repo.write(".husky/pre-push", THEIRS.as_bytes());
    executable(&theirs);
    repo.commit("the team's hook");
    repo.git(&["config", "core.hooksPath", ".husky"]);
    both_hooks_run(&repo, &theirs);
}

/// A person's own `pre-push` in `.git/hooks`, which no commit holds.
#[cfg(unix)]
#[test]
fn setup_keeps_a_hook_file_in_the_hooks_directory_running() {
    let (_origin, repo) = cloned();
    let theirs = repo.write(".git/hooks/pre-push", THEIRS.as_bytes());
    executable(&theirs);
    both_hooks_run(&repo, &theirs);
}

/// Config that disables the hook or resets its events is git's to judge: setup asks it.
#[test]
fn setup_says_set_up_only_where_git_runs_the_hook() {
    let (_origin, repo) = cloned();
    if !config_hooks(&repo) {
        return;
    }
    repo.git(&["config", "hook.jtac.enabled", "false"]);
    for _ in 0..2 {
        let (code, said, err) = jtac(&repo, &["init", "--solo"]);
        assert_eq!(code, 2, "{said}");
        assert!(err.contains("git does not run it"), "{err}");
    }
    repo.git(&["config", "--unset", "hook.jtac.enabled"]);
    let (code, said, err) = jtac(&repo, &["init", "--solo"]);
    assert_eq!(code, 0, "{err}");
    let kept = |l: &str| l.starts_with("kept") && l.contains("hook.jtac");
    assert!(said.lines().any(kept), "{said}");
    let want = repo.git(&["config", "hook.jtac.command"]);
    repo.git(&["config", "--add", "hook.jtac.command", ""]);
    let (code, said, err) = jtac(&repo, &["init", "--solo"]);
    assert_eq!(code, 0, "{err}");
    assert!(
        !said.lines().any(kept),
        "git reads the empty command last: {said}"
    );
    assert_eq!(
        repo.git(&["config", "--get-all", "hook.jtac.command"]),
        want
    );
    leak(&repo);
    assert_ne!(push(&repo).0, 0);
}

/// A `hook.jtac` the person wrote runs something else: setup refuses it and `--remove`
/// leaves it.
#[test]
fn setup_and_remove_leave_a_hook_named_jtac_that_is_someone_elses() {
    let (_origin, repo) = cloned();
    repo.git(&["config", "hook.jtac.command", "make lint"]);
    repo.git(&["config", "hook.jtac.event", "pre-commit"]);
    if config_hooks(&repo) {
        let (code, _, err) = jtac(&repo, &["init", "--solo"]);
        assert_eq!(code, 2);
        assert!(
            err.contains("`make lint`, which is not jtac's hook"),
            "{err}"
        );
    }
    let (code, said, _) = jtac(&repo, &["init", "--solo", "--remove"]);
    assert_eq!(code, 0);
    assert!(said.contains("runs something other than jtac"), "{said}");
    let left = repo.git(&["config", "--get-regexp", "^hook\\.jtac\\."]);
    assert_eq!(
        left,
        "hook.jtac.command make lint\nhook.jtac.event pre-commit"
    );
}

/// The hook file the repository's `jtac init` writes: the same bytes setup would, which is why
/// setup writes none.
fn teams_hook(repo: &Repo) -> (std::path::PathBuf, String) {
    let teams = format!(
        "#!/bin/sh\n# jtac-hook v1\nexec '{}' hook pre-push \"$@\"\n",
        env!("CARGO_BIN_EXE_jtac")
    );
    let hook = repo.write(".git/hooks/pre-push", teams.as_bytes());
    executable(&hook);
    (hook, teams)
}

/// The person goes from their own gate to the team's: `--remove` takes the clone's entry
/// out before the team's policy is committed and after, and never the team's hook file.
#[test]
fn remove_works_after_the_repository_gains_a_gate() {
    let (_origin, repo) = cloned();
    if !config_hooks(&repo) {
        return;
    }
    let (code, _, err) = jtac(&repo, &["init", "--solo"]);
    assert_eq!(code, 0, "{err}");
    let (hook, teams) = teams_hook(&repo);
    repo.write(".jtac/policy.toml", b"version = 3\n");
    let (code, said, err) = jtac(&repo, &["init", "--solo", "--remove"]);
    assert_eq!(code, 0, "{err}");
    assert!(said.contains("removed"), "{said}");
    repo.commit("the team's gate");
    assert_eq!(jtac(&repo, &["init", "--solo"]).0, 2);
    let (code, said, err) = jtac(&repo, &["init", "--solo", "--remove"]);
    assert_eq!(code, 0, "{err}");
    assert!(said.contains("absent"), "{said}");
    let left = repo.command("git", &["config", "--get-regexp", "^hook\\."]);
    assert_eq!(left.status.code(), Some(1), "{left:?}");
    assert_eq!(std::fs::read_to_string(&hook).unwrap(), teams);
}

/// `--remove` reads no commit, so a branch with none takes the hook out too.
#[test]
fn remove_works_on_a_branch_with_no_commits() {
    let (_origin, repo) = cloned();
    if !config_hooks(&repo) {
        return;
    }
    assert_eq!(jtac(&repo, &["init", "--solo"]).0, 0);
    let (hook, teams) = teams_hook(&repo);
    repo.git(&["checkout", "-q", "--orphan", "fresh"]);
    let (code, said, err) = jtac(&repo, &["init", "--solo", "--remove"]);
    assert_eq!(code, 0, "{err}");
    assert!(said.contains("removed"), "{said}");
    assert_eq!(std::fs::read_to_string(&hook).unwrap(), teams);
}

#[test]
fn setup_is_refused_where_the_repository_has_a_gate() {
    let (_origin, repo) = cloned();
    repo.write(".jtac/policy.toml", b"version = 3\n");
    repo.commit("the team's gate");
    let (code, _, err) = jtac(&repo, &["init", "--solo"]);
    assert_eq!(code, 2);
    assert!(err.contains("its own gate runs here"), "{err}");
    assert!(!repo.path().join(".git/jtac/policy.toml").exists());
}

/// Setup writes the install a JavaScript tree's lockfile implies, the one CI runs, so a work
/// tree that never ran it is told to rather than failing every check.
#[test]
fn setup_writes_the_install_the_lockfile_implies() {
    let (_origin, repo) = cloned();
    repo.write("package.json", br#"{"scripts":{"lint":"eslint ."}}"#);
    repo.write("pnpm-lock.yaml", b"lockfileVersion: '9.0'\n");
    repo.commit("js");
    let (code, _, err) = jtac(&repo, &["init", "--solo"]);
    if !config_hooks(&repo) {
        assert_eq!(code, 2, "{err}");
        return;
    }
    assert_eq!(code, 0, "{err}");
    let text = std::fs::read_to_string(repo.path().join(".git/jtac/policy.toml")).unwrap();
    let install = jtac_policy::parse(&text).unwrap().install.unwrap();
    assert_eq!(install.run, ["pnpm", "install", "--frozen-lockfile"]);
    assert_eq!(install.makes, ["node_modules"]);
}
