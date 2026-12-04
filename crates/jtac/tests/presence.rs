//! The presence flag (DESIGN.md section 15.3, decision 73, M24): a waiver a hardware key
//! signed counts only with the user-presence flag in its signature, every reader gives the
//! one answer, and `touched` prints beside it. The signatures in `fixtures/presence.json`
//! were made once with OpenSSH's test authenticator by `fixtures/presence.sh`, so no test
//! needs a token.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use jtac_core::SignedLever;
use jtac_store::Store;
use jtac_testkit::Repo;
use serde_json::Value;

#[path = "support/presence.rs"]
mod support;

use support::{FIXTURE, fixed, keygen};

fn jtac(repo: &Repo, args: &[&str], env: &[(&str, &str)]) -> (i32, String, String) {
    let out = repo.command_with(env!("CARGO_BIN_EXE_jtac"), args, env);
    let stderr = String::from_utf8(out.stderr).unwrap();
    let code = out.status.code().unwrap_or(-1);
    assert!(code != 2, "{args:?}: {stderr}");
    (code, String::from_utf8(out.stdout).unwrap(), stderr)
}

fn json(repo: &Repo, args: &[&str]) -> (i32, Value) {
    let (code, stdout, _) = jtac(repo, args, &[]);
    (code, serde_json::from_str(&stdout).unwrap())
}

/// `touched`, `counted`, or the code a row was withheld with.
fn word(row: &Value) -> String {
    match (&row["counted"], &row["touched"]) {
        (Value::Bool(false), _) => row["withheld"]["code"].as_str().unwrap().to_owned(),
        (_, Value::Bool(true)) => "touched".to_owned(),
        _ => "counted".to_owned(),
    }
}

/// The one waiver row across a reader's counted and withheld lists, either absent when empty.
fn one(counted: &Value, withheld: &Value) -> String {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let rows: Vec<Value> = list(counted).into_iter().chain(list(withheld)).collect();
    assert_eq!(rows.len(), 1, "{counted} {withheld}");
    word(&rows[0])
}

/// The untouched signature with a second block after it: the same blob with the flag set,
/// which a reader of the last block would take for a touch.
fn second_block(sig: &str) -> String {
    let b64: String = (sig.lines()).filter(|l| !l.starts_with("-----")).collect();
    let mut blob = STANDARD.decode(b64).unwrap();
    let flags = blob.len() - 5;
    assert_eq!(blob[flags] & 1, 0, "the first block is the untouched one");
    blob[flags] |= 1;
    let b64 = STANDARD.encode(&blob);
    let lines: Vec<&str> = (0..b64.len())
        .step_by(70)
        .map(|i| &b64[i..(i + 70).min(b64.len())])
        .collect();
    format!(
        "{}\n-----BEGIN SSH SIGNATURE-----\n{}\n-----END SSH SIGNATURE-----\n",
        sig.trim_end(),
        lines.join("\n")
    )
}

#[test]
fn a_hardware_keys_waiver_gets_one_answer_at_check_status_ci_verify_and_audit() {
    let text = std::fs::read_to_string(FIXTURE).expect("run tests/fixtures/presence.sh");
    let fixture: Value = serde_json::from_str(&text).unwrap();
    let signers = fixture["signers"].as_str().unwrap();
    let lever = |name: &str| -> SignedLever {
        let row = (fixture["rows"].as_array().unwrap().iter())
            .find(|r| r["name"] == name)
            .unwrap_or_else(|| panic!("{name} is not in the fixture"));
        serde_json::from_value(row["lever"].clone()).unwrap()
    };
    let doubled = |name: &str| SignedLever {
        sig: second_block(&lever(name).sig),
        ..lever(name)
    };
    let rows = [
        ("ed25519-sk touched", lever("ed25519-sk-touched"), "touched"),
        (
            "ed25519-sk untouched",
            lever("ed25519-sk-untouched"),
            "no-presence",
        ),
        (
            "ed25519-sk second block",
            doubled("ed25519-sk-untouched"),
            "flags-unread",
        ),
        ("ecdsa-sk touched", lever("ecdsa-sk-touched"), "touched"),
        (
            "ecdsa-sk untouched",
            lever("ecdsa-sk-untouched"),
            "no-presence",
        ),
        (
            "ecdsa-sk second block",
            doubled("ecdsa-sk-untouched"),
            "flags-unread",
        ),
        ("ed25519 in software", lever("ed25519"), "counted"),
    ];
    for (name, lever, want) in rows {
        let f = fixed(signers);
        assert_eq!(f.commit, fixture["commit"], "the fixture commit moved");
        let dev = f.repo.path().join(".git").join("dev");
        keygen(&["-t", "ed25519", "-C", "dev@example.com"], &dev);
        let dev_path = dev.to_string_lossy().replace('\\', "/");
        f.repo.git(&["config", "jtac.signingkey", &dev_path]);
        f.repo.git(&["config", "user.email", "dev@example.com"]);
        let public = std::fs::read_to_string(dev.with_extension("pub")).unwrap();
        let public: Vec<&str> = public.split_whitespace().take(2).collect();
        let file = f.repo.path().join(".git").join("trust");
        let trust = format!("{signers}dev@example.com {}\n", public.join(" "));
        std::fs::write(&file, trust).unwrap();
        let file = file.to_string_lossy().replace('\\', "/");
        let store = Store::open(f.repo.path()).unwrap();
        store.put_lever(&lever.node, &lever.sig).unwrap();

        let (exit, v) = json(&f.repo, &["check", "--json"]);
        assert_eq!(
            one(&v["waivers"], &v["withheld_waivers"]),
            want,
            "{name} check: {v}"
        );
        assert_eq!(
            exit == 0,
            want == "touched" || want == "counted",
            "{name}: {v}"
        );
        let (_, out, _) = jtac(&f.repo, &["check"], &[]);
        assert_eq!(
            out.contains(" (touched)"),
            want == "touched",
            "{name}: {out}"
        );
        let (_, s) = json(&f.repo, &["status", "--json"]);
        assert_eq!(
            one(&s["waivers"], &s["withheld_waivers"]),
            want,
            "{name} status: {s}"
        );

        f.repo.git(&["remote", "set-head", "origin", "--delete"]);
        let (exit, _, err) = jtac(&f.repo, &["check"], &[]);
        assert_eq!(
            exit, 0,
            "{name}: with no trust in force the waiver applies: {err}"
        );
        f.repo.git(&["remote", "set-head", "origin", "main"]);
        let ci = ["ci", "--base", "main", "--signers", &file, "--json"];
        let (exit, c) = json(&f.repo, &ci);
        let got = one(&c["verdict"]["waivers"], &c["withheld_waivers"]);
        assert_eq!(got, want, "{name} ci: {c}");
        assert_eq!(
            exit == 0,
            want == "touched" || want == "counted",
            "{name}: {c}"
        );
        for reader in ["verify", "audit"] {
            let (_, v) = json(&f.repo, &[reader, &f.commit, "--signers", &file, "--json"]);
            let rows = v["waivers"].as_array().unwrap();
            assert_eq!(rows.len(), 1, "{name} {reader}: {v}");
            assert_eq!(word(&rows[0]), want, "{name} {reader}: {v}");
        }
    }
}
