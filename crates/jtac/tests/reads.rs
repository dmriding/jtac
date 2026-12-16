//! Policy version 3's `reads` (DESIGN.md section 10.4) against real repositories: the local
//! gate reruns a check only when a file it reads changed, and CI never takes a list's word.

use std::path::PathBuf;
use std::process::Command;

use jtac_testkit::Repo;
use serde_json::Value;

fn json(repo: &Repo, args: &[&str]) -> (i32, Value) {
    let out = repo.command(env!("CARGO_BIN_EXE_jtac"), args);
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.is_empty(), "{stderr}");
    let v = serde_json::from_slice(&out.stdout).unwrap();
    (out.status.code().unwrap_or(-1), v)
}

/// This binary under a name the version probe knows, so its passes may be kept.
fn known_tool(repo: &Repo) -> String {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_jtac"));
    let mut node = repo.path().join(".git").join("node");
    if let Some(ext) = exe.extension() {
        node.set_extension(ext);
    }
    std::fs::copy(exe, &node).unwrap();
    node.to_string_lossy().replace('\\', "/")
}

fn keyed(repo: &Repo) {
    let key = repo.path().join(".git").join("key");
    let out = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "dev@example.com"])
        .arg("-f")
        .arg(&key)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let path = key.to_string_lossy().replace('\\', "/");
    repo.git(&["config", "jtac.signingkey", &path]);
    repo.git(&["config", "user.email", "dev@example.com"]);
}

/// Three checks on `main`: `web` and `api` each with a list, `all` with none.
fn monorepo(web: &str) -> Repo {
    let repo = Repo::init(&[]);
    let tool = known_tool(&repo);
    let policy = format!(
        "version = 3\n\
         [checks.web]\nrun = [\"{tool}\", \"--version\"]\nreads = [{web}]\n\
         [checks.api]\nrun = [\"{tool}\", \"--version\"]\nreads = [\"api/**\"]\n\
         [checks.all]\nrun = [\"{tool}\", \"--version\"]\n\
         [files]\nunchecked = [\"**/*.md\"]\n"
    );
    repo.write(".jtac/policy.toml", policy.as_bytes());
    repo.write(".gitignore", b"*.profraw\n");
    repo.write("web/a.txt", b"one\n");
    repo.write("api/a.txt", b"one\n");
    repo.write("README.md", b"one\n");
    repo.commit("base");
    keyed(&repo);
    repo
}

/// One check that passes while the branch `outside` exists, which no list can name.
fn reads_outside(required: &str) -> Repo {
    let repo = Repo::init(&[]);
    let tool = known_tool(&repo);
    let policy = format!(
        "version = 3\n[checks.web]\nrun = [\"{tool}\", \"verify\", \"outside\"]\n\
         reads = [\"web/**\"]\n{required}[files]\nunchecked = [\"**/*.md\"]\n"
    );
    repo.write(".jtac/policy.toml", policy.as_bytes());
    repo.write(".gitignore", b"*.profraw\n");
    repo.write("web/a.txt", b"one\n");
    repo.commit("base");
    keyed(&repo);
    repo.git(&["branch", "outside"]);
    repo
}

/// The ids of the checks that ran and were not a cached pass, the rules' own left out.
fn fresh(v: &Value) -> Vec<String> {
    let checks = v["checks"].as_array().unwrap();
    checks
        .iter()
        .filter(|c| c["cached_from"].is_null() && c["id"] != "integrity")
        .map(|c| c["id"].as_str().unwrap().to_owned())
        .collect()
}

fn cleared(repo: &Repo, args: &[&str]) -> Vec<String> {
    let (code, v) = json(repo, args);
    assert_eq!(code, 0, "{v}");
    fresh(&v)
}

const CHECK: &[&str] = &["check", "--json"];

#[test]
fn a_commit_reruns_only_the_checks_that_read_what_it_changed() {
    let repo = monorepo("\"web/**\"");
    repo.git(&["switch", "-qc", "feature"]);
    assert_eq!(cleared(&repo, CHECK), ["all", "api", "web"], "nothing kept");
    let table: &[(&str, &[&str])] = &[
        ("web/a.txt", &["all", "web"]),
        ("api/a.txt", &["all", "api"]),
        ("README.md", &["all"]),
        ("new/a.txt", &["all", "api", "web"]),
    ];
    for (path, want) in table {
        repo.write(path, b"two\n");
        repo.commit(path);
        assert_eq!(cleared(&repo, CHECK), *want, "{path}");
    }
    repo.write("web/a.txt", b"one\n");
    repo.commit("back to files that passed before, under another tree");
    assert_eq!(cleared(&repo, CHECK), ["all", "web"], "`new/a.txt` is new");
    let (code, v) = json(&repo, &["verify", "HEAD", "--json"]);
    assert_eq!(code, 0, "{v}");
}

#[test]
fn a_second_worktree_takes_the_passes_of_the_first() {
    let repo = monorepo("\"web/**\"");
    cleared(&repo, CHECK);
    let linked = Repo::empty();
    let at = linked.path().to_string_lossy().into_owned();
    repo.git(&["worktree", "add", "-q", "-b", "feature", &at]);
    linked.write("web/a.txt", b"two\n");
    linked.git(&["commit", "-qam", "web"]);
    assert_eq!(cleared(&linked, CHECK), ["all", "web"]);
}

/// A misspelled pattern would otherwise keep a pass its own files no longer earn.
#[test]
fn a_pattern_that_matches_no_file_is_named_and_its_check_reads_every_file() {
    let repo = monorepo("\"web/**\", \"wbe/**\"");
    let (_, v) = json(&repo, CHECK);
    let named = |v: &Value| {
        v["notes"].as_array().unwrap().iter().any(|n| {
            n.as_str()
                .unwrap()
                .starts_with("checks.web.reads `wbe/**` matches no file")
        })
    };
    assert!(named(&v), "{v}");
    repo.git(&["switch", "-qc", "feature"]);
    repo.write("README.md", b"two\n");
    repo.commit("docs");
    let (code, v) = json(&repo, CHECK);
    assert_eq!((code, fresh(&v)), (0, vec!["all".into(), "web".into()]));
    assert!(named(&v), "{v}");
}

/// The merge decision rests on no list: a `reads` that names too little is a red CI run and
/// never a merge nobody checked.
#[test]
fn ci_takes_no_pass_from_the_files_a_check_reads() {
    let repo = monorepo("\"web/**\"");
    cleared(&repo, CHECK);
    repo.git(&["switch", "-qc", "feature"]);
    repo.write("README.md", b"two\n");
    repo.commit("docs");
    assert_eq!(cleared(&repo, CHECK), ["all"]);
    let (_, v) = json(&repo, &["ci", "--base", "main", "--json"]);
    assert_eq!(fresh(&v["verdict"]), ["all", "api", "web"], "{v}");
    repo.git(&["switch", "-q", "main"]);
    repo.write("CHANGES.md", b"two\n");
    repo.commit("docs on main");
    let old = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["merge", "-q", "--no-ff", "-m", "merge", "feature"]);
    let (_, v) = json(
        &repo,
        &["check", "--from", "feature", "--base", &old, "--json"],
    );
    assert_eq!(fresh(&v["verdict"]), ["all", "api", "web"], "{v}");
}

/// A check that reads what no list can name, here a file of `.git`, fails in CI under a root
/// that took its earlier pass; the way out CI prints is the one that works.
#[test]
fn ci_names_a_fresh_check_for_a_root_that_took_a_pass_it_does_not_reach() {
    let repo = reads_outside("required = false\n");
    repo.git(&["switch", "-qc", "feature"]);
    repo.write("web/a.txt", b"two\n");
    repo.commit("web");
    assert_eq!(cleared(&repo, CHECK), ["web"], "`outside` is a range");
    repo.write("README.md", b"two\n");
    repo.commit("docs");
    repo.git(&["branch", "-D", "outside"]);
    assert!(cleared(&repo, CHECK).is_empty());
    let (code, v) = json(&repo, &["ci", "--base", "main", "--json"]);
    assert_eq!(
        (code, &v["head_root"]["compared"]),
        (1, &"disagreed".into())
    );
    let part = &v["reasons"][0];
    assert!(
        part["why"]
            .as_str()
            .unwrap()
            .contains("took an earlier pass"),
        "{v}"
    );
    assert!(
        part["how"]
            .as_str()
            .unwrap()
            .contains("`jtac check --fresh`"),
        "{v}"
    );
    let head = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&[
        "update-ref",
        "-d",
        &format!("refs/jtac/roots/{}/{head}", &head[..2]),
    ]);
    let (_, v) = json(&repo, &["check", "--fresh", "--json"]);
    assert_eq!(fresh(&v), ["web"]);
    let (code, v) = json(&repo, &["ci", "--base", "main", "--json"]);
    assert_eq!(
        (code, &v["head_root"]["compared"]),
        (0, &"agreed".into()),
        "{v}"
    );
}

#[test]
fn a_fresh_check_takes_no_pass_and_leaves_its_own() {
    let repo = monorepo("\"web/**\"");
    cleared(&repo, CHECK);
    let every = ["all", "api", "web"];
    assert_eq!(cleared(&repo, &["check", "--fresh", "--json"]), every);
    assert!(cleared(&repo, CHECK).is_empty());
}

/// The refusals name plain `jtac check`, which would take back the pass `--fresh` disproved.
#[test]
fn a_fresh_check_that_fails_ends_the_pass_it_would_have_taken() {
    let repo = reads_outside("");
    cleared(&repo, CHECK);
    repo.git(&["branch", "-D", "outside"]);
    assert!(cleared(&repo, CHECK).is_empty());
    for args in [&["check", "--fresh", "--json"], CHECK] {
        let (code, v) = json(&repo, args);
        assert_eq!(code, 1, "{v}");
        assert_eq!(fresh(&v), ["web"], "{v}");
    }
}

#[cfg(unix)]
#[test]
fn a_fresh_check_that_fails_and_dirties_the_tree_ends_the_pass_too() {
    use std::os::unix::fs::PermissionsExt;
    let repo = Repo::init(&[]);
    let script = "#!/bin/sh\n[ \"$1\" = --version ] && echo 1 && exit\n\
                  git rev-parse -q --verify outside || { echo x > stray; exit 1; }\n";
    let tool = repo.write(".git/python3", script.as_bytes());
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    let policy = format!(
        "version = 3\n[checks.web]\nrun = [\"{}\"]\nreads = [\"web/**\"]\n",
        tool.display()
    );
    repo.write(".jtac/policy.toml", policy.as_bytes());
    repo.write("web/a.txt", b"one\n");
    repo.commit("base");
    keyed(&repo);
    repo.git(&["branch", "outside"]);
    cleared(&repo, CHECK);
    assert!(cleared(&repo, CHECK).is_empty());
    repo.git(&["branch", "-D", "outside"]);
    for args in [&["check", "--fresh"], &["check"][..]] {
        let out = repo.command(env!("CARGO_BIN_EXE_jtac"), args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        repo.remove("stray");
    }
}

/// Its passes are no tree's, so a preview neither takes one nor leaves one.
#[test]
fn a_preview_takes_no_pass_and_leaves_none() {
    let repo = monorepo("\"web/**\"");
    let preview = &["check", "--preview", "--json"];
    assert_eq!(cleared(&repo, preview), ["all", "api", "web"]);
    assert_eq!(cleared(&repo, CHECK), ["all", "api", "web"]);
    assert_eq!(cleared(&repo, preview), ["all", "api", "web"]);
}

/// The team gate refuses to run a check where the install its policy names has not run: each
/// would fail for want of it, and the change would be blamed.
#[test]
fn the_team_gate_runs_no_check_where_the_install_has_not_run() {
    let repo = Repo::init(&[]);
    let tool = known_tool(&repo);
    let policy = format!(
        "version = 3\n[checks.all]\nrun = [\"{tool}\", \"--version\"]\n\
         [install]\nrun = [\"mkdir\", \"deps\"]\nmakes = [\"deps\"]\n"
    );
    repo.write(".jtac/policy.toml", policy.as_bytes());
    repo.write(".gitignore", b"*.profraw\n");
    repo.commit("base");
    keyed(&repo);
    let out = repo.command(env!("CARGO_BIN_EXE_jtac"), CHECK);
    assert_eq!(out.status.code(), Some(2));
    let v: Value = serde_json::from_slice(&out.stderr).unwrap();
    let v = &v["error"];
    assert_eq!(
        v["what"],
        "no check ran: `deps` is not in this work tree, so the install has not run here."
    );
    let how = v["how"].as_str().unwrap();
    assert!(how.starts_with("Run `mkdir deps` in this work tree"), "{v}");
    assert!(
        how.contains("then this jtac command again; in a CI job, that is a step before jtac's."),
        "{v}"
    );
    std::fs::create_dir(repo.path().join("deps")).unwrap();
    assert_eq!(cleared(&repo, CHECK), ["all"]);
}
