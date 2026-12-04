//! Signer roles (DESIGN.md section 15.3, M23): a waiver counts only where the trust in force
//! names its signer for `jtac-lever-v1`, `check` and `status` judging it under the default
//! branch tip's `.jtac/signers`, every other reader under the file it already reads.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use jtac_core::{Action, Body, GitOid, LeverBody, Node, Scope, Sha256Digest, Signer};
use jtac_testkit::{Repo, TOKEN, TOKEN_PUB};
use serde_json::Value;

fn me() -> String {
    env!("CARGO_BIN_EXE_jtac").replace('\\', "/")
}

fn key(repo: &Repo, name: &str, email: &str) -> PathBuf {
    let key = repo.path().join(".git").join(name);
    let out = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", email, "-f"])
        .arg(&key)
        .env_remove("SSH_ASKPASS")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    key
}

/// A signers line for `key`, under `namespaces` when given.
fn line(key: &Path, email: &str, namespaces: Option<&str>) -> String {
    let public = std::fs::read_to_string(key.with_extension("pub")).unwrap();
    let public: Vec<&str> = public.split_whitespace().take(2).collect();
    let option = namespaces.map_or(String::new(), |n| format!("namespaces=\"{n}\" "));
    format!("{email} {option}{}\n", public.join(" "))
}

fn use_key(repo: &Repo, key: &Path, email: &str) {
    let path = key.to_string_lossy().replace('\\', "/");
    repo.git(&["config", "jtac.signingkey", &path]);
    repo.git(&["config", "user.email", email]);
}

struct Ran {
    code: i32,
    stdout: String,
    stderr: String,
}

fn jtac(repo: &Repo, args: &[&str]) -> Ran {
    let out = repo.command(env!("CARGO_BIN_EXE_jtac"), args);
    let stderr = String::from_utf8(out.stderr).unwrap();
    let code = out.status.code().unwrap_or(-1);
    assert!(code != 2, "{args:?}: {stderr}");
    Ran {
        code,
        stdout: String::from_utf8(out.stdout).unwrap(),
        stderr,
    }
}

fn ok(repo: &Repo, args: &[&str]) {
    let ran = jtac(repo, args);
    assert_eq!(ran.code, 0, "{args:?}: {}", ran.stdout);
}

fn json(repo: &Repo, args: &[&str]) -> (i32, Value) {
    let ran = jtac(repo, args);
    (ran.code, serde_json::from_str(&ran.stdout).unwrap())
}

fn root_ref(commit: &str) -> String {
    format!("refs/jtac/roots/{}/{commit}", &commit[..2])
}

fn has_root(repo: &Repo, commit: &str) -> bool {
    let name = root_ref(commit);
    let out = repo.command("git", &["rev-parse", "--verify", "-q", &name]);
    out.status.success()
}

/// The developer key `dev`, an override key `lead`, and a key no file names, `other`.
struct Team {
    repo: Repo,
    dev: PathBuf,
    lead: PathBuf,
    other: PathBuf,
    main: String,
    origin: Repo,
}

/// `main` with a policy, a test and `.jtac/signers` from `signers` (none for `None`),
/// checked, pushed to a bare `origin` whose HEAD the clone names; `feature` checked out.
fn team(signers: impl Fn(&Team) -> Option<String>) -> Team {
    let repo = Repo::init(&[]);
    let policy = format!(
        "version = 1\n[checks.ok]\nrun = [\"{}\", \"--version\"]\n",
        me()
    );
    repo.write(".jtac/policy.toml", policy.as_bytes());
    repo.write(".gitignore", b"*.profraw\n");
    repo.write("src/lib.rs", b"#[test]\nfn keeps() {}\nfn a() {}\n");
    let origin = Repo::bare(&[]);
    let mut t = Team {
        dev: key(&repo, "dev", "dev@example.com"),
        lead: key(&repo, "lead", "lead@example.com"),
        other: key(&repo, "other", "other@example.com"),
        repo,
        main: String::new(),
        origin,
    };
    if let Some(text) = signers(&t) {
        t.repo.write(".jtac/signers", text.as_bytes());
    }
    use_key(&t.repo, &t.dev, "dev@example.com");
    t.main = t.repo.commit("main");
    ok(&t.repo, &["check"]);
    let url = t.origin.path().to_string_lossy().into_owned();
    t.repo.git(&["remote", "add", "origin", &url]);
    t.repo.git(&["push", "-q", "origin", "main"]);
    t.repo.git(&["remote", "set-head", "origin", "main"]);
    t.repo.git(&["switch", "-q", "-c", "feature"]);
    t
}

/// The dev key confined to roots, the lead key to waivers.
fn confined(t: &Team) -> Option<String> {
    Some(format!(
        "{}{}",
        line(&t.dev, "dev@example.com", Some("jtac-root-v1")),
        line(&t.lead, "lead@example.com", Some("jtac-lever-v1"))
    ))
}

impl Team {
    fn remove_test(&self) -> String {
        self.repo.write("src/lib.rs", b"fn a() {}\n");
        self.repo.commit("remove the test")
    }

    /// `jtac waive` with `args`, signed by `key` as `email`; the dev key back after.
    fn waive_as(&self, key: &Path, email: &str, args: &[&str]) -> Ran {
        use_key(&self.repo, key, email);
        let mut all = vec!["waive"];
        all.extend(args);
        let ran = jtac(&self.repo, &all);
        assert_eq!(ran.code, 0, "{all:?}: {}", ran.stdout);
        use_key(&self.repo, &self.dev, "dev@example.com");
        ran
    }
}

fn code(row: &Value) -> &str {
    row["withheld"]["code"].as_str().unwrap_or("counted")
}

#[test]
fn a_waiver_the_default_branch_confines_its_key_from_is_withheld_by_check_status_and_ci() {
    let t = team(confined);
    let tip = t.remove_test();
    t.waive_as(&t.dev, "dev@example.com", &["HEAD", "--reason", "obsolete"]);
    let (exit, v) = json(&t.repo, &["check", "--json"]);
    assert_eq!(exit, 1, "{v}");
    assert!(v["root"].is_null() && !has_root(&t.repo, &tip), "{v}");
    assert_eq!(v["waivers"], serde_json::json!([]));
    let w = &v["withheld_waivers"][0];
    assert_eq!(
        (code(w), &w["counted"]),
        ("not-permitted", &Value::Bool(false))
    );
    assert_eq!(w["principal"], "dev@example.com");
    let text = jtac(&t.repo, &["check"]).stdout;
    assert_eq!(text.matches("not-permitted").count(), 1, "{text}");
    assert!(
        text.contains("  waiver  not applied (not-permitted: "),
        "{text}"
    );
    let (_, s) = json(&t.repo, &["status", "--json"]);
    assert_eq!(s["waivers"], serde_json::json!([]));
    assert_eq!(code(&s["withheld_waivers"][0]), "not-permitted", "{s}");
    let text = jtac(&t.repo, &["status"]).stdout;
    assert!(
        text.contains("  waiver  not applied (not-permitted: "),
        "{text}"
    );
    t.repo.git(&["remote", "set-head", "origin", "--delete"]);
    ok(&t.repo, &["check"]);
    t.repo.git(&["remote", "set-head", "origin", "main"]);
    let (exit, c) = json(&t.repo, &["ci", "--base", "main", "--json"]);
    assert_eq!(exit, 1, "{c}");
    assert_eq!(code(&c["withheld_waivers"][0]), "not-permitted", "{c}");
    assert_eq!(c["withheld_waivers"][0]["counted"], false);
}

/// A signers file on the default branch that no reader may trust is refused by `check` and
/// `status`, naming the branch it was read at, never HEAD.
#[test]
fn a_default_branch_signers_file_too_large_to_trust_is_refused_naming_that_branch() {
    let t = team(|_| Some(format!("{}\n", "#".repeat(1 << 20))));
    t.remove_test();
    t.repo.git(&["remote", "set-head", "origin", "--delete"]);
    t.waive_as(&t.dev, "dev@example.com", &["HEAD", "--reason", "obsolete"]);
    t.repo.git(&["remote", "set-head", "origin", "main"]);
    for cmd in [
        &["check"][..],
        &["status"],
        &["waive", "HEAD", "--reason", "again"],
    ] {
        let out = t.repo.command(env!("CARGO_BIN_EXE_jtac"), cmd);
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(2), "{cmd:?}: {stderr}");
        assert!(
            stderr.contains("`.jtac/signers` at origin/main is larger than the trust file cap"),
            "{cmd:?}: {stderr}"
        );
        assert!(!stderr.contains("at HEAD"), "{cmd:?}: {stderr}");
    }
}

/// The override key clears what the confined key could not, and the withheld waivers, a CI
/// waiver among them, ride in no root.
#[test]
fn a_waiver_signed_by_a_key_whose_line_names_jtac_lever_v1_clears_the_finding_at_check_and_ci() {
    let t = team(confined);
    let tip = t.remove_test();
    t.waive_as(&t.dev, "dev@example.com", &["HEAD", "--reason", "mine"]);
    t.waive_as(
        &t.dev,
        "dev@example.com",
        &["HEAD", "--ci", "--reason", "ci"],
    );
    t.waive_as(
        &t.lead,
        "lead@example.com",
        &["HEAD", "--reason", "approved"],
    );
    let (exit, v) = json(&t.repo, &["check", "--json"]);
    assert_eq!(exit, 0, "{v}");
    assert_eq!(v["state"], "declared_off");
    assert_eq!(v["waivers"][0]["principal"], "lead@example.com");
    assert_eq!(v["waivers"][0]["counted"], true);
    assert!(v["waivers"][0]["withheld"].is_null(), "{v}");
    let withheld: Vec<&str> = (v["withheld_waivers"].as_array().unwrap().iter())
        .map(code)
        .collect();
    assert_eq!(withheld, ["not-permitted", "not-permitted"], "{v}");
    let blob = format!("{}:root.json", root_ref(&tip));
    let root: Value = serde_json::from_str(&t.repo.git(&["cat-file", "blob", &blob])).unwrap();
    let carried = root["levers"].as_array().unwrap();
    assert_eq!(carried.len(), 1, "{root}");
    assert_eq!(
        carried[0]["node"]["body"]["signer"]["principal"],
        "lead@example.com"
    );
    let (exit, c) = json(&t.repo, &["ci", "--base", "main", "--json"]);
    assert_eq!(exit, 0, "{c}");
    assert_eq!(c["withheld_waivers"], serde_json::json!([]));
    assert_eq!(c["verdict"]["state"], "declared_off");
}

/// `waive` with the root's key, which the default branch confines, keeps the waiver and says
/// what `check` will do with it; the same person's override key, named by `jtac.waivekey`,
/// signs one that clears the finding at `check` and at CI.
#[test]
fn a_waiver_signed_through_jtac_waivekey_clears_the_finding_the_roots_key_could_not() {
    let t = team(|t| {
        let lever = key(&t.repo, "override", "dev@example.com");
        Some(format!(
            "{}{}",
            line(&t.dev, "dev@example.com", Some("jtac-root-v1")),
            line(&lever, "dev@example.com", Some("jtac-lever-v1"))
        ))
    });
    t.remove_test();
    let ran = jtac(&t.repo, &["waive", "HEAD", "--reason", "mine", "--json"]);
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let root: Value = serde_json::from_str(&ran.stdout).unwrap();
    assert_eq!(root["counted"], false, "{root}");
    assert_eq!(code(&root), "not-permitted", "{root}");
    for part in [
        "will not apply it (not-permitted): ",
        "under the `.jtac/signers` of origin/main.\n",
        "This is a note, not a refusal",
        "`git config jtac.waivekey <that key's .pub file>`, then `jtac waive HEAD --reason mine`",
        "the gate reads the file on origin/main",
    ] {
        assert!(ran.stderr.contains(part), "{part:?}: {}", ran.stderr);
    }
    let lever = t.repo.path().join(".git").join("override");
    let path = lever.to_string_lossy().replace('\\', "/");
    t.repo.git(&["config", "jtac.waivekey", &path]);
    let ran = jtac(
        &t.repo,
        &["waive", "HEAD", "--reason", "approved", "--json"],
    );
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    let over: Value = serde_json::from_str(&ran.stdout).unwrap();
    assert_eq!(over["counted"], true, "{over}");
    assert!(over["withheld"].is_null(), "{over}");
    assert_eq!(over["signer"]["principal"], "dev@example.com");
    assert_ne!(over["signer"]["fingerprint"], root["signer"]["fingerprint"]);
    assert!(
        !ran.stderr.contains("jtac: this waiver is kept"),
        "{}",
        ran.stderr
    );
    let (exit, v) = json(&t.repo, &["check", "--json"]);
    assert_eq!(exit, 0, "{v}");
    assert_eq!(v["state"], "declared_off");
    assert_eq!(v["waivers"][0]["lever"], over["lever"], "{v}");
    assert_eq!(v["withheld_waivers"][0]["lever"], root["lever"], "{v}");
    let (exit, c) = json(&t.repo, &["ci", "--base", "main", "--json"]);
    assert_eq!(exit, 0, "{c}");
    assert_eq!(c["verdict"]["state"], "declared_off");
}

/// `waive --ci` on a merge from before the default branch narrowed the key reads the
/// narrowing, as `check` on that merge would, not the merge's own file.
#[test]
fn waive_ci_on_a_merge_from_before_the_narrowing_reads_the_narrowing() {
    let t = team(|t| Some(line(&t.dev, "dev@example.com", None)));
    t.repo.git(&["switch", "-q", "main"]);
    t.repo.write("src/other.rs", b"fn b() {}\n");
    let merged = t.repo.commit("merged without CI");
    let narrowed = line(&t.dev, "dev@example.com", Some("jtac-root-v1"));
    t.repo.write(".jtac/signers", narrowed.as_bytes());
    t.repo.commit("narrow the dev key");
    t.repo.git(&["push", "-q", "origin", "main"]);
    let ran = jtac(
        &t.repo,
        &["waive", &merged, "--ci", "--reason", "runners were down"],
    );
    assert_eq!(ran.code, 0, "{}", ran.stderr);
    assert!(
        ran.stdout
            .contains("  counts  no, at `check` and CI (not-permitted: "),
        "{}",
        ran.stdout
    );
    let again = format!("`jtac waive {merged} --ci --reason 'runners were down'`");
    assert!(ran.stderr.contains(&again), "{}", ran.stderr);
}

/// A hardware key signs a waiver through the agent alone: named by its handle, `waive`
/// refuses and names `ssh-add`; named by its `.pub` with a usable handle beside it and the
/// agent empty (the test kit passes no `SSH_AUTH_SOCK`), ssh-keygen is given the temp copy,
/// never that `.pub`, so the handle is out of its reach. Neither keeps a waiver.
#[test]
fn waive_signs_with_a_hardware_key_only_through_the_agent_and_names_ssh_add() {
    let t = team(confined);
    let handle = t.repo.path().join(".git").join("token");
    std::fs::write(&handle, TOKEN).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let private = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(&handle, private).unwrap();
    }
    std::fs::write(handle.with_extension("pub"), format!("{TOKEN_PUB}\n")).unwrap();
    t.remove_test();
    let rows = [
        (
            "",
            &[
                "`jtac.waivekey` names ",
                "a hardware key's file that is not its `.pub`",
                "Run `ssh-add ",
                "key::<its line from ssh-add -L>'`; then `jtac waive HEAD --reason mine`.",
            ][..],
        ),
        (
            ".pub",
            &[
                "cannot sign",
                "-f ",
                "jtac-key-",
                "`git config jtac.waivekey`",
                "`ssh-add <key>`",
            ],
        ),
    ];
    for (suffix, parts) in rows {
        let path = format!("{}{suffix}", handle.to_string_lossy().replace('\\', "/"));
        t.repo.git(&["config", "jtac.waivekey", &path]);
        let out = t
            .repo
            .command(&me(), &["waive", "HEAD", "--reason", "mine"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{suffix:?}: {stderr}");
        for part in parts {
            assert!(stderr.contains(part), "{suffix:?} {part:?}: {stderr}");
        }
        assert!(!stderr.contains("token.pub -n"), "{suffix:?}: {stderr}");
    }
    let (_, s) = json(&t.repo, &["status", "--json"]);
    assert_eq!(s["withheld_waivers"], serde_json::json!([]), "{s}");
}

/// The file is the default branch tip's, not the branch's own or its base's: a key narrowed
/// on `main` after the branch was cut is narrowed here, whatever `--base` names.
#[test]
fn a_branch_cut_before_the_default_branch_narrowed_the_key_reads_the_narrowing() {
    let open = |t: &Team| Some(line(&t.dev, "dev@example.com", None));
    let t = team(open);
    t.remove_test();
    t.waive_as(&t.dev, "dev@example.com", &["HEAD", "--reason", "obsolete"]);
    let (exit, v) = json(&t.repo, &["check", "--preview", "--json"]);
    assert_eq!(exit, 0, "{v}");
    assert_eq!(v["waivers"][0]["counted"], true);
    t.repo.git(&["switch", "-q", "main"]);
    let narrowed = line(&t.dev, "dev@example.com", Some("jtac-root-v1"));
    t.repo.write(".jtac/signers", narrowed.as_bytes());
    t.repo.commit("narrow the dev key");
    t.repo.git(&["push", "-q", "origin", "main"]);
    t.repo.git(&["switch", "-q", "feature"]);
    for base in [None, Some("HEAD~1"), Some(t.main.as_str())] {
        let mut args = vec!["check", "--preview", "--json"];
        args.extend(base.map(|b| ["--base", b]).iter().flatten());
        let (exit, v) = json(&t.repo, &args);
        assert_eq!(exit, 1, "{base:?}: {v}");
        assert_eq!(code(&v["withheld_waivers"][0]), "not-permitted", "{base:?}");
    }
}

/// `release` reads the tag's own file, where the key is unconfined, and keeps the waiver;
/// `verify` and `audit` at a later HEAD read HEAD's, which narrowed it, and withhold it.
#[test]
fn release_keeps_a_waiver_its_tags_file_permits_and_verify_and_audit_rows_say_counted() {
    let t = team(|t| Some(line(&t.dev, "dev@example.com", None)));
    let tip = t.remove_test();
    t.waive_as(&t.dev, "dev@example.com", &["HEAD", "--reason", "obsolete"]);
    ok(&t.repo, &["check"]);
    t.repo.git(&["tag", "-a", "-m", "v1", "v1"]);
    let narrowed = line(&t.dev, "dev@example.com", Some("jtac-root-v1"));
    t.repo.write(".jtac/signers", narrowed.as_bytes());
    t.repo.commit("narrow the dev key");
    let (_, r) = json(&t.repo, &["release", "v1", "--from", &t.main, "--json"]);
    assert_eq!(r["signers"], "v1:.jtac/signers", "{r}");
    assert_eq!(r["untrusted"], serde_json::json!([]), "{r}");
    assert_eq!(r["waivers"][0]["counted"], true, "{r}");
    assert!(r["waivers"][0]["withheld"].is_null(), "{r}");
    for reader in ["verify", "audit"] {
        let (_, v) = json(&t.repo, &[reader, &tip, "--json"]);
        let row = &v["waivers"][0];
        assert_eq!(row["commit"], format!("sha1:{tip}"), "{reader}: {v}");
        assert_eq!(row["counted"], false, "{reader}: {v}");
        assert_eq!(code(row), "not-permitted", "{reader}: {v}");
    }
    let text = jtac(&t.repo, &["verify", &tip]).stdout;
    assert!(text.contains("; not applied (not-permitted: "), "{text}");
}

/// With no CI gate, a committed signers file that does not name a contributor's key
/// withholds that contributor's waiver as an unknown signer's.
#[test]
fn a_signers_file_that_does_not_name_a_contributors_key_withholds_its_waiver_as_unknown() {
    let t = team(|t| Some(line(&t.dev, "dev@example.com", None)));
    let tip = t.remove_test();
    t.waive_as(&t.other, "other@example.com", &["HEAD", "--reason", "mine"]);
    let (exit, v) = json(&t.repo, &["check", "--json"]);
    assert_eq!(exit, 1, "{v}");
    assert_eq!(code(&v["withheld_waivers"][0]), "unknown-signer", "{v}");
    assert!(!has_root(&t.repo, &tip));
}

/// No trust in force: the default branch tip holds no signers file, or the clone names no
/// default branch. Every waiver whose signature holds is offered, with a note.
#[test]
fn with_no_signers_file_on_the_default_branch_or_no_default_branch_waivers_apply_as_before() {
    let t = team(|_| None);
    t.remove_test();
    let args = ["HEAD", "--reason", "mine", "--json"];
    let ran = t.waive_as(&t.other, "other@example.com", &args);
    let w: Value = serde_json::from_str(&ran.stdout).unwrap();
    assert_eq!(w["counted"], true, "{w}");
    assert!(ran.stderr.is_empty(), "{}", ran.stderr);
    let (exit, v) = json(&t.repo, &["check", "--preview", "--json"]);
    assert_eq!(exit, 0, "{v}");
    assert_eq!(v["waivers"][0]["counted"], true);
    let notes = v["notes"].to_string();
    assert!(
        notes.contains("origin/main holds no `.jtac/signers`"),
        "{notes}"
    );
    t.repo.git(&["remote", "set-head", "origin", "--delete"]);
    for args in [
        &["check", "--preview", "--json"][..],
        &["check", "--preview", "--json", "--base", "HEAD~1"],
    ] {
        let (exit, v) = json(&t.repo, args);
        assert_eq!(exit, 0, "{args:?}: {v}");
        let notes = v["notes"].to_string();
        assert!(notes.contains("signer unjudged"), "{args:?}: {notes}");
        assert!(
            notes.contains("git remote set-head origin --auto"),
            "{notes}"
        );
    }
    let (_, s) = json(&t.repo, &["status", "--json"]);
    assert_eq!(s["waivers"][0]["counted"], true, "{s}");
    assert!(s["notes"].to_string().contains("signer unjudged"), "{s}");
    let ran = jtac(&t.repo, &["waive", "HEAD", "--reason", "again", "--json"]);
    let w: Value = serde_json::from_str(&ran.stdout).unwrap();
    assert_eq!((ran.code, &w["counted"]), (0, &Value::Bool(true)), "{w}");
    assert!(ran.stderr.is_empty(), "{}", ran.stderr);
}

/// An expired stored waiver is skipped before any signature check: a corrupt signature on
/// one leaves no note, and no ssh-keygen is started for it, where one on a live waiver is
/// named.
#[test]
fn an_expired_stored_waiver_triggers_no_signature_check() {
    let t = team(|t| Some(line(&t.dev, "dev@example.com", None)));
    let tip = t.remove_test();
    let tree = t.repo.git(&["rev-parse", "HEAD^{tree}"]);
    let lever = |scope: Scope, expires: Option<&str>| Node {
        tree: format!("sha1:{tree}").parse().unwrap(),
        policy: Sha256Digest::of(b"policy"),
        ts: "2026-01-01T00:00:00Z".parse().unwrap(),
        body: Body::Lever(LeverBody {
            action: Action::Waive,
            signer: Signer {
                principal: "dev@example.com".into(),
                fingerprint: "SHA256:none".into(),
            },
            reason: "planted".into(),
            scope: Some(scope),
            expires: expires.map(|e| e.parse().unwrap()),
            agent: None,
        }),
    };
    let rule = Scope::Rule {
        rule: "JT-TEST-001".into(),
        path: "src/".into(),
    };
    let store = jtac_store::Store::open(t.repo.path()).unwrap();
    store
        .put_lever(
            &lever(rule, Some("2026-01-02T00:00:00Z")),
            "not a signature",
        )
        .unwrap();
    t.repo
        .git(&["config", "gpg.ssh.program", "/nonexistent/ssh-keygen"]);
    let (exit, v) = json(&t.repo, &["check", "--preview", "--json"]);
    assert_eq!(exit, 1, "{v}");
    assert!(!v["notes"].to_string().contains("is not applied"), "{v}");
    t.repo.git(&["config", "--unset", "gpg.ssh.program"]);
    let commit: GitOid = format!("sha1:{tip}").parse().unwrap();
    let live = Scope::Commit { commit, gate: None };
    store
        .put_lever(&lever(live, None), "not a signature")
        .unwrap();
    let (_, v) = json(&t.repo, &["check", "--preview", "--json"]);
    assert!(v["notes"].to_string().contains("is not applied"), "{v}");
}
