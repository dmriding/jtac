//! Signing and verifying with throwaway ed25519 keys. No agent, no home directory, no
//! prompt: every failure here is milliseconds.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use jtac_core::{Presence, Signer, Ts};
use jtac_sign::{
    GitConfig, Identity, KeyRef, Namespace, Resolved, SignError, TRUST_CAP, Tool, Trust, Verified,
    confine, identity, resolve, sign, verify,
};
use jtac_testkit::{TOKEN, TOKEN_PUB};

/// A trust-file row: principal, key name, options.
type Line<'a> = (&'a str, &'a str, &'a str);

const MSG: &[u8] = br#"{"a":1}"#;
const AT: &str = "2026-10-10T18:30:00Z";

struct Keys {
    dir: tempfile::TempDir,
}

impl Keys {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for (name, passphrase) in [("key", ""), ("other", ""), ("locked", "secret")] {
            let out = Command::new("ssh-keygen")
                .args([
                    "-q",
                    "-t",
                    "ed25519",
                    "-C",
                    "dev@example.com",
                    "-N",
                    passphrase,
                    "-f",
                ])
                .arg(dir.path().join(name))
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let keygen = |args: &[&str]| {
            let out = Command::new("ssh-keygen").args(args).output().unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        let ca = dir.path().join("ca").to_string_lossy().into_owned();
        let key = dir.path().join("key.pub").to_string_lossy().into_owned();
        keygen(&["-q", "-t", "ed25519", "-C", "ca", "-N", "", "-f", &ca]);
        keygen(&["-q", "-s", &ca, "-I", "dev", "-n", "dev@example.com", &key]);
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn pub_line(&self, name: &str) -> String {
        let text = std::fs::read_to_string(self.path(&format!("{name}.pub"))).unwrap();
        let mut fields = text.split_whitespace();
        format!("{} {}", fields.next().unwrap(), fields.next().unwrap())
    }

    fn id(&self, key: KeyRef) -> Identity {
        let r = resolve(&GitConfig {
            jtac_signingkey: Some(match &key {
                KeyRef::File(p) => p.to_string_lossy().into_owned(),
                KeyRef::Literal(l) => format!("key::{l}"),
            }),
            user_email: Some("dev@example.com".into()),
            ..GitConfig::default()
        })
        .unwrap();
        assert_eq!(r.key, key);
        identity(r).unwrap()
    }

    /// An allowed-signers file, one line per row.
    fn trust(&self, rows: &[Line]) -> PathBuf {
        let text: String = rows
            .iter()
            .map(|(principal, name, options)| {
                let opts = if options.is_empty() {
                    String::new()
                } else {
                    format!("{options} ")
                };
                format!("{principal} {opts}{}\n", self.pub_line(name))
            })
            .collect();
        let path = self.path("signers");
        std::fs::write(&path, text).unwrap();
        path
    }
}

fn at() -> Ts {
    AT.parse().unwrap()
}

fn check(id: &Identity, trust: Option<&Path>, ns: Namespace, msg: &[u8], sig: &str) -> Verified {
    let trust = trust.map_or(Trust::None, Trust::File);
    verify(&id.tool, trust, &id.signer, ns, at(), msg, sig).unwrap()
}

fn invalid(v: &Verified) -> &str {
    match v {
        Verified::Invalid { what } => what,
        other => panic!("{other:?}"),
    }
}

fn unknown(v: &Verified) -> &str {
    match v {
        Verified::Unknown { why, .. } => why,
        other => panic!("{other:?}"),
    }
}

fn kind(v: &Verified) -> &'static str {
    match v {
        Verified::Trusted { .. } => "trusted",
        Verified::Unknown { .. } => "unknown",
        Verified::Invalid { .. } => "invalid",
    }
}

#[test]
fn a_signed_root_verifies_as_trusted_when_the_trust_file_names_the_key() {
    let k = Keys::new();
    let id = k.id(KeyRef::File(k.path("key")));
    assert_eq!(id.signer.principal, "dev@example.com");
    assert!(
        id.signer.fingerprint.starts_with("SHA256:"),
        "{}",
        id.signer.fingerprint
    );
    let sig = sign(&id, Namespace::Root, MSG).unwrap();
    assert!(sig.starts_with("-----BEGIN SSH SIGNATURE-----\n"), "{sig}");
    assert!(sig.ends_with("-----END SSH SIGNATURE-----\n"), "{sig}");
    let trust = k.trust(&[
        ("other@example.com", "other", ""),
        ("dev@example.com", "key", ""),
    ]);
    assert_eq!(
        check(&id, Some(&trust), Namespace::Root, MSG, &sig),
        Verified::Trusted {
            presence: Presence::NoToken,
        }
    );
}

#[test]
fn a_rewritten_body_and_a_wrong_namespace_both_fail_with_or_without_a_trust_file() {
    let k = Keys::new();
    let id = k.id(KeyRef::File(k.path("key")));
    let trust = k.trust(&[("dev@example.com", "key", "")]);
    let sig = sign(&id, Namespace::Root, MSG).unwrap();
    let other = br#"{"a":2}"#;
    for trust in [Some(trust.as_path()), None] {
        let body = check(&id, trust, Namespace::Root, other, &sig);
        assert!(invalid(&body).contains("incorrect signature"), "{body:?}");
        let ns = check(&id, trust, Namespace::Lever, MSG, &sig);
        assert!(invalid(&ns).contains("namespace"), "{ns:?}");
    }
    let lever = sign(&id, Namespace::Lever, MSG).unwrap();
    assert_eq!(
        check(&id, Some(&trust), Namespace::Lever, MSG, &lever),
        Verified::Trusted {
            presence: Presence::NoToken,
        }
    );
    assert_eq!(
        unknown(&check(&id, None, Namespace::Lever, MSG, &lever)),
        "no trust file"
    );
}

#[test]
fn a_valid_signature_from_a_key_the_trust_file_does_not_name_is_unknown() {
    let k = Keys::new();
    let id = k.id(KeyRef::File(k.path("key")));
    let sig = sign(&id, Namespace::Root, MSG).unwrap();
    let rows: [(&str, &[Line]); 3] = [
        ("empty", &[]),
        ("another key", &[("dev@example.com", "other", "")]),
        ("another principal", &[("other@example.com", "key", "")]),
    ];
    for (why, lines) in rows {
        let trust = k.trust(lines);
        let got = check(&id, Some(&trust), Namespace::Root, MSG, &sig);
        assert!(!unknown(&got).is_empty(), "{why}: {got:?}");
    }
}

/// Why a waiver's signer was refused is ssh-keygen's answer on the same file with every
/// `namespaces` option taken off: patterns, negation, principals and validity are read by
/// ssh-keygen, never by jtac.
#[test]
fn a_signer_is_confined_only_where_ssh_keygen_trusts_it_once_namespaces_is_gone() {
    let k = Keys::new();
    let id = k.id(KeyRef::File(k.path("key")));
    let sig = sign(&id, Namespace::Lever, MSG).unwrap();
    let dev = "dev@example.com";
    let other = "other@example.com";
    let rows: [(&str, Line, bool); 7] = [
        (
            "root only",
            (dev, "key", r#"namespaces="jtac-root-v1""#),
            true,
        ),
        (
            "negated",
            (dev, "key", r#"namespaces="jtac-*,!jtac-lever-v1""#),
            true,
        ),
        (
            "pattern, another principal",
            (other, "key", r#"namespaces="jtac-*""#),
            false,
        ),
        (
            "root only, another principal",
            (other, "key", r#"namespaces="jtac-root-v1""#),
            false,
        ),
        (
            "root only, expired",
            (
                dev,
                "key",
                r#"valid-before="20200101",namespaces="jtac-root-v1""#,
            ),
            false,
        ),
        (
            "another key",
            (dev, "other", r#"namespaces="jtac-root-v1""#),
            false,
        ),
        (
            "lever named past an escaped quote, expired",
            (
                dev,
                "key",
                r#"namespaces="jtac-lever-v1,a\"b",valid-before="20200101""#,
            ),
            false,
        ),
    ];
    for (name, line, want) in rows {
        let trust = k.trust(&[line]);
        match check(&id, Some(&trust), Namespace::Lever, MSG, &sig) {
            Verified::Unknown { confined, .. } => assert_eq!(confined, want, "{name}"),
            other => panic!("{name}: {other:?}"),
        }
    }
    let plain = k.trust(&[(dev, "key", "")]);
    let got = check(&id, Some(&plain), Namespace::Lever, MSG, &sig);
    assert_eq!(kind(&got), "trusted");
}

/// Times in the trust file carry no zone; the tool runs in UTC so a verifier in any zone
/// agrees.
#[test]
fn a_key_retired_in_the_trust_file_is_judged_at_the_root_ts_in_utc() {
    let k = Keys::new();
    let id = k.id(KeyRef::File(k.path("key")));
    let sig = sign(&id, Namespace::Root, MSG).unwrap();
    let rows = [
        ("valid-before=\"20270101\"", "trusted"),
        ("valid-before=\"20260101\"", "unknown"),
        ("valid-before=\"20261010180000\"", "unknown"),
        ("valid-before=\"20261010190000\"", "trusted"),
        ("valid-after=\"20261010183000\"", "trusted"),
        ("valid-after=\"20261010183001\"", "unknown"),
        ("valid-after=\"20261010183001Z\"", "unknown"),
        ("namespaces=\"jtac-root-v1\"", "trusted"),
        ("namespaces=\"jtac-lever-v1\"", "unknown"),
    ];
    for (options, want) in rows {
        let trust = k.trust(&[("dev@example.com", "key", options)]);
        let got = check(&id, Some(&trust), Namespace::Root, MSG, &sig);
        assert_eq!(kind(&got), want, "{options}: {got:?}");
    }
}

/// A root with `from` is trusted under a line whose `namespaces` option names the CI
/// namespace, whatever ssh-keygen would make of a line with no option (DESIGN.md section 15).
#[test]
fn a_ci_root_is_trusted_only_under_a_line_that_names_its_namespace() {
    let k = Keys::new();
    let id = k.id(KeyRef::File(k.path("key")));
    let sig = sign(&id, Namespace::CiRoot, MSG).unwrap();
    let rows = [
        ("namespaces=\"jtac-ci-root-v1,jtac-release-v1\"", "trusted"),
        ("namespaces=\"jtac-ci-root-v1\"", "trusted"),
        ("", "unknown"),
        ("namespaces=\"jtac-root-v1,jtac-lever-v1\"", "unknown"),
        (
            "valid-before=\"20260101\",namespaces=\"jtac-ci-root-v1\"",
            "unknown",
        ),
    ];
    for (options, want) in rows {
        let trust = k.trust(&[("dev@example.com", "key", options)]);
        let got = check(&id, Some(&trust), Namespace::CiRoot, MSG, &sig);
        assert_eq!(kind(&got), want, "{options}: {got:?}");
        if want == "unknown" {
            assert!(
                unknown(&got).contains("names jtac-ci-root-v1"),
                "{options}: {got:?}"
            );
        }
    }
    let trust = k.trust(&[("dev@example.com", "key", "")]);
    let got = check(&id, Some(&trust), Namespace::Root, MSG, &sig);
    assert!(invalid(&got).contains("namespace"), "{got:?}");
    let ordinary = sign(&id, Namespace::Root, MSG).unwrap();
    let trust = k.trust(&[("dev@example.com", "key", "namespaces=\"jtac-ci-root-v1\"")]);
    let got = check(&id, Some(&trust), Namespace::CiRoot, MSG, &ordinary);
    assert!(invalid(&got).contains("namespace"), "{got:?}");
}

/// The confinement table, each prefix before the dev key: `true` is a line that confines the
/// key to the CI namespace, and ssh-keygen must agree, trusting the key in that namespace and
/// in no other; `false` is one `confine` drops. Rows after the blank one are the spellings the
/// red team found that ssh-keygen reads as a plain principals field, or rejects.
#[test]
fn only_a_line_whose_namespaces_option_names_the_namespace_survives() {
    let k = Keys::new();
    let id = k.id(KeyRef::File(k.path("key")));
    let ci_sig = sign(&id, Namespace::CiRoot, MSG).unwrap();
    let lever_sig = sign(&id, Namespace::Lever, MSG).unwrap();
    let rows: [(&str, bool); 24] = [
        (
            "dev@example.com namespaces=\"jtac-ci-root-v1,jtac-release-v1\" ",
            true,
        ),
        (
            "dev@example.com namespaces=\"jtac-release-v1,jtac-ci-root-v1\" ",
            true,
        ),
        ("dev@example.com namespaces=\"jtac-ci-root-v1\" ", true),
        ("dev@example.com\tnamespaces=\"jtac-ci-root-v1\"\t", true),
        ("  dev@example.com namespaces=\"jtac-ci-root-v1\" ", true),
        ("dev@example.com NAMESPACES=\"jtac-ci-root-v1\" ", true),
        ("\"dev@example.com\" namespaces=\"jtac-ci-root-v1\" ", true),
        (
            "dev@example.com valid-after=\"20260101\",namespaces=\"jtac-ci-root-v1\",valid-before=\"20270101\" ",
            true,
        ),
        ("dev@example.com ", false),
        (
            "dev@example.com namespaces=\"jtac-root-v1,jtac-lever-v1\" ",
            false,
        ),
        ("dev@example.com namespaces=\"jtac-ci-root-v1x\" ", false),
        ("dev@example.com namespaces=\"*\" ", false),
        ("dev@example.com valid-before=\"20270101\" ", false),
        ("# namespaces=\"jtac-ci-root-v1\" ", false),
        ("", false),
        ("\"dev@example.com, namespaces=jtac-ci-root-v1,x\" ", false),
        (
            "dev@example.com,\u{0c}namespaces=\"jtac-ci-root-v1\" ",
            false,
        ),
        (
            "dev@example.com,\u{0b}namespaces=\"jtac-ci-root-v1\" ",
            false,
        ),
        (
            "dev@example.com,\u{a0}namespaces=\"jtac-ci-root-v1\" ",
            false,
        ),
        (
            "dev@example.com,x\"y namespaces=\"jtac-ci-root-v1\" ",
            false,
        ),
        ("dev@example.com namespaces=jtac-ci-root-v1 ", false),
        (
            "dev@example.com namespaces=\"jtac-ci-root-v1\",namespaces=\"x\" ",
            false,
        ),
        ("\rdev@example.com,namespaces=\"jtac-ci-root-v1\" ", false),
        (
            " \r\rdev@example.com,namespaces=\"jtac-ci-root-v1\" ",
            false,
        ),
    ];
    for (prefix, want) in rows {
        let line = format!("{prefix}{}\n", k.pub_line("key"));
        let kept = confine(line.as_bytes(), "jtac-ci-root-v1");
        assert_eq!(!kept.is_empty(), want, "{line:?}");
        let path = k.path("row");
        std::fs::write(&path, &line).unwrap();
        let in_lever = check(&id, Some(&path), Namespace::Lever, MSG, &lever_sig);
        if want {
            assert_eq!(kept, line.as_bytes(), "{line:?}");
            let in_ci = check(&id, Some(&path), Namespace::CiRoot, MSG, &ci_sig);
            assert_eq!(kind(&in_ci), "trusted", "{line:?}: {in_ci:?}");
            assert_eq!(kind(&in_lever), "unknown", "{line:?}: {in_lever:?}");
        } else {
            let in_ci = check(&id, Some(&path), Namespace::CiRoot, MSG, &ci_sig);
            assert_eq!(kind(&in_ci), "unknown", "{line:?}: {in_ci:?}");
        }
    }
}

#[test]
fn a_signer_whose_fingerprint_is_not_the_signing_key_is_invalid() {
    let k = Keys::new();
    let id = k.id(KeyRef::File(k.path("key")));
    let other = k.id(KeyRef::File(k.path("other")));
    let trust = k.trust(&[
        ("dev@example.com", "key", ""),
        ("dev@example.com", "other", ""),
    ]);
    let sig = sign(&id, Namespace::Root, MSG).unwrap();
    let claimed = Signer {
        principal: "dev@example.com".into(),
        fingerprint: other.signer.fingerprint.clone(),
    };
    let got = verify(
        &id.tool,
        Trust::File(&trust),
        &claimed,
        Namespace::Root,
        at(),
        MSG,
        &sig,
    )
    .unwrap();
    assert_eq!(
        invalid(&got),
        format!("signed by another key, {}", id.signer.fingerprint)
    );
}

#[test]
fn garbage_is_invalid_not_an_error() {
    let k = Keys::new();
    let id = k.id(KeyRef::File(k.path("key")));
    let got = check(&id, None, Namespace::Root, MSG, "not a signature");
    assert!(invalid(&got).contains("signature"), "{got:?}");
}

#[test]
fn a_named_trust_file_that_is_missing_a_link_a_directory_or_huge_is_an_error() {
    let k = Keys::new();
    let id = k.id(KeyRef::File(k.path("key")));
    let sig = sign(&id, Namespace::Root, MSG).unwrap();
    let trust = k.trust(&[("dev@example.com", "key", "")]);
    let big = k.path("big");
    std::fs::write(&big, vec![b'\n'; usize::try_from(TRUST_CAP).unwrap() + 1]).unwrap();
    let missing = k.path("no-such-signers");
    let err = verify(
        &id.tool,
        Trust::File(&missing),
        &id.signer,
        Namespace::Root,
        at(),
        MSG,
        &sig,
    )
    .unwrap_err();
    assert!(
        matches!(&err, SignError::Io { path, source } if *path == missing && source.kind() == std::io::ErrorKind::NotFound),
        "{err}"
    );
    let dir = k.dir.path().to_path_buf();
    let err = verify(
        &id.tool,
        Trust::File(&dir),
        &id.signer,
        Namespace::Root,
        at(),
        MSG,
        &sig,
    )
    .unwrap_err();
    let refused_as_directory = match &err {
        SignError::Trust { what, .. } => *what == "not a plain file",
        SignError::Io { source, .. } => source.kind() == std::io::ErrorKind::PermissionDenied,
        _ => false,
    };
    assert!(refused_as_directory, "{err}");
    #[cfg(unix)]
    let unix_rows = {
        let link = k.path("link");
        std::os::unix::fs::symlink(&trust, &link).unwrap();
        let fifo = k.path("fifo");
        assert!(
            Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success()
        );
        vec![(link, "not a plain file"), (fifo, "not a plain file")]
    };
    #[cfg(not(unix))]
    let unix_rows = Vec::new();
    let rows = [(big, "larger than the trust file cap")]
        .into_iter()
        .chain(unix_rows);
    let started = Instant::now();
    for (path, want) in rows {
        let err = verify(
            &id.tool,
            Trust::File(&path),
            &id.signer,
            Namespace::Root,
            at(),
            MSG,
            &sig,
        )
        .unwrap_err();
        assert!(err.to_string().contains(want), "{}: {err}", path.display());
        assert!(
            matches!(err, SignError::Io { .. } | SignError::Trust { .. }),
            "{err}"
        );
    }
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(
        check(&id, Some(&trust), Namespace::Root, MSG, &sig),
        Verified::Trusted {
            presence: Presence::NoToken,
        }
    );
}

/// With no terminal and no `-P`, ssh-keygen reads the passphrase from stdin: the first line
/// of the message. The guard is a message that starts with the right one.
#[test]
fn a_locked_key_never_takes_its_passphrase_from_the_message() {
    let k = Keys::new();
    let id = k.id(KeyRef::File(k.path("locked")));
    let started = Instant::now();
    for msg in [MSG, b"secret\n{\"a\":1}"] {
        let err = sign(&id, Namespace::Root, msg).unwrap_err();
        assert!(
            matches!(&err, SignError::Failed { stderr, .. } if stderr.contains("passphrase")),
            "{err}"
        );
    }
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn a_public_key_file_signs_with_the_private_key_beside_it() {
    let k = Keys::new();
    let id = k.id(KeyRef::File(k.path("key.pub")));
    let by_private = k.id(KeyRef::File(k.path("key")));
    assert_eq!(id.signer, by_private.signer);
    let sig = sign(&id, Namespace::Root, MSG).unwrap();
    let trust = k.trust(&[("dev@example.com", "key", "")]);
    assert_eq!(
        check(&id, Some(&trust), Namespace::Root, MSG, &sig),
        Verified::Trusted {
            presence: Presence::NoToken,
        }
    );
}

#[test]
fn a_literal_key_in_either_git_spelling_not_in_the_agent_fails_at_once() {
    let k = Keys::new();
    let id = k.id(KeyRef::Literal(k.pub_line("key")));
    let by_file = k.id(KeyRef::File(k.path("key")));
    assert_eq!(id.signer, by_file.signer);
    let bare = resolve(&GitConfig {
        jtac_signingkey: Some(k.pub_line("key")),
        user_email: Some("dev@example.com".into()),
        ..GitConfig::default()
    })
    .unwrap();
    assert_eq!(bare.key, id.key);
    let started = Instant::now();
    let err = sign(&id, Namespace::Root, MSG).unwrap_err();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert!(matches!(err, SignError::Failed { .. }), "{err}");
}

#[test]
fn a_signature_from_a_key_other_than_the_identity_claims_is_refused() {
    let k = Keys::new();
    let mut id = k.id(KeyRef::File(k.path("key")));
    let other = k.id(KeyRef::File(k.path("other")));
    id.signer.fingerprint = other.signer.fingerprint.clone();
    let err = sign(&id, Namespace::Root, MSG).unwrap_err();
    assert!(
        matches!(&err, SignError::KeyMismatch { expected, found } if *expected == other.signer.fingerprint && *found != *expected),
        "{err}"
    );
    std::fs::copy(k.path("other.pub"), k.path("key.pub")).unwrap();
    let disagreeing = k.id(KeyRef::File(k.path("key")));
    let err = sign(&disagreeing, Namespace::Root, MSG).unwrap_err();
    assert!(
        matches!(&err, SignError::Failed { stderr, .. } if stderr.contains("match")),
        "{err}"
    );
}

#[test]
fn the_fingerprint_is_the_same_for_a_private_public_or_certificate_key() {
    let k = Keys::new();
    let by_private = k.id(KeyRef::File(k.path("key")));
    std::fs::remove_file(k.path("key.pub")).unwrap();
    let no_pub = k.id(KeyRef::File(k.path("key")));
    let cert = k.id(KeyRef::File(k.path("key-cert.pub")));
    let locked = k.id(KeyRef::File(k.path("locked")));
    assert_eq!(no_pub.signer, by_private.signer);
    assert_eq!(cert.signer, by_private.signer);
    assert_ne!(locked.signer, by_private.signer);
    let resolved = |key: KeyRef| Resolved {
        key,
        principal: "dev@example.com".into(),
        program: PathBuf::from("ssh-keygen"),
        from: "jtac.waivekey",
    };
    let err = identity(resolved(KeyRef::File(k.path("absent")))).unwrap_err();
    assert!(
        matches!(&err, SignError::Key { path, .. } if *path == k.path("absent")),
        "{err}"
    );
    let err = identity(resolved(KeyRef::Literal("ssh-ed25519 !!!".into()))).unwrap_err();
    assert!(
        matches!(&err, SignError::Key { path, .. } if path.ends_with("jtac.waivekey")),
        "{err}"
    );
}

/// ssh-keygen loads the file beside a `.pub` path when the agent lacks the key, which for a
/// hardware key is its handle: a touch asked on the stderr jtac captures. The agent-only copy
/// is a `key::` line, which `a_literal_key_in_either_git_spelling_not_in_the_agent_fails_at_once`
/// holds to the agent.
#[test]
fn a_hardware_key_signs_through_the_agent_alone_whatever_file_names_it() {
    let k = Keys::new();
    std::fs::write(k.path("token"), TOKEN).unwrap();
    std::fs::write(
        k.path("token.pub"),
        format!("{TOKEN_PUB} dev@example.com\n"),
    )
    .unwrap();
    std::fs::write(k.path("noted.pub"), format!("# my token\n{TOKEN_PUB}\n")).unwrap();
    let handle = k.id(KeyRef::File(k.path("token")));
    assert!(handle.hardware);
    assert_eq!(handle.agent_only().unwrap(), None);
    for name in ["token.pub", "noted.pub"] {
        let named = k.id(KeyRef::File(k.path(name)));
        assert!(named.hardware, "{name}");
        let agent = named.agent_only().unwrap().unwrap();
        assert!(
            matches!(&agent.key, KeyRef::Literal(t) if t.contains(TOKEN_PUB)),
            "{name}"
        );
        assert_eq!(agent.signer, handle.signer, "{name}");
        let started = Instant::now();
        assert!(sign(&agent, Namespace::Lever, MSG).is_err(), "{name}");
        assert!(started.elapsed() < Duration::from_secs(5), "{name}");
    }
    let literal = k.id(KeyRef::Literal(TOKEN_PUB.into()));
    assert_eq!(literal.agent_only().unwrap(), Some(literal.clone()));
    assert!(!k.id(KeyRef::File(k.path("key"))).hardware);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let private = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(k.path("token"), private).unwrap();
        let out = Command::new("ssh-keygen")
            .args(["-Y", "sign", "-P", "", "-n", "jtac-lever-v1", "-f"])
            .arg(k.path("token.pub"))
            .arg(k.path("token.pub"))
            .env_remove("SSH_AUTH_SOCK")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("presence"),
            "the handle was not reached: {stderr}"
        );
    }
}

#[test]
fn a_certificate_signs_and_is_trusted_through_its_authority_only() {
    let k = Keys::new();
    let cert = k.id(KeyRef::File(k.path("key-cert.pub")));
    let sig = sign(&cert, Namespace::Root, MSG).unwrap();
    let plain = k.trust(&[("dev@example.com", "key", "")]);
    assert_eq!(
        kind(&check(&cert, Some(&plain), Namespace::Root, MSG, &sig)),
        "unknown"
    );
    let authority = k.trust(&[("dev@example.com", "ca", "cert-authority")]);
    assert_eq!(
        check(&cert, Some(&authority), Namespace::Root, MSG, &sig),
        Verified::Trusted {
            presence: Presence::NoToken,
        }
    );
    let key = k.id(KeyRef::File(k.path("key")));
    let plain_sig = sign(&key, Namespace::Root, MSG).unwrap();
    assert_eq!(
        kind(&check(
            &key,
            Some(&authority),
            Namespace::Root,
            MSG,
            &plain_sig
        )),
        "unknown"
    );
}

#[test]
fn a_missing_ssh_keygen_is_a_spawn_error_for_both_operations() {
    let k = Keys::new();
    let mut id = k.id(KeyRef::File(k.path("key")));
    let sig = sign(&id, Namespace::Root, MSG).unwrap();
    id.tool = Tool::new("jtac-no-such-tool-7f3a");
    assert!(matches!(
        sign(&id, Namespace::Root, MSG).unwrap_err(),
        SignError::Spawn { .. }
    ));
    let err = verify(
        &id.tool,
        Trust::None,
        &id.signer,
        Namespace::Root,
        at(),
        MSG,
        &sig,
    )
    .unwrap_err();
    assert!(matches!(err, SignError::Spawn { .. }), "{err}");
}
