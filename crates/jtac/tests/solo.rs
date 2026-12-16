//! The clone's own gate (DESIGN.md section 11.11) through real pushes to a bare remote: what
//! stops one, what lets it go, and that nothing of jtac's leaves with it.

use jtac_testkit::Repo;
use serde_json::Value;

const POLICY: &str = "version = 3\n\
    [checks.web]\nrun = [\"git\", \"grep\", \"-q\", \"good\", \"--\", \"web/a.txt\"]\nreads = [\"web/**\"]\n\
    [checks.api]\nrun = [\"git\", \"grep\", \"-q\", \"good\", \"--\", \"api/a.txt\"]\nreads = [\"api/**\"]\n\
    [files]\nunchecked = [\"**/*.md\", \"src/**\"]\n";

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
        note.contains("Not committed: `web/a.txt`, `web/new.txt`."),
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
    let back = repo.git(&["rev-parse", &format!("{added}^")]);
    let reset = format!("`git reset --soft {}`", &back[..12]);
    assert!(said.contains(&reset), "{said}");
    assert!(!said.contains(&key), "{said}");
    repo.git(&["tag", "v1"]);
    assert!(
        stopped(&repo, "v1").contains("JT-SEC-001"),
        "a tag publishes it too"
    );
    repo.git(&["tag", "-d", "v1"]);
    repo.git(&["reset", "--soft", &back[..12]]);
    repo.commit("notes, without it");
    assert_eq!(
        repo.git(&["show", "HEAD:notes.md"]),
        "gone",
        "the work is kept"
    );
    gone(&repo, "feature");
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

/// A failure main shares shows by a run of the check there, here by hand; `jtac check
/// --before` runs it in a tree with the install (`a_failure_main_shares_is_run_there_by_before`).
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
        said.contains(&format!(
            "`jtac check --before web` runs it there, at {}",
            &main[..12]
        )),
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

/// `[install]` for the tests of `--before`: `git init` makes `deps` and can run again.
const DEPS: &str = "[install]\nrun = [\"git\", \"init\", \"-q\", \"deps\"]\nmakes = [\"deps\"]\n";

/// A clone whose check `web` runs `run` on `web/a.txt`, `--before` pointed into `away`.
fn before_clone(run: &str, away: &Repo) -> (Repo, Repo) {
    install_clone(run, DEPS, away)
}

fn install_clone(run: &str, install: &str, away: &Repo) -> (Repo, Repo) {
    let policy = format!("version = 3\n[checks.web]\nrun = {run}\nreads = [\"web/**\"]\n{install}");
    away_clone(&policy, away)
}

/// A clone under `policy`, `--before` pointed into `away`.
fn away_clone(policy: &str, away: &Repo) -> (Repo, Repo) {
    let (origin, repo) = clone_with(policy);
    std::fs::create_dir(repo.path().join("deps")).unwrap();
    let side = away
        .path()
        .join("base")
        .to_string_lossy()
        .replace('\\', "/");
    repo.git(&["config", "jtac.beforetree", &side]);
    (origin, repo)
}

#[test]
fn a_failure_main_shares_is_run_there_by_before_and_let_through() {
    let away = Repo::empty();
    let nope = r#"["git", "grep", "-q", "nope", "--", "web/a.txt"]"#;
    let (_origin, repo) = before_clone(nope, &away);
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("web");
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, standing(&v, "web")), (1, "failed"), "{v}");
    stopped(&repo, "feature");
    let (code, v) = json(&repo, &["check", "--before"]);
    assert_eq!((code, standing(&v, "web")), (0, "failed_before"), "{v}");
    let main = repo.git(&["rev-parse", "origin/main"]);
    let said = format!("`web` fails on main at {}", &main[..12]);
    assert!(v["notes"].to_string().contains(&said), "{v}");
    assert!(away.path().join("base/deps/.git").is_dir());
    assert!(gone(&repo, "feature").contains("as it did before this change"));
    repo.write("web/a.txt", b"good, and more\n");
    repo.commit("web, again");
    let (code, v) = json(&repo, &["check"]);
    assert_eq!(
        (code, standing(&v, "web")),
        (1, "failed"),
        "another change: {v}"
    );
    away.write("base/web/stray.txt", b"left over\n");
    let (code, v) = json(&repo, &["check", "--before", "web"]);
    assert_eq!((code, standing(&v, "web")), (1, "failed_before"), "{v}");
    assert!(!away.path().join("base/web/stray.txt").exists());
}

#[test]
fn a_check_main_passes_stays_the_changes_failure() {
    let away = Repo::empty();
    let good = r#"["git", "grep", "-q", "good", "--", "web/a.txt"]"#;
    let (_origin, repo) = before_clone(good, &away);
    repo.write("web/a.txt", b"bad\n");
    repo.commit("web");
    let (code, v) = json(&repo, &["check", "--before"]);
    assert_eq!((code, standing(&v, "web")), (1, "failed"), "{v}");
    assert!(
        v["notes"]
            .to_string()
            .contains("give the check `before_env`"),
        "{v}"
    );
    let said = stopped(&repo, "feature");
    assert!(said.contains("so the failure is this change's"), "{said}");
    assert!(!said.contains("--before"), "{said}");
}

#[test]
fn a_check_that_keeps_failing_here_names_before_until_main_answers() {
    let away = Repo::empty();
    let good = r#"["git", "grep", "-q", "good", "--", "web/a.txt"]"#;
    let (_origin, repo) = before_clone(good, &away);
    let stop = |v: &Value, part: &str| v["stops"][0][part].as_str().unwrap().to_owned();
    let named = |v: &Value| stop(v, "what").contains("keeps failing");
    repo.write("web/a.txt", b"bad\n");
    for _ in 0..2 {
        let (code, v) = json(&repo, &["check"]);
        assert_eq!((code, kinds(&v)), (1, vec!["failed"]), "{v}");
        assert!(!named(&v), "one version of its files: {v}");
    }
    repo.commit("one");
    let (_, v) = json(&repo, &["check"]);
    assert!(!named(&v), "another commit, the same files: {v}");
    repo.write("web/a.txt", b"worse\n");
    repo.commit("two");
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, kinds(&v)), (1, vec!["failed"]), "{v}");
    let said = ", and keeps failing here: its last 4 runs, on 2 versions of the files it reads";
    assert!(stop(&v, "what").ends_with(said), "{v}");
    let first = "Before you change code for it, run `jtac check --before web`:";
    assert!(stop(&v, "how").starts_with(first), "{v}");
    let pushed = stopped(&repo, "feature");
    assert!(pushed.contains(said), "{pushed}");
    assert_eq!(json(&repo, &["check", "--before"]).0, 1);
    let ledger = repo.path().join(".git/jtac/ledger.jsonl");
    let kept = std::fs::read_to_string(&ledger).unwrap();
    let (older, last) = kept.rsplit_once('\n').unwrap();
    let mut line: Value = serde_json::from_str(last).unwrap();
    assert_eq!(line["main"][0]["outcome"], "pass", "{line}");
    line.as_object_mut().unwrap().remove("main");
    std::fs::write(&ledger, format!("{older}\n{line}")).unwrap();
    let pushed = stopped(&repo, "feature");
    assert!(
        pushed.contains("so the failure is this change's"),
        "{pushed}"
    );
    assert!(
        !pushed.contains("keeps failing"),
        "main's run for this change answers, on record or not: {pushed}"
    );
    std::fs::write(&ledger, &kept).unwrap();
    for text in ["worse still\n", "worse again\n", "worse yet\n"] {
        repo.write("web/a.txt", text.as_bytes());
        repo.commit(text);
        let (code, v) = json(&repo, &["check"]);
        assert_eq!(code, 1, "{v}");
        assert!(
            stop(&v, "how").starts_with("Run `git grep"),
            "main answered at this base: {v}"
        );
    }
    let pushed = stopped(&repo, "feature");
    assert!(!pushed.contains("keeps failing"), "{pushed}");
}

#[test]
fn a_check_that_fails_in_two_work_trees_says_how_many() {
    let (_origin, repo) = cloned();
    for text in ["bad\n", "worse\n"] {
        repo.write("web/a.txt", text.as_bytes());
        assert_eq!(json(&repo, &["check"]).0, 1);
    }
    let linked = Repo::empty();
    let at = linked.path().to_string_lossy().into_owned();
    repo.git(&["worktree", "add", "-q", "-b", "other", &at]);
    linked.write("web/a.txt", b"bad here too\n");
    let (code, v) = json(&linked, &["check"]);
    assert_eq!(code, 1, "{v}");
    let said =
        "its last 3 runs, on 3 versions of the files it reads, in 2 work trees of this clone";
    assert!(
        v["stops"][0]["what"].as_str().unwrap().ends_with(said),
        "{v}"
    );
}

#[cfg(unix)]
#[test]
fn a_run_cut_short_is_not_named_as_one_main_could_let_through() {
    let away = Repo::empty();
    let killed = r#"["sh", "-c", "grep -q cut web/a.txt && kill -9 $$; grep -q good web/a.txt"]"#;
    let (_origin, repo) = before_clone(killed, &away);
    repo.write("web/a.txt", b"cut\n");
    repo.commit("cut");
    assert_eq!(json(&repo, &["check"]).0, 1);
    for text in ["bad\n", "worse\n", "worse still\n"] {
        repo.write("web/a.txt", text.as_bytes());
        assert_eq!(json(&repo, &["check"]).0, 1);
    }
    let (_, v) = json(&repo, &["check"]);
    assert!(v["notes"].to_string().contains("Not committed"), "{v}");
    let pushed = stopped(&repo, "feature");
    assert!(
        pushed.contains("check `web` failed on these files, exit -9"),
        "{pushed}"
    );
    assert!(!pushed.contains("keeps failing"), "{pushed}");
}

#[test]
fn a_before_that_shows_nothing_of_main_is_not_asked_for_again() {
    let away = Repo::empty();
    let edits = "git init -q deps && echo more >> web/a.txt";
    let install = format!("[install]\nrun = [\"sh\", \"-c\", \"{edits}\"]\nmakes = [\"deps\"]\n");
    let good = r#"["git", "grep", "-q", "good", "--", "web/a.txt"]"#;
    let (_origin, repo) = install_clone(good, &install, &away);
    let how = |v: &Value| v["stops"][0]["how"].as_str().unwrap().to_owned();
    let mut v = Value::Null;
    for text in ["bad\n", "worse\n", "worse still\n"] {
        repo.write("web/a.txt", text.as_bytes());
        repo.commit(text);
        v = json(&repo, &["check"]).1;
    }
    assert!(how(&v).starts_with("Before you change code"), "{v}");
    let (code, v) = json(&repo, &["check", "--before", "web"]);
    assert_eq!(code, 1, "{v}");
    assert!(
        v["notes"].to_string().contains("shows nothing of main"),
        "{v}"
    );
    assert!(how(&v).starts_with("Run `git grep"), "it was asked: {v}");
    repo.write("web/a.txt", b"bad again\n");
    repo.commit("four");
    let (_, v) = json(&repo, &["check"]);
    assert!(how(&v).starts_with("Run `git grep"), "it was asked: {v}");
}

#[test]
fn a_path_jtac_did_not_make_is_never_cleaned() {
    let away = Repo::empty();
    let nope = r#"["git", "grep", "-q", "nope", "--", "web/a.txt"]"#;
    let (_origin, repo) = before_clone(nope, &away);
    let base = away
        .path()
        .join("base")
        .to_string_lossy()
        .replace('\\', "/");
    repo.git(&["worktree", "add", "-q", "--detach", &base, "origin/main"]);
    let mine = away.write("base/mine.txt", b"keep\n");
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("web");
    let (code, v) = json(&repo, &["check", "web", "--before"]);
    assert_eq!(code, 2, "{v}");
    assert!(
        v["error"]["what"]
            .as_str()
            .unwrap()
            .contains("is no work tree jtac made for this clone"),
        "{v}"
    );
    assert!(mine.is_file());
}

const NOPE: &str = r#"["git", "grep", "-q", "nope", "--", "web/a.txt"]"#;

fn what(v: &Value) -> &str {
    v["error"]["what"].as_str().unwrap_or_default()
}

/// Another clone's tree is not this one's to take, and neither is a work tree git still knows
/// of whose directory is gone.
#[test]
fn a_tree_of_another_clone_or_one_git_knows_is_never_taken() {
    let away = Repo::empty();
    let (_theirs, other) = before_clone(NOPE, &away);
    other.write("web/a.txt", b"good, again\n");
    other.commit("web");
    assert_eq!(json(&other, &["check", "--before"]).0, 0);
    let inside = away
        .path()
        .join("base/web")
        .to_string_lossy()
        .replace('\\', "/");
    other.git(&["config", "jtac.beforetree", &inside]);
    let (code, v) = json(&other, &["check", "--before", "web"]);
    assert_eq!(code, 2, "a directory inside it: {v}");
    assert!(what(&v).contains("is no work tree jtac made for this clone"));
    let (_origin, repo) = before_clone(NOPE, &away);
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("web");
    let mine = away.write("base/mine.txt", b"keep\n");
    let (code, v) = json(&repo, &["check", "--before"]);
    assert_eq!(code, 2, "{v}");
    assert!(what(&v).contains("is no work tree jtac made for this clone"));
    assert!(mine.is_file());
    let gone = away
        .path()
        .join("gone")
        .to_string_lossy()
        .replace('\\', "/");
    repo.git(&["worktree", "add", "-q", "--detach", &gone, "origin/main"]);
    std::fs::rename(away.path().join("gone"), away.path().join("moved")).unwrap();
    repo.git(&["config", "jtac.beforetree", &gone]);
    let (code, v) = json(&repo, &["check", "--before"]);
    assert_eq!(code, 2, "{v}");
    assert!(
        what(&v).contains("could not be made main's work tree"),
        "{v}"
    );
    assert!(!repo.path().join(".git/worktrees/gone/jtac-before").exists());
}

/// A `GIT_DIR` in the environment, as a hook has, aims none of main's work at the clone.
#[test]
fn a_git_dir_in_the_environment_never_aims_before_at_the_clone() {
    let away = Repo::empty();
    let (_origin, repo) = before_clone(NOPE, &away);
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("web");
    repo.write("web/s.txt", b"staged\n");
    repo.git(&["add", "web/s.txt"]);
    let dir = repo.path().join(".git").to_string_lossy().into_owned();
    for _ in 0..2 {
        let args = ["check", "--before", "--json"];
        let out = repo.command_with(env!("CARGO_BIN_EXE_jtac"), &args, &[("GIT_DIR", &dir)]);
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(standing(&v, "web"), "failed_before", "{v}");
    }
    assert_eq!(repo.git(&["symbolic-ref", "--short", "HEAD"]), "feature");
    assert_eq!(repo.git(&["status", "--porcelain", "web"]), "A  web/s.txt");
    assert!(!repo.path().join(".git/jtac-before").exists());
}

/// One `jtac check --before` holds main's tree at a time in a clone.
#[test]
fn only_one_before_runs_in_a_clone_at_a_time() {
    let away = Repo::empty();
    let (_origin, repo) = before_clone(NOPE, &away);
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("web");
    let lock = std::fs::File::create(repo.path().join(".git/jtac/before.lock")).unwrap();
    lock.try_lock().unwrap();
    let (code, v) = json(&repo, &["check", "--before"]);
    assert_eq!(code, 2, "{v}");
    assert!(what(&v).starts_with("another `jtac check --before`"), "{v}");
    assert!(!away.path().join("base").exists());
    drop(lock);
    let (code, v) = json(&repo, &["check", "--before"]);
    assert_eq!((code, standing(&v, "web")), (0, "failed_before"), "{v}");
}

/// A run on main that did not run to its end, here for want of the program the change adds,
/// is no failure of main's, and neither is one on main's files in this clone.
#[cfg(unix)]
#[test]
fn a_run_on_main_cut_short_lets_nothing_through() {
    let away = Repo::empty();
    let (_origin, repo) = before_clone(r#"["web/t.sh"]"#, &away);
    script(&repo, "web/t.sh", "exit 1");
    repo.commit("web");
    let (code, v) = json(&repo, &["check", "--before"]);
    assert_eq!((code, standing(&v, "web")), (1, "failed"), "{v}");
    let said = "`web` shows nothing of main: it did not run to its end";
    assert!(v["notes"].to_string().contains(said), "{v}");
    repo.git(&["switch", "-q", "--detach", "origin/main"]);
    assert_eq!(standing(&json(&repo, &["check", "web"]).1, "web"), "failed");
    repo.git(&["switch", "-q", "feature"]);
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, standing(&v, "web")), (1, "failed"), "{v}");
}

/// A run on the change that did not run to its end is no failure main shares, however main's
/// run of it ends.
#[cfg(unix)]
#[test]
fn a_run_cut_short_on_the_change_is_no_failure_main_shares() {
    let away = Repo::empty();
    let (origin, repo) = before_clone(r#"["web/t.sh"]"#, &away);
    let seed = Repo::clone_of(&origin);
    script(&seed, "web/t.sh", "exit 1");
    seed.commit("t");
    seed.git(&["push", "-q", "origin", "HEAD:refs/heads/main"]);
    repo.git(&["fetch", "-q"]);
    repo.git(&["reset", "-q", "--hard", "origin/main"]);
    repo.remove("web/t.sh");
    repo.commit("no t");
    let (code, v) = json(&repo, &["check", "--before"]);
    assert_eq!((code, standing(&v, "web")), (1, "failed"), "{v}");
    assert!(
        v["notes"].to_string().contains("`web` fails on main at"),
        "{v}"
    );
    let said = stopped(&repo, "feature");
    assert!(
        said.contains("but here it did not run to its end"),
        "{said}"
    );
}

/// What a check writes in main's tree, a tracked file, a new one, an ignored one or another
/// commit, is gone before the next check runs there.
#[cfg(unix)]
#[test]
fn a_check_that_writes_in_mains_tree_leaves_nothing_for_the_next() {
    let rows = [
        "echo bad >> web/a.txt",
        "git checkout -q --detach \"$H\"",
        "echo x > web/new.txt",
        "echo x > web/x.profraw",
        "mkdir -p web/deps && echo x > web/deps/junk",
    ];
    let reads = "! grep -q bad web/a.txt && test ! -e web/new.txt && test ! -e web/x.profraw \
                 && test ! -e web/deps/junk";
    for act in rows {
        let shell = format!("[ -z \"$H\" ] || {{ {act}; }}; exit 1").replace('"', "\\\"");
        let policy = format!(
            "version = 3\n[checks.a]\nrun = [\"sh\", \"-c\", \"{shell}\"]\n\
             before_env = {{ H = \"{{head}}\" }}\nreads = [\"web/**\"]\n\
             [checks.b]\nrun = [\"sh\", \"-c\", \"{reads}\"]\n\
             reads = [\"web/**\"]\n{DEPS}"
        );
        let away = Repo::empty();
        let (_origin, repo) = away_clone(&policy, &away);
        repo.write("web/a.txt", b"good, bad\n");
        repo.commit("web");
        let (code, v) = json(&repo, &["check", "--before", "--keep-going"]);
        assert_eq!((code, standing(&v, "b")), (1, "failed"), "{act}: {v}");
        let said = "`b` passes on main at";
        assert!(v["notes"].to_string().contains(said), "{act}: {v}");
    }
}

/// What a check on main leaves running in its process group is killed when it ends, before
/// it can write in the tree the next check runs in.
#[cfg(unix)]
#[test]
fn a_process_a_check_leaves_on_main_is_gone_before_the_next() {
    let writer = "(sleep 1; echo bad >> web/a.txt) >/dev/null 2>&1 &";
    let policy = format!(
        "version = 3\n[checks.a]\nrun = [\"sh\", \"-c\", \"[ -z \\\"$H\\\" ] || {{ {writer} }}; exit 1\"]\n\
         before_env = {{ H = \"{{head}}\" }}\nreads = [\"web/**\"]\n\
         [checks.b]\nrun = [\"sh\", \"-c\", \"sleep 2; ! grep -q bad web/a.txt\"]\n\
         reads = [\"web/**\"]\n{DEPS}"
    );
    let away = Repo::empty();
    let (_origin, repo) = away_clone(&policy, &away);
    repo.write("web/a.txt", b"good, bad\n");
    repo.commit("web");
    let (code, v) = json(&repo, &["check", "--before", "--keep-going"]);
    assert_eq!((code, standing(&v, "b")), (1, "failed"), "{v}");
    assert!(
        v["notes"].to_string().contains("`b` passes on main at"),
        "{v}"
    );
}

/// What the install on main leaves running is gone before the check it readied runs there.
#[cfg(unix)]
#[test]
fn a_process_the_install_leaves_on_main_is_gone_before_the_check() {
    let leaves = "mkdir -p deps; (sleep 1; echo bad >> web/a.txt) >/dev/null 2>&1 &";
    let policy = format!(
        "version = 3\n[checks.b]\nrun = [\"sh\", \"-c\", \"sleep 2; ! grep -q bad web/a.txt\"]\n\
         reads = [\"web/**\"]\n[install]\nrun = [\"sh\", \"-c\", \"{leaves}\"]\nmakes = [\"deps\"]\n"
    );
    let away = Repo::empty();
    let (_origin, repo) = away_clone(&policy, &away);
    repo.write("web/a.txt", b"good, bad\n");
    repo.commit("web");
    let (code, v) = json(&repo, &["check", "--before"]);
    assert_eq!((code, standing(&v, "b")), (1, "failed"), "{v}");
    assert!(
        v["notes"].to_string().contains("`b` passes on main at"),
        "{v}"
    );
}

/// An install that fails on main after a check ran there keeps what that check came to and
/// names the checks that did not run.
#[cfg(unix)]
#[test]
fn an_install_that_fails_partway_keeps_what_ran_and_names_the_rest() {
    let once =
        "test ! -e deps/once || { echo gone >&2; exit 3; }; mkdir -p deps && touch deps/once";
    let policy = format!(
        "version = 3\n[checks.a]\nrun = {NOPE}\nreads = [\"web/**\"]\n\
         [checks.b]\nrun = [\"git\", \"grep\", \"-q\", \"never\", \"--\", \"web/a.txt\"]\n\
         reads = [\"web/**\"]\n[install]\nrun = [\"sh\", \"-c\", \"{once}\"]\nmakes = [\"deps\"]\n"
    );
    let away = Repo::empty();
    let (_origin, repo) = away_clone(&policy, &away);
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("web");
    let (code, v) = json(&repo, &["check", "--before", "--keep-going"]);
    assert_eq!(
        (code, standing(&v, "a"), standing(&v, "b")),
        (1, "failed_before", "failed"),
        "{v}"
    );
    let notes = v["notes"].to_string();
    assert!(notes.contains("`a` fails on main at"), "{v}");
    assert!(
        notes.contains("`b` shows nothing of main: main's tree is not ready for a check"),
        "{v}"
    );
    assert!(notes.contains("exited 3:\\n  | gone\""), "{v}");
}

/// An install that moves main's tree to another commit leaves no check run there.
#[cfg(unix)]
#[test]
fn an_install_that_moves_mains_tree_shows_nothing_of_main() {
    let away = Repo::empty();
    let moves = "git init -q deps && git commit -q --allow-empty -m moved";
    let install = format!("[install]\nrun = [\"sh\", \"-c\", \"{moves}\"]\nmakes = [\"deps\"]\n");
    let (_origin, repo) = install_clone(NOPE, &install, &away);
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("web");
    let (code, v) = json(&repo, &["check", "--before"]);
    assert_eq!((code, standing(&v, "web")), (1, "failed"), "{v}");
    let said = "`web` shows nothing of main: the tree there is at another commit";
    assert!(v["notes"].to_string().contains(said), "{v}");
}

/// What main's tree does not hold as main has it, here outside its sparse checkout, is read
/// by no check run there.
#[test]
fn a_check_main_is_not_held_whole_for_is_not_run_there() {
    let away = Repo::empty();
    let (_origin, repo) = before_clone(NOPE, &away);
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("web");
    let (_, v) = json(&repo, &["check", "--before"]);
    assert_eq!(standing(&v, "web"), "failed_before", "{v}");
    away.git(&["-C", "base", "sparse-checkout", "set", "api"]);
    repo.write("web/a.txt", b"good, and more\n");
    repo.commit("web, again");
    let (code, v) = json(&repo, &["check", "--before"]);
    assert_eq!((code, standing(&v, "web")), (1, "failed"), "{v}");
    let said = "`web` shows nothing of main: it reads `web/a.txt`, which the tree there";
    assert!(v["notes"].to_string().contains(said), "{v}");
}

/// A submodule main holds is not checked out in its tree, so a check reading it is not run
/// there.
#[test]
fn a_submodule_main_lacks_there_shows_nothing_of_main() {
    let allow = ["-c", "protocol.file.allow=always"];
    let away = Repo::empty();
    let (origin, repo) = before_clone(NOPE, &away);
    let lib = Repo::init(&[]);
    lib.write("a.txt", b"lib\n");
    lib.commit("lib");
    let seed = Repo::clone_of(&origin);
    let at = lib.path().to_string_lossy().into_owned();
    let add = ["submodule", "--quiet", "add", &at, "web/lib"];
    seed.git(&[&allow[..], &add].concat());
    seed.commit("lib");
    seed.git(&["push", "-q", "origin", "HEAD:refs/heads/main"]);
    repo.git(&["fetch", "-q"]);
    repo.git(&["reset", "-q", "--hard", "origin/main"]);
    let update = ["submodule", "--quiet", "update", "--init"];
    repo.git(&[&allow[..], &update].concat());
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("web");
    let (code, v) = json(&repo, &["check", "--before"]);
    assert_eq!((code, standing(&v, "web")), (1, "failed"), "{v}");
    let said = "it reads `web/lib`, which the tree there";
    assert!(v["notes"].to_string().contains(said), "{v}");
}

/// A file main's install edits is not main's, so a check reading it is not run there.
#[cfg(unix)]
#[test]
fn a_file_mains_install_edits_shows_nothing_of_main() {
    let away = Repo::empty();
    let edits = "git init -q deps && echo more >> web/a.txt";
    let install = format!("[install]\nrun = [\"sh\", \"-c\", \"{edits}\"]\nmakes = [\"deps\"]\n");
    let (_origin, repo) = install_clone(NOPE, &install, &away);
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("web");
    let (code, v) = json(&repo, &["check", "--before"]);
    assert_eq!((code, standing(&v, "web")), (1, "failed"), "{v}");
    let said = "it reads `web/a.txt`, which the tree there";
    assert!(v["notes"].to_string().contains(said), "{v}");
}

#[test]
fn an_install_that_fails_or_makes_nothing_on_main_runs_no_check_there() {
    let nope = r#"["git", "grep", "-q", "nope", "--", "web/a.txt"]"#;
    let rows = [
        ("[\"git\", \"nope\"]", "exited 1:\n  | "),
        (
            "[\"git\", \"rev-parse\", \"--verify\", \"-q\", \"nope\"]",
            "exited 1.",
        ),
        (
            "[\"git\", \"--version\"]",
            "ran, and `deps` is not in this work tree",
        ),
    ];
    for (run, said) in rows {
        let away = Repo::empty();
        let install = format!("[install]\nrun = {run}\nmakes = [\"deps\"]\n");
        let (_origin, repo) = install_clone(nope, &install, &away);
        repo.write("web/a.txt", b"good, again\n");
        repo.commit("web");
        let (code, v) = json(&repo, &["check", "--before"]);
        assert_eq!(code, 2, "{v}");
        let what = v["error"]["what"].as_str().unwrap();
        assert!(
            what.starts_with("main's tree is not ready for a check") && what.contains(said),
            "{v}"
        );
    }
}

/// `before_env` fills `{base}` and `{head}`; an uncommitted change gets a commit of its own.
#[cfg(unix)]
#[test]
fn before_env_hands_main_the_base_and_the_change() {
    let away = Repo::empty();
    let both = r#"["sh", "-c", "git merge-base --is-ancestor \"$B\" \"$H\" && ! git diff --quiet \"$B\" \"$H\" -- web"]"#;
    let (_origin, repo) = before_clone(both, &away);
    let policy = std::fs::read_to_string(repo.path().join(".git/jtac/policy.toml")).unwrap();
    let policy = policy.replace(
        "reads =",
        "before_env = { B = \"{base}\", H = \"{head}\" }\nreads =",
    );
    repo.write(".git/jtac/policy.toml", policy.as_bytes());
    repo.write("web/a.txt", b"good, again\n");
    let (code, v) = json(&repo, &["check", "--before", "web"]);
    assert_eq!((code, standing(&v, "web")), (1, "failed"), "{v}");
    let notes = v["notes"].to_string();
    assert!(
        notes.contains("`web` passes on main at") && !notes.contains("before_env"),
        "{v}"
    );
}

#[test]
fn the_first_failure_ends_the_run_and_runs_first_the_next_time() {
    let run = |file: &str| format!("[\"git\", \"grep\", \"-q\", \"good\", \"--\", \"{file}\"]");
    let policy = format!(
        "version = 3\n[checks.a]\nrun = {}\nreads = [\"web/**\"]\n\
         [checks.z]\nrun = {}\nreads = [\"web/**\"]\n",
        run("web/a.txt"),
        run("web/z.txt")
    );
    let (_origin, repo) = clone_with(&policy);
    repo.write("web/z.txt", b"bad\n");
    repo.commit("z");
    let (code, v) = json(&repo, &["check", "--keep-going"]);
    let both = |v: &Value| (standing(v, "a").to_owned(), standing(v, "z").to_owned());
    assert_eq!((code, both(&v)), (1, ("passed".into(), "failed".into())));
    repo.write("web/a.txt", b"bad\n");
    repo.commit("a");
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, both(&v)), (1, ("unproved".into(), "failed".into())));
    let notes = v["notes"].to_string();
    assert!(notes.contains("`z` failed, so `a` did not run"), "{notes}");
    let stops = v["stops"].to_string();
    assert!(
        stops.contains("Fix what failed above, then run `jtac check`"),
        "{stops}"
    );
    let (_, v) = json(&repo, &["check", "z", "a", "--fresh"]);
    let notes = v["notes"].to_string();
    assert!(
        notes.contains("`jtac check z a --fresh --keep-going`"),
        "{notes}"
    );
    let (_, v) = json(&repo, &["check", "--keep-going"]);
    assert_eq!(both(&v), ("failed".into(), "failed".into()));
}

#[test]
fn a_failure_that_was_there_before_the_change_does_not_end_the_run() {
    let policy = "version = 3\n\
        [checks.web]\nrun = [\"git\", \"grep\", \"-q\", \"good\", \"--\", \"web/a.txt\"]\nreads = [\"web/**\"]\n\
        [checks.zweb]\nrun = [\"git\", \"grep\", \"-q\", \"mine\", \"--\", \"web/b.txt\"]\nreads = [\"web/**\"]\n";
    let (_origin, repo) = clone_with(policy);
    repo.write("web/a.txt", b"bad\n");
    repo.commit("bad on main");
    repo.git(&[
        "push",
        "-q",
        "--no-verify",
        "origin",
        "HEAD:refs/heads/main",
    ]);
    repo.git(&["switch", "-q", "--detach", "origin/main"]);
    assert_eq!(jtac(&repo, &["check", "web"]).code, 1);
    repo.git(&["switch", "-q", "feature"]);
    repo.write("web/b.txt", b"mine\n");
    repo.commit("web");
    let (code, v) = json(&repo, &["check"]);
    let got = (code, standing(&v, "web"), standing(&v, "zweb"));
    assert_eq!(got, (0, "failed_before", "passed"));
}

#[test]
fn a_failure_that_stops_no_push_does_not_end_the_run() {
    let grep = |word: &str, file: &str| {
        format!("run = [\"git\", \"grep\", \"-q\", \"{word}\", \"--\", \"{file}\"]")
    };
    let req = format!(
        "[checks.req]\n{}\nreads = [\"web/**\"]\n",
        grep("bad", "web/a.txt")
    );
    let not_required = format!(
        "[checks.adv]\n{}\nreads = [\"web/**\"]\nrequired = false\n",
        grep("good", "web/a.txt")
    );
    let untouched = format!(
        "[checks.adv]\n{}\nreads = [\"api/**\"]\n",
        grep("nope", "api/a.txt")
    );
    for (adv, args) in [
        (not_required, &["check"][..]),
        (untouched, &["check", "adv", "req"][..]),
    ] {
        let (_origin, repo) = clone_with(&format!("version = 3\n{adv}{req}"));
        repo.write("web/a.txt", b"bad\n");
        repo.commit("web");
        for _ in 0..2 {
            let (_, v) = json(&repo, args);
            let got = (standing(&v, "adv"), standing(&v, "req"));
            assert_eq!(got, ("failed", "passed"), "{args:?}: {v}");
        }
    }
}

/// A check may rewrite what a later one reads: the later failure is judged on the files as
/// they are then, as the verdict judges them.
/// The rewrite pins `core.autocrlf`: a check's git reads the machine's system config, which
/// this harness hides from jtac's.
#[test]
fn a_failure_on_files_an_earlier_check_put_back_ends_nothing() {
    let policy = "version = 3\n\
        [checks.a]\nrun = [\"git\", \"-c\", \"core.autocrlf=false\", \"restore\", \"--source=origin/main\", \"--worktree\", \"--\", \"web/a.txt\"]\nreads = [\"api/**\"]\n\
        [checks.b]\nrun = [\"git\", \"grep\", \"-q\", \"mine\", \"--\", \"web/a.txt\"]\nreads = [\"web/**\"]\n\
        [checks.c]\nrun = [\"git\", \"grep\", \"-q\", \"good\", \"--\", \"web/a.txt\"]\nreads = [\"web/**\"]\n";
    let (_origin, repo) = clone_with(policy);
    repo.write("api/a.txt", b"good, again\n");
    repo.write("web/a.txt", b"mine\n");
    repo.commit("api and web");
    let (_, v) = json(&repo, &["check"]);
    let notes = v["notes"].to_string();
    assert!(!notes.contains("did not run"), "{notes}");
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
    let r = jtac(&repo, &["check", "--before"]);
    let refused = "`jtac check --before` is for a clone with a gate of its own";
    assert!(r.code == 2 && r.stderr.contains(refused), "{}", r.stderr);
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

#[test]
fn a_check_named_passes_only_when_it_ran_and_passed() {
    let policy = "version = 3\n\
        [checks.e2e]\nci = { workflow = \".github/workflows/ci.yml\" }\n\
        [checks.gone]\nrun = [\"no-such-program-here\"]\n\
        [checks.ok]\nrun = [\"git\", \"--version\"]\n\
        [checks.loose]\nrun = [\"git\", \"cat-file\", \"-t\", \"nope\"]\nrequired = false\n";
    let (_origin, repo) = clone_with(policy);
    for (id, code) in [("e2e", 1), ("gone", 1), ("loose", 1), ("ok", 0)] {
        let (got, v) = json(&repo, &["check", id]);
        let banner = if code == 0 { "PASS" } else { "ABORT" };
        assert_eq!((got, &v["banner"]), (code, &banner.into()), "{id}: {v}");
    }
}

#[test]
fn a_break_undone_on_disk_alone_is_not_cleared() {
    let (_origin, repo) = cloned();
    repo.write("web/a.txt", b"bad\n");
    repo.commit("break it");
    repo.write("web/a.txt", b"good\n");
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, &v["banner"]), (0, &"PASS".into()), "{v}");
    let note = v["notes"][0].as_str().unwrap();
    assert!(note.contains("Not committed: `web/a.txt`."), "{note}");
    stopped(&repo, "feature");
    repo.commit("mend it");
    gone(&repo, "feature");
}

#[test]
fn another_repository_inside_this_one_is_no_file_of_it() {
    let (_origin, repo) = cloned();
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("web");
    repo.git(&["worktree", "add", "-q", "-b", "other", "nested/linked"]);
    repo.git(&["init", "-q", "nested/empty"]);
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, &v["banner"]), (0, &"CLEARED HOT".into()), "{v}");
    gone(&repo, "feature");
}

/// A check reads the disk, so a pass is never kept for what only the index or HEAD holds.
#[test]
fn a_file_git_was_told_to_hide_is_read_as_it_is_on_disk() {
    let policy =
        "version = 3\n[checks.web]\nrun = [\"git\", \"--version\"]\nreads = [\"web/**\"]\n";
    for mark in ["--skip-worktree", "--assume-unchanged"] {
        let (_origin, repo) = clone_with(policy);
        repo.write("web/a.txt", b"never checked\n");
        repo.commit("web");
        repo.git(&["update-index", mark, "web/a.txt"]);
        let listed = repo.git(&["ls-files", "-v", "web/a.txt"]);
        repo.write("web/a.txt", b"only here\n");
        let (_, v) = json(&repo, &["check"]);
        assert_eq!(v["banner"], "PASS", "{mark}: {v}");
        stopped(&repo, "feature");
        assert_eq!(repo.git(&["ls-files", "-v", "web/a.txt"]), listed, "{mark}");
    }
    let (_origin, repo) = clone_with(policy);
    repo.write("web/a.txt", b"never checked\n");
    repo.commit("web");
    repo.git(&["sparse-checkout", "set", "api"]);
    assert!(!repo.path().join("web/a.txt").exists());
    let (_, v) = json(&repo, &["check"]);
    assert_eq!(kinds(&v), ["unproved"], "{v}");
    stopped(&repo, "feature");
    assert!(!repo.path().join("web/a.txt").exists());
}

/// Fresh worktrees hold no submodule, and a sparse one not every file.
#[cfg(unix)]
#[test]
fn a_check_that_reads_what_is_not_checked_out_is_not_run() {
    let policy =
        "version = 3\n[checks.all]\nrun = [\"sh\", \"-c\", \"! grep -q bad sub/deep/a.txt\"]\n";
    let (_origin, repo) = clone_with(policy);
    let allow = ["-c", "protocol.file.allow=always"];
    let at = |r: &Repo| r.path().to_string_lossy().into_owned();
    let deep = Repo::init(&[]);
    deep.write("a.txt", b"bad\n");
    deep.commit("deep");
    let sub = Repo::init(&[]);
    sub.git(
        &[
            &allow[..],
            &["submodule", "--quiet", "add", &at(&deep), "deep"],
        ]
        .concat(),
    );
    sub.commit("sub");
    repo.git(
        &[
            &allow[..],
            &["submodule", "--quiet", "add", &at(&sub), "sub"],
        ]
        .concat(),
    );
    repo.commit("sub");
    let (code, v) = json(&repo, &["check"]);
    assert_eq!(
        (code, kinds(&v)),
        (1, vec!["unproved"]),
        "one inside it: {v}"
    );
    let how = v["stops"][0]["how"].as_str().unwrap();
    assert!(how.contains("--init --recursive"), "{how}");
    let update = ["submodule", "--quiet", "update", "--init", "--recursive"];
    repo.git(&[&allow[..], &update].concat());
    let linked = Repo::empty();
    let at = linked.path().to_string_lossy().into_owned();
    repo.git(&["worktree", "add", "-q", "--detach", &at]);
    let (code, v) = json(&linked, &["check"]);
    assert_eq!((code, kinds(&v)), (1, vec!["unproved"]), "{v}");
    let how = v["stops"][0]["how"].as_str().unwrap();
    assert!(
        how.contains("Check `all` reads `sub`, which this work tree"),
        "{how}"
    );
    assert_eq!(standing(&json(&repo, &["check"]).1, "all"), "failed");
    let (code, v) = json(&linked, &["check"]);
    assert_eq!(
        (code, kinds(&v)),
        (1, vec!["failed"]),
        "known, so it stands: {v}"
    );
    stopped(&repo, "feature");

    let (_origin, repo) = cloned();
    repo.write("web/a.txt", b"good, again\n");
    repo.write("src/tests/test_a.py", b"def test_a():\n    assert 1\n");
    repo.commit("web");
    repo.git(&["sparse-checkout", "set", "api"]);
    assert!(!repo.path().join("web/a.txt").exists());
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, kinds(&v)), (1, vec!["unproved"]), "{v}");
    assert_eq!(
        v["notes"],
        Value::Array(vec![]),
        "nothing is gone from the tree: {v}"
    );
    let how = v["stops"][0]["how"].as_str().unwrap();
    assert!(how.contains("`web/a.txt`"), "{how}");
    repo.git(&["sparse-checkout", "add", "web", "src"]);
    assert_eq!(json(&repo, &["check"]).1["banner"], "CLEARED HOT");
    gone(&repo, "feature");
}

/// A file no list names is every check's, so naming it is the way out of a sparse checkout
/// that lacks it.
#[test]
fn a_file_no_check_reads_outside_a_sparse_checkout_is_named_unchecked() {
    let policy =
        "version = 3\n[checks.web]\nrun = [\"git\", \"--version\"]\nreads = [\"web/**\"]\n";
    let (_origin, repo) = clone_with(policy);
    repo.write("web/a.txt", b"changed\n");
    repo.commit("web");
    repo.git(&["sparse-checkout", "set", "web"]);
    assert!(!repo.path().join("api/a.txt").exists());
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, kinds(&v)), (1, vec!["unproved"]), "{v}");
    let how = v["stops"][0]["how"].as_str().unwrap();
    assert!(how.contains("`[files] unchecked`"), "{how}");
    let named = format!("{policy}[files]\nunchecked = [\"api/**\"]\n");
    repo.write(".git/jtac/policy.toml", named.as_bytes());
    assert_eq!(json(&repo, &["check"]).1["banner"], "CLEARED HOT");
    gone(&repo, "feature");
}

#[test]
fn a_submodule_edited_in_place_is_proved_for_no_commit() {
    let policy = "version = 3\n[checks.all]\nrun = [\"git\", \"--version\"]\n";
    let (_origin, repo) = clone_with(policy);
    let sub = Repo::init(&[]);
    sub.write("a.txt", b"one\n");
    sub.commit("sub");
    let from = sub.path().to_string_lossy().into_owned();
    let allow = ["-c", "protocol.file.allow=always"];
    repo.git(&[&allow[..], &["submodule", "--quiet", "add", &from, "sub"]].concat());
    repo.commit("sub");
    repo.write("sub/a.txt", b"edited\n");
    let (_, v) = json(&repo, &["check"]);
    assert_eq!(v["banner"], "PASS", "{v}");
    stopped(&repo, "feature");
    repo.write("sub/a.txt", b"one\n");
    let (_, v) = json(&repo, &["check"]);
    assert_eq!(v["banner"], "CLEARED HOT", "{v}");
}

#[test]
fn a_branch_that_holds_the_teams_policy_keeps_its_fence() {
    let (origin, repo) = cloned();
    let other = Repo::clone_of(&origin);
    other.git(&["switch", "-qc", "release"]);
    let policy = "version = 1\n[fences]\nprotected_branches = [\"release\"]\n";
    other.write(".jtac/policy.toml", policy.as_bytes());
    let held = other.commit("the team's");
    other.git(&["push", "-q", "origin", "release"]);
    repo.git(&["fetch", "-q", "origin"]);
    let said = stopped(&repo, ":release");
    assert!(said.contains("deletes a protected branch"), "{said}");
    stopped(&repo, "+origin/main:release");
    assert_eq!(origin.git(&["rev-parse", "release"]), held);
}

#[cfg(unix)]
fn script(repo: &Repo, path: &str, text: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let tool = repo.write(path, format!("#!/bin/sh\n{text}\n").as_bytes());
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    tool.to_string_lossy().into_owned()
}

/// What a run knows less of changes nothing: one that wrote where it reads, one whose program
/// was not there.
#[cfg(unix)]
#[test]
fn a_failure_stands_until_the_check_passes() {
    let repo_of = |run: &str, reads: &str| {
        clone_with(&format!(
            "version = 3\n[checks.web]\nrun = [\"{run}\"]\n{reads}"
        ))
    };
    let (_origin, repo) = repo_of("./.git/tool", "reads = [\"web/**\"]\n");
    let text = "[ -f .git/broken ] && { echo x >> web/log; exit 1; }\nexit 0";
    script(&repo, ".git/tool", text);
    repo.write("web/a.txt", b"edited\n");
    repo.commit("web");
    assert_eq!(json(&repo, &["check"]).0, 0);
    repo.write(".git/broken", b"");
    assert_eq!(json(&repo, &["check", "--fresh"]).0, 1);
    repo.remove("web/log");
    let said = stopped(&repo, "feature");
    assert!(said.contains("check `web` failed"), "{said}");

    let (_origin, repo) = repo_of("sometool", "");
    script(&repo, ".git/bin/sometool", "exit 1");
    let path = std::env::var("PATH").unwrap();
    let with = format!("{}:{path}", repo.path().join(".git/bin").display());
    repo.write("web/a.txt", b"edited\n");
    repo.commit("web");
    let exe = env!("CARGO_BIN_EXE_jtac");
    let out = repo.command_with(exe, &["check"], &[("PATH", &with)]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(json(&repo, &["check"]).0, 1, "not here is not a pass");
    let said = stopped(&repo, "feature");
    assert!(said.contains("check `web` failed"), "{said}");
}

/// The run's own `PATH` is the one that finds the program.
#[cfg(unix)]
#[test]
fn a_check_whose_own_path_holds_its_program_is_run() {
    let (_origin, repo) = clone_with("version = 3\n");
    let tool = script(&repo, ".git/bin/sometool", "exit 0");
    let bin = tool.strip_suffix("/sometool").unwrap();
    let policy = format!(
        "version = 3\n[checks.web]\nrun = [\"sometool\"]\nenv = {{ PATH = \"{bin}:/usr/bin:/bin\" }}\n"
    );
    own_gate(&repo, &policy);
    repo.write("web/a.txt", b"edited\n");
    repo.commit("web");
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, standing(&v, "web")), (0, "passed"), "{v}");
}

/// Nobody rewrites the default branch to push a branch off it.
#[test]
fn a_secret_on_origins_default_branch_is_no_push_to_a_forks() {
    let (origin, repo) = cloned();
    let other = Repo::clone_of(&origin);
    let key = format!("{}{}", "AKIA", "ABCDEFGHIJKLMNOP");
    other.write("theirs.md", format!("{key}\n").as_bytes());
    other.commit("theirs");
    other.git(&["push", "-q", "origin", "main"]);
    repo.git(&["pull", "-q", "--ff-only", "origin", "main"]);
    repo.write("README.md", b"two\n");
    repo.commit("docs");
    let fork = Repo::bare(&[]);
    let at = fork.path().to_string_lossy().into_owned();
    repo.git(&["remote", "add", "fork", &at]);
    let r = ran(&repo, "git", &["push", "fork", "feature"]);
    assert_eq!(r.code, 0, "{}", r.stderr);
    let r = ran(&repo, "git", &["push", &at, "feature:again"]);
    assert_eq!(r.code, 0, "by its URL: {}", r.stderr);
}

#[test]
fn a_secret_only_another_remote_holds_stops_a_push_elsewhere() {
    let (origin, repo) = cloned();
    let private = Repo::bare(&[]);
    let at = private.path().to_string_lossy().into_owned();
    repo.git(&["remote", "add", "private", &at]);
    let key = format!("{}{}", "AKIA", "ABCDEFGHIJKLMNOP");
    repo.write("notes.md", format!("{key}\n").as_bytes());
    repo.commit("notes");
    repo.git(&["push", "-q", "--no-verify", "private", "feature"]);
    assert!(stopped(&repo, "feature").contains("JT-SEC-001"));
    let url = origin.path().to_string_lossy().into_owned();
    let r = ran(&repo, "git", &["push", &url, "feature"]);
    assert_ne!(r.code, 0);
    assert!(r.stderr.contains("JT-SEC-001"), "{}", r.stderr);
}

#[test]
fn a_secret_only_a_merge_holds_stops_the_push() {
    let (origin, repo) = cloned();
    let other = Repo::clone_of(&origin);
    other.write("README.md", b"theirs\n");
    other.commit("theirs");
    other.git(&["push", "-q", "origin", "main"]);
    repo.write("README.md", b"mine\n");
    repo.commit("mine");
    repo.git(&["fetch", "-q", "origin"]);
    repo.command("git", &["merge", "-q", "origin/main"]);
    let key = format!("{}{}", "AKIA", "ABCDEFGHIJKLMNOP");
    repo.write("README.md", format!("both\n{key}\n").as_bytes());
    repo.commit("merge");
    let said = stopped(&repo, "feature");
    assert!(said.contains("JT-SEC-001 blocker README.md:2"), "{said}");
}

/// A pattern that matches nothing makes its check read every file, what another's list names
/// among them.
#[test]
fn a_check_that_reads_every_file_is_not_kept_when_any_of_them_changed() {
    let policy = "version = 3\n\
        [checks.web]\nrun = [\"git\", \"config\", \"-f\", \"api/out\", \"a.b\", \"c\"]\nreads = [\"web/**\", \"wbe/**\"]\n\
        [checks.api]\nrun = [\"git\", \"--version\"]\nreads = [\"api/**\"]\n";
    let (_origin, repo) = clone_with(policy);
    repo.write("web/a.txt", b"edited\n");
    repo.commit("web");
    let (code, v) = json(&repo, &["check", "web"]);
    assert_eq!((code, standing(&v, "web")), (1, "unproved"), "{v}");
    let notes = v["notes"].to_string();
    assert!(
        notes.contains("`api/out` changed while check `web` ran"),
        "{notes}"
    );
}

#[test]
fn a_branch_that_is_not_checked_out_is_told_to_be() {
    let (_origin, repo) = cloned();
    repo.write("web/a.txt", b"good, again\n");
    let tip = repo.commit("web");
    repo.git(&["switch", "-q", "main"]);
    let said = stopped(&repo, "feature");
    assert!(
        said.contains(&format!("First check out the branch at {}", &tip[..12])),
        "{said}"
    );
}

#[cfg(unix)]
#[test]
fn a_file_git_cannot_read_is_named() {
    use std::os::unix::fs::PermissionsExt;
    let (_origin, repo) = cloned();
    let shut = repo.write("shut.txt", b"x\n");
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&shut).is_ok() {
        return;
    }
    let r = jtac(&repo, &["check"]);
    assert_eq!(r.code, 2);
    assert!(r.stderr.contains("shut.txt"), "{}", r.stderr);
    assert!(r.stderr.contains(".git/info/exclude"), "{}", r.stderr);
    repo.write(".git/info/exclude", b"shut.txt\n");
    assert_eq!(jtac(&repo, &["check"]).code, 0);
}

const SILENCED: &[u8] = b"#[allow(dead_code)]\nfn a() {}\n";

#[test]
fn a_judgement_call_stops_the_push_until_someone_says_why_and_is_asked_about_once() {
    let (_origin, repo) = cloned();
    repo.write("src/a.rs", SILENCED);
    repo.commit("silence it");
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, kinds(&v)), (1, vec!["unsaid"]), "{v}");
    assert_eq!(v["noted"][0]["reason"], Value::Null, "{v}");
    let said = stopped(&repo, "feature");
    assert!(
        said.contains("one thing here needs a reason:\n  | JT-SUP-001"),
        "{said}"
    );
    assert!(said.contains("jtac because \"<reason>\""), "{said}");

    let r = jtac(&repo, &["because", "  "]);
    assert_eq!(r.code, 2);
    assert!(r.stderr.contains("the reason is blank"), "{}", r.stderr);
    let r = jtac(&repo, &["because", "the caller is in the next change"]);
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert!(
        r.stdout.contains("kept on feature: the caller"),
        "{}",
        r.stdout
    );
    assert_eq!(json(&repo, &["check"]).1["banner"], "CLEARED HOT");
    let said = gone(&repo, "feature");
    let noted = "src/a.rs:1: ";
    assert!(said.contains("jtac: noted: JT-SUP-001"), "{said}");
    assert!(
        said.contains(noted) && said.contains("; because: the caller is"),
        "{said}"
    );
    let r = jtac(&repo, &["because", "again"]);
    assert!(
        r.stdout.contains("nothing on feature needs a reason"),
        "{}",
        r.stdout
    );

    repo.write("src/a.rs", &[b"\n\n", SILENCED].concat());
    repo.commit("the same one, further down");
    gone(&repo, "feature");
    repo.write("src/b.rs", SILENCED);
    repo.commit("another file");
    let said = stopped(&repo, "feature");
    assert!(said.contains("one thing here needs a reason"), "{said}");
    assert!(
        said.contains("| JT-SUP-001 ") && said.contains("src/b.rs"),
        "{said}"
    );
}

#[test]
fn a_reason_holds_under_the_branchs_name_and_no_other() {
    let (_origin, repo) = cloned();
    repo.write("src/a.rs", SILENCED);
    let tip = repo.commit("silence it");
    jtac(&repo, &["because", "said on feature"]);
    repo.git(&["switch", "-qc", "other"]);
    let said = stopped(&repo, "other");
    assert!(said.contains("needs a reason"), "{said}");
    gone(&repo, "other:feature");
    gone(&repo, "feature:third");
    repo.git(&["switch", "-q", "main"]);
    let said = stopped(&repo, "other");
    let want = format!("First check out the branch at {}", &tip[..12]);
    assert!(said.contains(&want), "{said}");
    repo.git(&["switch", "-q", "--detach", "other"]);
    let r = jtac(&repo, &["because", "said on the commit"]);
    assert!(r.stdout.contains(&format!("kept on {tip}")), "{}", r.stdout);
    gone(&repo, "HEAD:refs/heads/fourth");
    gone(&repo, "other");
}

#[test]
fn a_reason_clears_no_secret_and_no_failed_check() {
    let (_origin, repo) = cloned();
    let key = format!("{}{}", "AKIA", "ABCDEFGHIJKLMNOP");
    repo.write("notes.md", format!("{key}\n").as_bytes());
    repo.write("web/a.txt", b"bad\n");
    repo.commit("both");
    let (_, v) = json(&repo, &["check"]);
    assert_eq!(kinds(&v), ["secret", "failed"], "{v}");
    let r = jtac(&repo, &["because", "both are fine"]);
    assert!(r.stdout.contains("none kept"), "{}", r.stdout);
    assert_eq!(kinds(&json(&repo, &["status"]).1), ["secret", "failed"]);
    let kept = std::fs::read_to_string(repo.path().join(".git/jtac/ledger.jsonl")).unwrap();
    assert!(!kept.contains(&key), "{kept}");
}

#[test]
fn the_ledger_counts_what_happened_and_stops_no_push() {
    let (_origin, repo) = cloned();
    repo.write("web/a.txt", b"bad\n");
    repo.commit("break it");
    assert_eq!(json(&repo, &["check"]).0, 1);
    stopped(&repo, "feature");
    stopped(&repo, ":main");
    repo.write("web/a.txt", b"good, again\n");
    repo.write("src/a.rs", SILENCED);
    repo.commit("mend it");
    jtac(&repo, &["because", "a reason"]);
    assert_eq!(json(&repo, &["check"]).0, 0);
    gone(&repo, "feature");
    let file = repo.path().join(".git/jtac/ledger.jsonl");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str("\n{\"v\":2,\"kind\":\"later\"}");
    std::fs::write(&file, &text).unwrap();

    let (code, v) = json(&repo, &["ledger"]);
    let counts = ["cleared", "stopped", "runs", "failed", "unread"];
    let got = counts.map(|key| v[key].as_u64().unwrap());
    assert_eq!((code, got), (0, [1, 2, 2, 1, 1]), "{v}");
    assert_eq!(v["stops"], serde_json::json!({"failed": 1, "fence": 1}));
    assert_eq!(v["entries"].as_array().unwrap().len(), 6, "{v}");
    let r = jtac(&repo, &["ledger"]);
    assert!(
        r.stdout.contains("pushes  1 cleared, 2 stopped"),
        "{}",
        r.stdout
    );
    assert!(r.stdout.contains("on feature: a reason"), "{}", r.stdout);

    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    repo.git(&["push", "-q", "--no-verify", "origin", "HEAD:main"]);
    repo.write("README.md", b"two\n");
    repo.commit("docs");
    let said = gone(&repo, "feature");
    assert!(said.contains("jtac: note: "), "{said}");
    assert!(said.contains("ledger.jsonl"), "{said}");
    assert_eq!(jtac(&repo, &["ledger"]).code, 2);
}

#[test]
fn a_reason_and_the_ledger_are_refused_where_the_clone_has_no_gate_of_its_own() {
    let repo = Repo::init(&[]);
    repo.write("README.md", b"one\n");
    repo.commit("base");
    for args in [&["because", "x"][..], &["ledger"]] {
        let r = jtac(&repo, args);
        assert_eq!((r.code, r.stdout.as_str()), (2, ""), "{args:?}");
        let want = format!("`jtac {}` is for a clone with a gate of its own", args[0]);
        assert!(r.stderr.contains(&want), "{}", r.stderr);
    }
}

/// What `check` clears is what the hook lets go, whatever else is on disk.
#[test]
fn a_judgement_call_undone_on_disk_alone_is_not_cleared() {
    let (_origin, repo) = cloned();
    repo.write("src/a.rs", SILENCED);
    repo.commit("silence it");
    repo.write("src/a.rs", b"fn a() {}\n");
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, &v["banner"]), (0, &"PASS".into()), "{v}");
    let note = v["notes"][0].as_str().unwrap();
    assert!(
        note.contains("stops on: one thing here needs a reason."),
        "{note}"
    );
    let r = jtac(&repo, &["because", "for now"]);
    assert!(r.stdout.contains("kept on feature"), "{}", r.stdout);
    assert_eq!(json(&repo, &["check"]).1["banner"], "CLEARED HOT");
    gone(&repo, "feature");
}

fn aws() -> String {
    format!("{}{}", "AKIA", "ABCDEFGHIJKLMNOP")
}

/// A message quotes the line it is of.
#[test]
fn the_ledger_never_holds_the_text_of_what_was_found() {
    let (_origin, repo) = cloned();
    let word = format!("hunter{}", "2x9q");
    let line = format!(
        "k = \"{}\"  # noqa: S105\npassword = \"{word}\"  # nosec\n",
        aws()
    );
    repo.write("src/tests/a.py", line.as_bytes());
    repo.commit("both");
    stopped(&repo, "feature");
    assert_eq!(jtac(&repo, &["because", "a fixture"]).code, 0);
    stopped(&repo, "feature");
    let kept = std::fs::read_to_string(repo.path().join(".git/jtac/ledger.jsonl")).unwrap();
    assert!(
        kept.contains("JT-SUP-001") && kept.contains("JT-SEC-001"),
        "{kept}"
    );
    for text in [&aws()[..], &word, "noqa"] {
        assert!(!kept.contains(text), "{text}: {kept}");
    }
}

#[test]
fn a_line_of_the_ledger_cut_short_costs_no_other() {
    let (_origin, repo) = cloned();
    repo.write("src/a.rs", SILENCED);
    repo.commit("silence it");
    stopped(&repo, "feature");
    let file = repo.path().join(".git/jtac/ledger.jsonl");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, &text[..text.len() - 9]).unwrap();
    jtac(&repo, &["because", "a reason"]);
    gone(&repo, "feature");
    assert_eq!(json(&repo, &["ledger"]).1["unread"], 1);
}

/// What the remote already holds is not this push's leak, however the line is moved about.
#[test]
fn a_secret_line_the_remote_holds_is_said_and_stops_nothing() {
    let (origin, repo) = cloned();
    let other = Repo::clone_of(&origin);
    other.write(
        "src/a.py",
        format!("a = 1\nkey = \"{}\"\n", aws()).as_bytes(),
    );
    other.commit("theirs");
    other.git(&["push", "-q", "origin", "main"]);
    other.git(&["switch", "-qc", "theirs"]);
    let more = format!("more = \"{}{}\"\n", "AKIA", "ZZZZZZZZZZZZZZZZ");
    other.write("src/b.py", more.as_bytes());
    other.commit("more of theirs");
    other.git(&["push", "-q", "origin", "theirs"]);
    other.git(&["switch", "-q", "main"]);
    other.write("README.md", b"two\n");
    other.commit("docs");
    other.git(&["push", "-q", "origin", "main"]);
    repo.git(&["fetch", "-q", "origin"]);

    repo.git(&["reset", "-q", "--hard", "origin/main"]);
    let moved = format!("if a:\n    key = \"{}\"\n", aws());
    repo.write("src/a.py", moved.as_bytes());
    repo.write("src/copy.py", moved.as_bytes());
    repo.commit("indent it and copy it");
    let said = gone(&repo, "feature");
    assert!(
        said.contains("src/copy.py:2: credential-shaped string"),
        "{said}"
    );
    assert!(
        said.contains("because: the remote holds this line already"),
        "{said}"
    );

    repo.git(&["switch", "-qc", "rebased", "origin/theirs"]);
    repo.git(&["rebase", "-q", "origin/main"]);
    gone(&repo, "rebased");
    repo.write(
        "src/c.py",
        format!("new = \"{}{}\"\n", "AKIA", "YYYYYYYYYYYYYYYY").as_bytes(),
    );
    repo.commit("one of our own");
    assert!(stopped(&repo, "rebased").contains("src/c.py:1"));
}

#[test]
fn a_line_the_remote_holds_part_of_is_new() {
    let (origin, repo) = cloned();
    let other = Repo::clone_of(&origin);
    other.write(
        "src/a.py",
        format!("OLD_PASSWORD=abcd{}efgh\n", "1234").as_bytes(),
    );
    other.commit("theirs");
    other.git(&["push", "-q", "origin", "main"]);
    repo.git(&["pull", "-q", "--ff-only", "origin", "main"]);
    let both = format!("OLD_PASSWORD=abcd{}efgh\nPASSWORD=abcd{}\n", "1234", "1234");
    repo.write("src/a.py", both.as_bytes());
    repo.commit("a new one");
    assert!(stopped(&repo, "feature").contains("src/a.py:2"));
}

#[test]
fn a_private_key_is_known_by_the_whole_of_it() {
    let pem = |body: &str| {
        let (a, b) = ("-----BEGIN ", "PRIVATE KEY-----");
        format!("{a}{b}\n{body}\n-----END {b}\n")
    };
    let (origin, repo) = cloned();
    let other = Repo::clone_of(&origin);
    other.write("src/tests/a.pem", pem("AAAA").as_bytes());
    other.commit("theirs");
    other.git(&["push", "-q", "origin", "main"]);
    repo.git(&["pull", "-q", "--ff-only", "origin", "main"]);
    repo.write("src/tests/b.pem", pem("BBBB").as_bytes());
    repo.commit("another");
    assert!(stopped(&repo, "feature").contains("private key block"));
}

/// Tests are full of made-up passwords; a key someone issued is one wherever it is.
#[test]
fn a_password_in_a_test_is_asked_about_and_an_issued_key_there_is_stopped() {
    let (_origin, repo) = cloned();
    let word = format!("password = \"hunter{}\"\n", "2x9q");
    repo.write("src/tests/login.py", word.as_bytes());
    repo.commit("a test");
    let (_, v) = json(&repo, &["status"]);
    assert_eq!(kinds(&v), ["unsaid"], "{v}");
    assert_eq!(jtac(&repo, &["because", "a made-up login"]).code, 0);
    let said = gone(&repo, "feature");
    assert!(said.contains("because: a made-up login"), "{said}");
    let other = format!("password = \"hunter{}\"\n", "7k4w");
    repo.write("src/login.py", other.as_bytes());
    repo.commit("one that is no test's");
    assert!(stopped(&repo, "feature").contains("src/login.py:1"));
    repo.git(&["reset", "-q", "--hard", "HEAD^"]);
    let both = format!("{word}key = \"{}\"\n", aws());
    repo.write("src/tests/login.py", both.as_bytes());
    repo.commit("an issued one");
    jtac(&repo, &["because", "made up too"]);
    assert!(stopped(&repo, "feature").contains("src/tests/login.py:2"));
}

#[test]
fn a_person_can_say_a_string_is_no_secret_and_an_agent_cannot() {
    let (_origin, repo) = cloned();
    repo.write("src/a.py", format!("key = \"{}\"\n", aws()).as_bytes());
    repo.commit("a sample");
    let at = format!("{}:src/a.py:1", &repo.git(&["rev-parse", "HEAD"])[..12]);
    let said = stopped(&repo, "feature");
    assert!(
        said.contains(&format!("`jtac because --secret {at} \"<reason>\"`")),
        "{said}"
    );
    let args = ["because", "--secret", &at, "a sample from the docs"];
    let exe = env!("CARGO_BIN_EXE_jtac");
    let out = repo.command_with(exe, &args, &[("CLAUDECODE", "1")]);
    let said = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(
        said.contains("is for a person") && said.contains("fence"),
        "{said}"
    );
    let r = jtac(&repo, &["because", "--secret", "src/a.py:1", "x"]);
    assert_eq!(r.code, 2);
    assert!(
        r.stderr
            .contains("Copy the place from what stopped the push"),
        "{}",
        r.stderr
    );
    stopped(&repo, "feature");
    assert_eq!(jtac(&repo, &args).code, 0);
    let said = gone(&repo, "feature");
    assert!(said.contains("because: a sample from the docs"), "{said}");
    gone(&repo, "feature:another-name");
    let two = format!(
        "key = \"{}\"\nnew = \"{}{}\"\n",
        aws(),
        "AKIA",
        "YYYYYYYYYYYYYYYY"
    );
    repo.write("src/a.py", two.as_bytes());
    repo.commit("another");
    assert!(stopped(&repo, "feature").contains("src/a.py:2"));
}

/// One string is excused, not a line: a later commit can put another on it. It is the same
/// string pushed anywhere.
#[test]
fn a_reason_for_a_secret_is_for_its_string_wherever_it_goes() {
    let (_origin, repo) = cloned();
    repo.write("src/a.py", format!("key = \"{}\"\n", aws()).as_bytes());
    repo.commit("one");
    let first = repo.git(&["rev-parse", "HEAD"]);
    let other = format!("key = \"{}{}\"\n", "AKIA", "YYYYYYYYYYYYYYYY");
    repo.write("src/a.py", other.as_bytes());
    repo.commit("another on its line");
    let second = repo.git(&["rev-parse", "HEAD"]);
    let at = |c: &str| format!("{}:src/a.py:1", &c[..12]);
    let said = stopped(&repo, "feature");
    assert!(
        said.contains(&at(&first)) && said.contains(&at(&second)),
        "{said}"
    );
    let second = jtac(&repo, &["because", "--secret", &at(&second), "a sample"]);
    assert_eq!(second.code, 0, "{}", second.stderr);
    assert!(stopped(&repo, "feature").contains(&at(&first)));
    let fork = Repo::bare(&[]);
    let url = fork.path().to_string_lossy().into_owned();
    repo.git(&["remote", "add", "fork", &url]);
    assert_ne!(ran(&repo, "git", &["push", "fork", "feature"]).code, 0);
    assert_eq!(
        jtac(&repo, &["because", "--secret", &at(&first), "too"]).code,
        0
    );
    let r = ran(&repo, "git", &["push", "fork", "feature"]);
    assert_eq!(r.code, 0, "{}", r.stderr);
    gone(&repo, "feature");
}

/// The fix it names works from another branch, with a merge on top, after a push, and where
/// nothing of the history is on origin yet.
#[test]
fn the_secrets_fix_works_where_it_was_said() {
    let (origin, repo) = cloned();
    repo.write("src/a.py", format!("key = \"{}\"\n", aws()).as_bytes());
    repo.commit("leak");
    let other = Repo::clone_of(&origin);
    other.write("README.md", b"two\n");
    other.commit("docs");
    other.git(&["push", "-q", "origin", "main"]);
    repo.git(&["fetch", "-q", "origin"]);
    repo.git(&["merge", "-q", "--no-edit", "origin/main"]);
    let tip = repo.git(&["rev-parse", "HEAD"]);
    let base = repo.git(&["rev-parse", "origin/main"]);
    repo.git(&["switch", "-qc", "elsewhere", "origin/main"]);
    let said = stopped(&repo, "feature");
    let first = format!("First check out the branch at {}", &tip[..12]);
    let reset = format!("`git reset --soft {}`", &base[..12]);
    assert!(said.contains(&first) && said.contains(&reset), "{said}");
    repo.git(&["switch", "-q", "feature"]);
    repo.git(&["reset", "--soft", &base[..12]]);
    repo.write("src/a.py", b"key = load()\n");
    repo.commit("no leak");
    gone(&repo, "feature");

    let origin = Repo::bare(&[]);
    let repo = Repo::clone_of(&origin);
    own_gate(&repo, "version = 3\n");
    repo.write("src/a.py", format!("key = \"{}\"\n", aws()).as_bytes());
    repo.commit("the first");
    let said = stopped(&repo, "HEAD:refs/heads/main");
    assert!(
        said.contains("`git checkout --orphan <new-branch>`"),
        "{said}"
    );
    repo.git(&["checkout", "-q", "--orphan", "clean"]);
    repo.write("src/a.py", b"key = load()\n");
    repo.commit("the first");
    gone(&repo, "clean:main");

    let (origin, repo) = cloned();
    repo.write("NOTES.md", b"mine\n");
    repo.commit("pushed");
    gone(&repo, "feature");
    let pushed = repo.git(&["rev-parse", "HEAD"]);
    repo.write("src/a.py", format!("key = \"{}\"\n", aws()).as_bytes());
    repo.commit("leak");
    let other = Repo::clone_of(&origin);
    other.write("OTHER.md", b"theirs\n");
    other.commit("docs");
    other.git(&["push", "-q", "origin", "main"]);
    repo.git(&["fetch", "-q", "origin"]);
    repo.git(&["merge", "-q", "--no-edit", "origin/main"]);
    let said = stopped(&repo, "feature");
    let reset = format!("`git reset --soft {}`", &pushed[..12]);
    let again = "Then make the merges that came after it again.";
    assert!(said.contains(&reset) && said.contains(again), "{said}");
    repo.git(&["reset", "--soft", &pushed[..12]]);
    repo.write("src/a.py", b"key = load()\n");
    repo.commit("no leak");
    repo.git(&["merge", "-q", "--no-edit", "origin/main"]);
    gone(&repo, "feature");
}

#[cfg(target_os = "linux")]
#[test]
fn a_secret_in_a_merge_is_found_whatever_its_path_and_not_for_a_rename() {
    use std::os::unix::ffi::OsStrExt;
    let (origin, repo) = cloned();
    let other = Repo::clone_of(&origin);
    let long = format!("key = \"{}\"\n{}", aws(), "x = 1\n".repeat(20));
    other.write("src/old.py", long.as_bytes());
    other.commit("theirs");
    other.git(&["push", "-q", "origin", "main"]);
    repo.write("README.md", b"mine\n");
    repo.commit("mine");
    repo.git(&["fetch", "-q", "origin"]);
    repo.git(&["merge", "-q", "--no-commit", "--no-ff", "origin/main"]);
    repo.git(&["mv", "src/old.py", "src/new.py"]);
    repo.write("src/new.py", format!("{long}y = 2\n").as_bytes());
    repo.commit("merge and rename");
    let said = gone(&repo, "feature");
    assert!(!said.contains("JT-SEC-001"), "{said}");

    repo.git(&["reset", "-q", "--hard", "HEAD^"]);
    repo.git(&["merge", "-q", "--no-commit", "--no-ff", "origin/main"]);
    let name = std::ffi::OsStr::from_bytes(b"caf\xe9.py");
    let new = format!("key = \"{}{}\"\n", "AKIA", "YYYYYYYYYYYYYYYY");
    std::fs::write(repo.path().join("src").join(name), new).unwrap();
    repo.commit("merge and leak");
    assert!(stopped(&repo, "+feature").contains("JT-SEC-001"));
}

#[test]
fn a_remote_pushed_to_elsewhere_than_it_is_fetched_from_answers_for_nothing() {
    let (origin, repo) = cloned();
    let other = Repo::clone_of(&origin);
    other.git(&["switch", "-qc", "leaky"]);
    other.write("src/a.py", format!("key = \"{}\"\n", aws()).as_bytes());
    other.commit("theirs");
    other.git(&["push", "-q", "origin", "leaky"]);
    repo.git(&["fetch", "-q", "origin"]);
    repo.git(&["reset", "-q", "--hard", "origin/leaky"]);
    let fork = Repo::bare(&[]);
    let at = fork.path().to_string_lossy().into_owned();
    repo.git(&["config", "remote.origin.pushurl", &at]);
    assert!(stopped(&repo, "feature").contains("JT-SEC-001"));
    repo.git(&["config", "--unset", "remote.origin.pushurl"]);
    gone(&repo, "feature");
    repo.git(&["remote", "set-url", "--add", "origin", &at]);
    assert!(stopped(&repo, "feature").contains("JT-SEC-001"));
}

/// Until the install `[install]` names has run in a work tree, `jtac check` runs nothing there
/// and every stop names the install, since each check would fail for want of it.
#[test]
fn a_work_tree_whose_install_has_not_run_runs_no_check_and_names_the_install() {
    let policy = format!("{POLICY}[install]\nrun = [\"mkdir\", \"deps\"]\nmakes = [\"deps\"]\n");
    let (_origin, repo) = clone_with(&policy);
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("web");
    for args in [&["check"][..], &["check", "web", "--fresh"]] {
        let (code, v) = json(&repo, args);
        assert_eq!(code, 2, "{args:?} {v}");
        let how = v["error"]["how"].as_str().unwrap();
        assert!(
            how.starts_with("Run `mkdir deps` in this work tree, then `jtac check`."),
            "{how}"
        );
    }
    let (_, v) = json(&repo, &["status"]);
    assert_eq!(
        (kinds(&v), standing(&v, "web")),
        (vec!["uninstalled"], "unproved"),
        "{v}"
    );
    let said = stopped(&repo, "feature");
    assert!(
        said.contains("no check can run: `deps` is not in this work tree"),
        "{said}"
    );
    repo.git(&["switch", "-q", "main"]);
    let said = stopped(&repo, "feature");
    assert!(said.contains("First check out the branch"), "{said}");
    assert!(!said.contains("`deps`"), "{said}");
    repo.git(&["switch", "-q", "feature"]);
    std::fs::create_dir(repo.path().join("deps")).unwrap();
    let (code, v) = json(&repo, &["check"]);
    assert_eq!((code, &v["banner"]), (0, &"CLEARED HOT".into()), "{v}");
    gone(&repo, "feature");
}

#[test]
fn a_push_from_a_tree_without_its_install_names_only_it() {
    let policy = format!("{POLICY}[install]\nrun = [\"mkdir\", \"deps\"]\nmakes = [\"deps\"]\n");
    let (_origin, repo) = clone_with(&policy);
    let deps = repo.path().join("deps");
    std::fs::create_dir(&deps).unwrap();
    repo.write("web/a.txt", b"bad\n");
    repo.commit("web");
    assert_eq!(json(&repo, &["check"]).0, 1);
    std::fs::remove_dir(&deps).unwrap();
    let (_, v) = json(&repo, &["status"]);
    assert_eq!(
        (kinds(&v), standing(&v, "web")),
        (vec!["uninstalled"], "failed"),
        "{v}"
    );
    let said = stopped(&repo, "feature");
    assert!(said.contains("no check can run: `deps`"), "{said}");
    assert!(!said.contains("fix what it reports"), "{said}");
    let ledger = jtac(&repo, &["ledger"]).stdout;
    assert!(ledger.contains("an install that had not run"), "{ledger}");
    std::fs::create_dir(&deps).unwrap();
    repo.write("web/a.txt", b"good, again\n");
    repo.commit("web");
    assert_eq!(json(&repo, &["check"]).0, 0);
    std::fs::remove_dir(&deps).unwrap();
    assert_eq!(json(&repo, &["check", "--fresh"]).0, 2);
    gone(&repo, "feature");
}
