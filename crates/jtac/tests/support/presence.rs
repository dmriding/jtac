//! The fixed-date repository and key generation `tests/presence.rs` and
//! `examples/presence_fixtures.rs` share: the fixture's commit waivers name the commit this
//! builds, so one recipe makes it in both.

use std::path::Path;
use std::process::{Command, Stdio};

use jtac_testkit::Repo;

/// Every fixture commit's date: a tree that is the same bytes gives the same commit id, which
/// the commit waivers name. A rule waiver expires within 30 days of its `ts`.
pub const DATE: &str = "1764849600 +0000";
pub const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/presence.json");

pub struct Fixed {
    pub repo: Repo,
    _origin: Repo,
    pub commit: String,
}

/// `main` holds a policy, a test and `signers`, pushed to a bare `origin` whose HEAD the clone
/// names; `feature` removes the test, which blocks unless a commit waiver declares it off.
pub fn fixed(signers: &str) -> Fixed {
    let repo = Repo::init(&["--object-format=sha1"]);
    repo.write(".jtac/policy.toml", b"version = 1\n");
    repo.write(".jtac/signers", signers.as_bytes());
    repo.write(".gitignore", b"*.profraw\n");
    repo.write("src/lib.rs", b"#[test]\nfn keeps() {}\nfn a() {}\n");
    repo.commit_at("main", DATE);
    let origin = Repo::bare(&[]);
    let url = origin.path().to_string_lossy().into_owned();
    repo.git(&["remote", "add", "origin", &url]);
    repo.git(&["push", "-q", "origin", "main"]);
    repo.git(&["remote", "set-head", "origin", "main"]);
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("src/lib.rs", b"fn a() {}\n");
    let commit = repo.commit_at("remove the test", DATE);
    Fixed {
        repo,
        _origin: origin,
        commit,
    }
}

pub fn keygen(args: &[&str], path: &Path) {
    let out = Command::new("ssh-keygen")
        .args(["-q", "-N", ""])
        .args(args)
        .arg("-f")
        .arg(path)
        .env_remove("SSH_ASKPASS")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "ssh-keygen {args:?}: {stderr}");
}
