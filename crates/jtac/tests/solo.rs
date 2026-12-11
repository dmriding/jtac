//! The clone's own gate (DESIGN.md section 11.11) through real pushes to a bare remote: what
//! stops one, what lets it go, and that nothing of jtac's leaves with it.

use jtac_testkit::Repo;
use serde_json::Value;

const POLICY: &str = "version = 3\n\
    [checks.web]\nrun = [\"git\", \"grep\", \"-q\", \"good\", \"--\", \"web/a.txt\"]\nreads = [\"web/**\"]\n\
    [checks.api]\nrun = [\"git\", \"grep\", \"-q\", \"good\", \"--\", \"api/a.txt\"]\nreads = [\"api/**\"]\n\
    [files]\nunchecked = [\"**/*.md\"]\n";

struct Ran {
    code: i32,
    stdout: String,
    stderr: String,
}

fn ran(repo: &Repo, program: &str, args: &[&str]) -> Ran {
    let out = repo.command(program, args);
    Ran {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8(out.stdout).unwrap(),
        stderr: String::from_utf8(out.stderr).unwrap(),
    }
}

fn jtac(repo: &Repo, args: &[&str]) -> Ran {
    ran(repo, env!("CARGO_BIN_EXE_jtac"), args)
}

fn json(repo: &Repo, args: &[&str]) -> (i32, Value) {
    let r = jtac(repo, &[args, &["--json"]].concat());
    let text = if r.stdout.is_empty() {
        r.stderr
    } else {
        r.stdout
    };
    (r.code, serde_json::from_str(&text).unwrap())
}

fn push(repo: &Repo, refspec: &str) -> Ran {
    ran(repo, "git", &["push", "origin", refspec])
}

fn gone(repo: &Repo, refspec: &str) -> String {
    let r = push(repo, refspec);
    assert_eq!(r.code, 0, "{}", r.stderr);
    r.stderr
}

fn stopped(repo: &Repo, refspec: &str) -> String {
    let r = push(repo, refspec);
    assert_ne!(r.code, 0, "{}", r.stderr);
    r.stderr
}

fn standing<'a>(v: &'a Value, id: &str) -> &'a str {
    let checks = v["checks"].as_array().unwrap();
    let row = checks.iter().find(|c| c["id"] == id);
    row.unwrap()["standing"].as_str().unwrap()
}

fn kinds(v: &Value) -> Vec<&str> {
    let stops = v["stops"].as_array().unwrap();
    stops.iter().map(|s| s["kind"].as_str().unwrap()).collect()
}

/// The clone's policy and hook, where `jtac init` will put them.
fn own_gate(repo: &Repo, policy: &str) {
    repo.write(".git/jtac/policy.toml", policy.as_bytes());
    let exe = env!("CARGO_BIN_EXE_jtac").replace('\\', "/");
    let script = format!("#!/bin/sh\nexec '{exe}' hook pre-push \"$@\"\n");
    let hook = repo.write(".git/hooks/pre-push", script.as_bytes());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let _ = hook;
}

/// A remote whose `main` passes both checks, and a clone of it on `feature`. `policy` is the
/// clone's.
fn clone_with(policy: &str) -> (Repo, Repo) {
    let origin = Repo::bare(&[]);
    let seed = Repo::clone_of(&origin);
    seed.write(".gitignore", b"*.profraw\n");
    seed.write("web/a.txt", b"good\n");
    seed.write("api/a.txt", b"good\n");
    seed.write("README.md", b"one\n");
    seed.commit("base");
    seed.git(&["push", "-q", "origin", "HEAD:refs/heads/main"]);
    let repo = Repo::clone_of(&origin);
    own_gate(&repo, policy);
    repo.git(&["switch", "-qc", "feature"]);
    (origin, repo)
}

fn cloned() -> (Repo, Repo) {
    clone_with(POLICY)
}

#[test]
fn a_push_goes_when_the_checks_its_change_touches_have_passed_and_takes_nothing_of_jtacs() {
    let (origin, repo) = cloned();
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("web");
    let said = stopped(&repo, "feature");
    assert!(
        said.contains("not run on these files yet: `web`\n"),
        "{said}"
    );
    assert!(said.contains("Run `jtac check`"), "{said}");
    let (code, v) = json(&repo, &["status"]);
    assert_eq!((code, kinds(&v)), (1, vec!["unproved"]), "{v}");
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, &v["banner"]), (0, &"CLEARED HOT".into()), "{v}");
    assert_eq!(
        (standing(&v, "web"), standing(&v, "api")),
        ("passed", "untouched")
    );
    assert_eq!(v["notes"], Value::Array(vec![]), "{v}");
    assert_eq!(json(&repo, &["status"]).0, 0);
    let said = gone(&repo, "feature");
    assert!(said.contains("cleared: `web` passed\n"), "{said}");
    let refs = origin.git(&["for-each-ref", "--format=%(refname)"]);
    assert_eq!(refs, "refs/heads/feature\nrefs/heads/main");
    assert_eq!(repo.git(&["for-each-ref", "refs/jtac"]), "");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    repo.write("README.md", b"two\n");
    repo.commit("docs");
    let said = gone(&repo, "feature");
    assert!(
        said.contains("cleared: `web` passed\n"),
        "no file of it changed: {said}"
    );
}

#[test]
fn a_check_that_failed_stops_the_push_until_it_passes() {
    let (_origin, repo) = cloned();
    repo.write("web/a.txt", b"bad\n");
    repo.commit("web");
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, &v["banner"]), (1, &"ABORT".into()), "{v}");
    assert_eq!(kinds(&v), ["failed"]);
    let said = stopped(&repo, "feature");
    assert!(
        said.contains("check `web` failed on these files, exit 1"),
        "{said}"
    );
    assert!(
        said.contains("Run `git grep -q good -- web/a.txt`"),
        "{said}"
    );
    repo.write("web/a.txt", b"good, again\n");
    let (code, v) = json(&repo, &["check", "web"]);
    assert_eq!((code, &v["banner"]), (0, &"PASS".into()), "{v}");
    repo.commit("fixed");
    gone(&repo, "feature");
}

#[test]
fn a_failed_check_shows_the_end_of_what_it_printed() {
    let policy = "version = 3\n[checks.web]\nrun = [\"git\", \"cat-file\", \"-t\", \"nope\"]\n";
    let (_origin, repo) = clone_with(policy);
    repo.write("web/a.txt", b"edited\n");
    repo.commit("web");
    let r = jtac(&repo, &["check"]);
    assert_eq!(r.code, 1);
    assert!(
        r.stdout
            .contains("     | fatal: Not a valid object name nope\n"),
        "{}",
        r.stdout
    );
    let said = stopped(&repo, "feature");
    assert!(
        said.contains("  | fatal: Not a valid object name nope\n"),
        "{said}"
    );
}

/// The quick order: prove it, then commit it.
#[test]
fn a_pass_on_what_is_on_disk_stands_once_it_is_committed() {
    let (_origin, repo) = cloned();
    repo.write("web/a.txt", b"good, again\n");
    repo.write("web/new.txt", b"new\n");
    repo.git(&["add", "web/a.txt"]);
    let before = repo.git(&["status", "--porcelain"]);
    let (code, v) = json(&repo, &["check"]);
    assert_eq!(code, 0, "{v}");
    let note = v["notes"][0].as_str().unwrap();
    assert!(
        note.contains("read it: `web/a.txt`, `web/new.txt`."),
        "{note}"
    );
    assert_eq!(
        repo.git(&["status", "--porcelain"]),
        before,
        "the index is the dev's"
    );
    repo.git(&["commit", "-qm", "half of it"]);
    let said = stopped(&repo, "feature");
    assert!(said.contains("not run on these files yet: `web`"), "{said}");
    repo.commit("the rest");
    gone(&repo, "feature");
}

#[test]
fn a_second_worktree_and_another_branch_take_the_pass() {
    let (_origin, repo) = cloned();
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("web");
    assert_eq!(json(&repo, &["check"]).0, 0);
    let linked = Repo::empty();
    let at = linked.path().to_string_lossy().into_owned();
    repo.git(&["worktree", "add", "-q", "-b", "other", &at]);
    linked.write("README.md", b"two\n");
    linked.git(&["commit", "-qam", "docs"]);
    gone(&linked, "other");
}

/// A run on files that moved under it is no one tree's.
#[test]
fn a_run_whose_files_changed_under_it_is_not_kept() {
    let policy = "version = 3\n[checks.web]\nrun = [\"git\", \"config\", \"-f\", \"web/out\", \"a.b\", \"c\"]\nreads = [\"web/**\"]\n";
    let (_origin, repo) = clone_with(policy);
    repo.write("web/a.txt", b"edited\n");
    repo.commit("web");
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, kinds(&v)), (1, vec!["unproved"]), "{v}");
    let note = v["notes"][0].as_str().unwrap();
    assert!(
        note.starts_with("`web/out` changed while check `web` ran"),
        "{note}"
    );
    repo.write(".git/info/exclude", b"/web/out\n");
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, &v["notes"]), (0, &Value::Array(vec![])), "{v}");
}

#[test]
fn a_secret_a_later_commit_took_out_still_stops_the_push() {
    let (_origin, repo) = cloned();
    let key = format!("{}{}", "AKIA", "ABCDEFGHIJKLMNOP");
    repo.write("notes.md", format!("{key}\n").as_bytes());
    let added = repo.commit("notes");
    repo.write("notes.md", b"gone\n");
    repo.commit("take it out");
    let said = stopped(&repo, "feature");
    assert!(said.contains("JT-SEC-001"), "{said}");
    assert!(
        said.contains(&format!("git commit --fixup {}", &added[..12])),
        "{said}"
    );
    assert!(!said.contains(&key), "{said}");
    repo.git(&["tag", "v1"]);
    assert!(
        stopped(&repo, "v1").contains("JT-SEC-001"),
        "a tag publishes it too"
    );
    repo.git(&["tag", "-d", "v1"]);
    repo.git(&["reset", "-q", "--hard", "origin/main"]);
    repo.write("notes.md", format!("{key}\n").as_bytes());
    let (code, v) = json(&repo, &["check"]);
    assert_eq!(
        (code, kinds(&v)),
        (1, vec!["secret"]),
        "before the commit: {v}"
    );
}

/// One that already left is no news at each push after it, and a merge of the default branch
/// answers for none of the commits it brings.
#[test]
fn a_secret_the_remote_already_holds_stops_nothing() {
    let (origin, repo) = cloned();
    let key = format!("{}{}", "AKIA", "ABCDEFGHIJKLMNOP");
    let other = Repo::clone_of(&origin);
    other.write("theirs.md", format!("{key}\n").as_bytes());
    other.commit("theirs");
    other.git(&["push", "-q", "origin", "main"]);
    repo.write("README.md", b"two\n");
    repo.commit("docs");
    repo.git(&["fetch", "-q", "origin"]);
    repo.git(&["merge", "-q", "--no-edit", "origin/main"]);
    gone(&repo, "feature");
}

/// The failure is found by running the check there, on a clone that has what it needs, and
/// never by jtac on a bare copy of main, where it would fail for want of that.
#[test]
fn a_check_that_failed_before_the_change_lets_the_push_go_and_says_so() {
    let (_origin, repo) = cloned();
    repo.write("web/a.txt", b"bad\n");
    repo.commit("bad on main");
    repo.git(&[
        "push",
        "-q",
        "--no-verify",
        "origin",
        "HEAD:refs/heads/main",
    ]);
    repo.write("web/b.txt", b"mine\n");
    repo.commit("web");
    assert_eq!(json(&repo, &["check"]).0, 1);
    let said = stopped(&repo, "feature");
    let main = repo.git(&["rev-parse", "origin/main"]);
    assert!(
        said.contains(&format!("`git switch --detach {}`", &main[..12])),
        "{said}"
    );
    repo.git(&["switch", "-q", "--detach", "origin/main"]);
    let r = jtac(&repo, &["check", "web"]);
    assert_eq!(r.code, 1);
    assert!(r.stdout.contains("and not by this change"), "{}", r.stdout);
    repo.git(&["switch", "-q", "feature"]);
    let said = gone(&repo, "feature");
    assert!(
        said.contains("`web` failed, exit 1, as it did before this change"),
        "{said}"
    );
}

#[test]
fn a_check_this_machine_cannot_run_is_never_called_passed_and_stops_nothing() {
    let policy = "version = 3\n\
        [checks.e2e]\nci = { workflow = \".github/workflows/ci.yml\" }\n\
        [checks.gone]\nrun = [\"no-such-program-here\"]\n\
        [checks.loose]\nrun = [\"git\", \"cat-file\", \"-t\", \"nope\"]\nrequired = false\n";
    let (_origin, repo) = clone_with(policy);
    repo.write("web/a.txt", b"edited\n");
    repo.commit("web");
    let said = stopped(&repo, "feature");
    assert!(
        said.contains("not run on these files yet: `gone`\n"),
        "{said}"
    );
    let (code, v) = json(&repo, &["check"]);
    assert_eq!(code, 0, "{v}");
    for id in ["e2e", "gone"] {
        assert_eq!(standing(&v, id), "elsewhere");
    }
    let said = gone(&repo, "feature");
    for part in [
        "`e2e` not proven here: CI runs it",
        "`gone` not proven here: no `no-such-program-here` on this machine",
        "`loose` failed, exit 128 (not required)",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
}

/// A push from an editor or a bare shell sees another `PATH`: what was proved stands, what was
/// not is not excused, and another version of the tool is asked again.
#[cfg(unix)]
#[test]
fn a_shell_that_cannot_see_a_tool_lets_no_check_through() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let policy = "version = 3\n[checks.web]\nrun = [\"deno\"]\n";
    let (_origin, repo) = clone_with(policy);
    let path = std::env::var("PATH").unwrap();
    let git = std::env::split_paths(&path).map(|d| d.join("git"));
    let git = git.into_iter().find(|g| g.is_file()).unwrap();
    let bin = |name: &str| repo.path().join(".git").join(name);
    for (dir, version) in [("bare", None), ("one", Some("1")), ("two", Some("2"))] {
        std::fs::create_dir(bin(dir)).unwrap();
        symlink(&git, bin(dir).join("git")).unwrap();
        if let Some(v) = version {
            let script = format!("#!/bin/sh\necho {v}\n");
            let tool = repo.write(&format!(".git/{dir}/deno"), script.as_bytes());
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    repo.write("web/a.txt", b"edited\n");
    repo.commit("web");
    let under = |dir: &str, args: &[&str]| {
        let path = bin(dir).to_string_lossy().into_owned();
        let out = repo.command_with(env!("CARGO_BIN_EXE_jtac"), args, &[("PATH", &path)]);
        out.status.code().unwrap()
    };
    assert_eq!(under("bare", &["status"]), 1, "never run");
    assert_eq!(under("one", &["check"]), 0);
    assert_eq!(under("one", &["status"]), 0);
    assert_eq!(under("bare", &["status"]), 0, "it passed");
    assert_eq!(under("two", &["status"]), 1, "another version");
}

#[test]
fn a_policy_in_a_commit_outranks_the_clones_own() {
    let (origin, repo) = cloned();
    let status = |repo: &Repo| jtac(repo, &["status"]).stderr;
    let other = Repo::clone_of(&origin);
    other.write(".jtac/policy.toml", b"version = 1\n");
    other.commit("the team's");
    other.git(&["push", "-q", "origin", "main"]);
    assert_eq!(status(&repo), "", "before this clone has seen it");
    repo.git(&["fetch", "-q", "origin"]);
    assert!(status(&repo).contains("HEAD has no `.jtac/policy.toml`"));
    assert!(stopped(&repo, "feature").contains("HEAD has no `.jtac/policy.toml`"));
    repo.git(&["merge", "-q", "--ff-only", "origin/main"]);
    let r = jtac(&repo, &["check", "web"]);
    assert_eq!(r.code, 2);
    assert!(
        r.stderr
            .contains("names one check, and a root needs them all"),
        "{}",
        r.stderr
    );
}

#[test]
fn the_fence_holds_and_jtacs_own_refs_and_deletions_are_told_apart() {
    let (_origin, repo) = cloned();
    repo.write("README.md", b"two\n");
    repo.commit("docs");
    gone(&repo, "feature:main");
    let said = stopped(&repo, "+feature~1:main");
    assert!(said.contains("takes back"), "{said}");
    assert!(stopped(&repo, ":main").contains("deletes a protected branch"));
    gone(&repo, "feature");
    gone(&repo, "+feature~1:feature");
    gone(&repo, ":feature");
    let said = stopped(&repo, "HEAD:refs/jtac/roots/ab/abc");
    assert!(said.contains("is jtac's own ref"), "{said}");
    repo.git(&["tag", "v1"]);
    gone(&repo, "v1");
    gone(&repo, ":v1");
}

#[test]
fn a_clone_that_cannot_name_the_default_branch_is_refused_and_a_new_remote_is_all_change() {
    let (_origin, repo) = cloned();
    repo.git(&["remote", "set-head", "origin", "--delete"]);
    let r = jtac(&repo, &["status"]);
    assert_eq!(r.code, 2);
    assert!(
        r.stderr.contains("git remote set-head origin --auto"),
        "{}",
        r.stderr
    );
    let bare = Repo::bare(&[]);
    let new = Repo::clone_of(&bare);
    own_gate(&new, POLICY);
    new.write("web/a.txt", b"good\n");
    new.write("api/a.txt", b"good\n");
    new.commit("first");
    let (code, v) = json(&new, &["check"]);
    assert_eq!(code, 0, "{v}");
    assert_eq!(
        (standing(&v, "web"), standing(&v, "api")),
        ("passed", "passed")
    );
    gone(&new, "HEAD:refs/heads/main");
}

#[test]
fn what_the_clones_own_gate_does_not_do_is_refused_by_name() {
    let (_origin, repo) = cloned();
    let rows: &[(&[&str], &str)] = &[
        (&["check", "--preview"], "`--preview` does nothing"),
        (&["check", "--base", "main"], "`--base` does nothing"),
        (&["check", "--push", "origin"], "`--push` does nothing"),
        (&["check", "wbe"], "names no check `wbe`"),
    ];
    for (args, want) in rows {
        let r = jtac(&repo, args);
        assert_eq!((r.code, r.stdout.as_str()), (2, ""), "{args:?}");
        assert!(r.stderr.contains(want), "{args:?}: {}", r.stderr);
    }
    repo.write(".git/jtac/policy.toml", b"version = 3\nnope = 1\n");
    let r = jtac(&repo, &["check"]);
    assert_eq!(r.code, 2);
    assert!(r.stderr.contains(".git/jtac/policy.toml"), "{}", r.stderr);
    assert!(stopped(&repo, "feature").contains(".git/jtac/policy.toml"));
}
