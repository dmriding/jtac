//! Writes `tests/fixtures/presence.json` (DESIGN.md section 15.3, M24): run by
//! `tests/fixtures/presence.sh`, which builds OpenSSH's `sk-dummy`, names it in
//! `JTAC_SK_DUMMY` and the gate binary in `JTAC_BIN`. Each waiver is signed by `jtac waive`
//! through an ssh-agent holding the key, as a person's token signs.

use std::path::PathBuf;
use std::process::{Command, Stdio};

use jtac_store::Store;
use jtac_testkit::Repo;
use serde_json::Value;

#[path = "../tests/support/presence.rs"]
mod support;

use support::{FIXTURE, fixed, keygen};

fn jtac(repo: &Repo, args: &[&str], env: &[(&str, &str)]) -> (i32, String, String) {
    let bin = std::env::var("JTAC_BIN").expect("JTAC_BIN names the jtac binary");
    let out = repo.command_with(&bin, args, env);
    let stderr = String::from_utf8(out.stderr).unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8(out.stdout).unwrap(),
        stderr,
    )
}

fn main() {
    let provider = std::env::var("JTAC_SK_DUMMY").expect("JTAC_SK_DUMMY names sk-dummy.so");
    let keys = Repo::empty();
    let specs = [
        ("ed25519-sk-touched", "ed25519-sk", true),
        ("ed25519-sk-untouched", "ed25519-sk", false),
        ("ecdsa-sk-touched", "ecdsa-sk", true),
        ("ecdsa-sk-untouched", "ecdsa-sk", false),
        ("ed25519", "ed25519", true),
    ];
    let mut signers = String::new();
    for (name, kind, touch) in specs {
        let path = keys.path().join(name);
        let principal = format!("{name}@example.com");
        let mut args = vec!["-t", kind, "-C", &principal];
        if kind.ends_with("-sk") {
            args.extend(["-w", &provider]);
        }
        if !touch {
            args.extend(["-O", "no-touch-required"]);
        }
        keygen(&args, &path);
        let public = std::fs::read_to_string(path.with_extension("pub")).unwrap();
        let public: Vec<&str> = public.split_whitespace().take(2).collect();
        signers.push_str(&format!("{principal} {}\n", public.join(" ")));
    }
    let f = fixed(&signers);
    let sock = keys.path().join("agent.sock");
    let mut agent = Command::new("ssh-agent")
        .arg("-D")
        .arg("-a")
        .arg(&sock)
        .args(["-P", &provider])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..100 {
        if sock.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let sock_text = sock.to_string_lossy().into_owned();
    let env = [("SSH_AUTH_SOCK", sock_text.as_str())];
    let plain = keys
        .path()
        .join("ed25519")
        .to_string_lossy()
        .replace('\\', "/");
    f.repo.git(&["config", "jtac.signingkey", &plain]);
    for (name, kind, _) in specs {
        let path = keys.path().join(name);
        let waivekey = if kind.ends_with("-sk") {
            let out = Command::new("ssh-add")
                .args(["-q", "-S", &provider])
                .arg(&path)
                .env("SSH_AUTH_SOCK", &sock)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "ssh-add {name}: {stderr}");
            path.with_extension("pub")
        } else {
            path
        };
        let waivekey = waivekey.to_string_lossy().replace('\\', "/");
        f.repo.git(&["config", "jtac.waivekey", &waivekey]);
        f.repo
            .git(&["config", "user.email", &format!("{name}@example.com")]);
        let args = ["waive", "HEAD", "--reason", "presence fixture"];
        let (code, _, stderr) = jtac(&f.repo, &args, &env);
        assert_eq!(code, 0, "waive {name}: {stderr}");
    }
    agent.kill().unwrap();
    agent.wait().unwrap();
    let levers = Store::open(f.repo.path()).unwrap().levers().unwrap();
    let rows: Vec<Value> = (specs.iter())
        .map(|(name, _, _)| {
            let principal = format!("{name}@example.com");
            let lever = (levers.iter())
                .find(|l| matches!(&l.node.body, jtac_core::Body::Lever(b) if b.signer.principal == principal))
                .unwrap_or_else(|| panic!("no waiver by {principal}"));
            serde_json::json!({ "name": name, "lever": lever })
        })
        .collect();
    let out = serde_json::json!({ "commit": f.commit, "signers": signers, "rows": rows });
    let path = PathBuf::from(FIXTURE);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, serde_json::to_string_pretty(&out).unwrap() + "\n").unwrap();
}
