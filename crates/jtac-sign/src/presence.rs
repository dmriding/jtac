//! The user-presence flag in a hardware key's signature (DESIGN.md section 15.3, decision
//! 73). ssh-keygen verifies the signature and not the flags, so they are read here, from the
//! one armored block ssh-keygen read: it ignores what follows the END line, where a second
//! block could carry any flag, so a signature with anything there but a line break is unread.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use jtac_core::Presence;
use sha2::{Digest as _, Sha256};

use crate::fingerprint::is_token;

const BEGIN: &str = "-----BEGIN SSH SIGNATURE-----";
const END: &str = "\n-----END SSH SIGNATURE-----";
/// The signature types whose flags this gate reads (OpenSSH `PROTOCOL.u2f`).
const TYPES: [&[u8]; 2] = [
    b"sk-ssh-ed25519@openssh.com",
    b"sk-ecdsa-sha2-nistp256@openssh.com",
];
const USER_PRESENCE: u8 = 0x01;

/// `kind` is the key type ssh-keygen named for the signature it verified and `fingerprint`
/// that key's: what decides a token is ssh-keygen's word, never the waiver's.
pub(crate) fn presence(kind: Option<&str>, fingerprint: &str, sig: &str) -> Presence {
    match kind {
        Some(k) if !is_token(k) => Presence::NoToken,
        Some(_) => match flags(sig, fingerprint) {
            Some(f) if f & USER_PRESENCE != 0 => Presence::Touched,
            Some(_) => Presence::Untouched,
            None => Presence::Unread,
        },
        None => Presence::Unread,
    }
}

/// `sig` is a token's signature by the key `fingerprint` names and carries the flag: what a
/// reader prints as `touched`.
pub fn touched(sig: &str, fingerprint: &str) -> bool {
    flags(sig, fingerprint).is_some_and(|f| f & USER_PRESENCE != 0)
}

/// The flags of the one SSHSIG block in `sig` (OpenSSH `PROTOCOL.sshsig`), signed in one of
/// [`TYPES`] by the key `fingerprint` names. A certificate's blob is not its key's, so its
/// fingerprint never matches: unread.
fn flags(sig: &str, fingerprint: &str) -> Option<u8> {
    let blob = dearmor(sig)?;
    let mut r = Reader(&blob);
    r.take(6).filter(|magic| *magic == b"SSHSIG")?;
    r.u32().filter(|version| *version == 1)?;
    let key = r.string()?;
    for _namespace_reserved_hash in 0..3 {
        r.string()?;
    }
    let mut s = Reader(r.string()?);
    r.end()?;
    if format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(key))) != fingerprint {
        return None;
    }
    s.string().filter(|t| TYPES.contains(t))?;
    s.string()?;
    let flags = s.take(1)?[0];
    s.u32()?;
    s.end()?;
    Some(flags)
}

/// BEGIN at the start and its line break, then base64 broken only by line breaks up to the
/// first END line, as ssh-keygen finds it, and after that one line break or nothing.
fn dearmor(sig: &str) -> Option<Vec<u8>> {
    let rest = sig.strip_prefix(BEGIN)?;
    let rest = (rest.strip_prefix("\r\n")).or_else(|| rest.strip_prefix('\n'))?;
    let (body, tail) = rest.split_once(END)?;
    if !matches!(tail, "" | "\n" | "\r\n") {
        return None;
    }
    let b64: String = body.chars().filter(|c| !matches!(c, '\r' | '\n')).collect();
    STANDARD.decode(b64).ok()
}

/// SSH wire reads (RFC 4251): every read past the end is `None`.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4)?.try_into().ok().map(u32::from_be_bytes)
    }

    fn string(&mut self) -> Option<&'a [u8]> {
        let n = usize::try_from(self.u32()?).ok()?;
        self.take(n)
    }

    fn end(&self) -> Option<()> {
        self.0.is_empty().then_some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ED: &[u8] = b"sk-ssh-ed25519@openssh.com";

    fn string(out: &mut Vec<u8>, bytes: &[u8]) {
        out.extend(u32::try_from(bytes.len()).unwrap().to_be_bytes());
        out.extend(bytes);
    }

    fn key(kind: &[u8], seed: u8) -> Vec<u8> {
        let mut k = Vec::new();
        string(&mut k, kind);
        string(&mut k, &[seed; 32]);
        string(&mut k, b"ssh:");
        k
    }

    fn signature(kind: &[u8], flags: u8, extra: &[u8]) -> Vec<u8> {
        let mut s = Vec::new();
        string(&mut s, kind);
        string(&mut s, &[9; 64]);
        s.push(flags);
        s.extend(0x1234_5678_u32.to_be_bytes());
        s.extend(extra);
        s
    }

    fn sshsig(version: u32, key: &[u8], signature: &[u8], extra: &[u8]) -> Vec<u8> {
        let mut b = b"SSHSIG".to_vec();
        b.extend(version.to_be_bytes());
        string(&mut b, key);
        for field in [&b"jtac-lever-v1"[..], b"", b"sha512"] {
            string(&mut b, field);
        }
        string(&mut b, signature);
        b.extend(extra);
        b
    }

    fn armor(blob: &[u8], eol: &str) -> String {
        let b64 = STANDARD.encode(blob);
        let lines: Vec<&str> = (0..b64.len())
            .step_by(70)
            .map(|i| &b64[i..(i + 70).min(b64.len())])
            .collect();
        format!(
            "{BEGIN}{eol}{}{eol}-----END SSH SIGNATURE-----{eol}",
            lines.join(eol)
        )
    }

    fn fp(key: &[u8]) -> String {
        format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(key)))
    }

    fn block(flags: u8) -> String {
        armor(
            &sshsig(1, &key(ED, 1), &signature(ED, flags, b""), b""),
            "\n",
        )
    }

    #[test]
    fn the_flag_is_read_from_the_one_block_ssh_keygen_verified_and_any_doubt_is_unread() {
        let k = key(ED, 1);
        let ecdsa = b"sk-ecdsa-sha2-nistp256@openssh.com";
        let webauthn = b"webauthn-sk-ecdsa-sha2-nistp256@openssh.com";
        let sig = |s: &[u8]| armor(&sshsig(1, &k, s, b""), "\n");
        let mut cert = key(b"sk-ssh-ed25519-cert-v01@openssh.com", 1);
        cert.extend([0; 8]);
        use Presence::{NoToken, Touched, Unread, Untouched};
        let rows: Vec<(&str, &str, String, Presence)> = vec![
            ("touched", "ED25519-SK", block(0x01), Touched),
            ("untouched", "ED25519-SK", block(0x00), Untouched),
            (
                "presence and verification",
                "ED25519-SK",
                block(0x05),
                Touched,
            ),
            ("verification alone", "ED25519-SK", block(0x04), Untouched),
            (
                "ecdsa",
                "ECDSA-SK",
                sig(&signature(ecdsa, 0x01, b"")),
                Touched,
            ),
            (
                "webauthn",
                "ECDSA-SK",
                sig(&signature(webauthn, 0x01, b"")),
                Unread,
            ),
            ("ssh-keygen named no token", "ED25519", block(0x00), NoToken),
            (
                "a second block after",
                "ED25519-SK",
                block(0x00) + &block(0x01),
                Unread,
            ),
            ("text after", "ED25519-SK", block(0x01) + "x", Unread),
            (
                "text before",
                "ED25519-SK",
                format!(" {}", block(0x01)),
                Unread,
            ),
            (
                "crlf",
                "ED25519-SK",
                armor(&sshsig(1, &k, &signature(ED, 1, b""), b""), "\r\n"),
                Touched,
            ),
            (
                "no final break",
                "ED25519-SK",
                block(0x01).trim_end().to_owned(),
                Touched,
            ),
            (
                "a space in the base64",
                "ED25519-SK",
                block(0x01).replacen('\n', "\n ", 1),
                Unread,
            ),
            (
                "another key's",
                "ED25519-SK",
                armor(&sshsig(1, &key(ED, 2), &signature(ED, 1, b""), b""), "\n"),
                Unread,
            ),
            (
                "a certificate",
                "ED25519-SK-CERT",
                armor(&sshsig(1, &cert, &signature(ED, 1, b""), b""), "\n"),
                Unread,
            ),
            (
                "version 2",
                "ED25519-SK",
                armor(&sshsig(2, &k, &signature(ED, 1, b""), b""), "\n"),
                Unread,
            ),
            (
                "bytes after the signature",
                "ED25519-SK",
                sig(&signature(ED, 1, b"x")),
                Unread,
            ),
            (
                "bytes after the blob",
                "ED25519-SK",
                armor(&sshsig(1, &k, &signature(ED, 1, b""), b"x"), "\n"),
                Unread,
            ),
            (
                "no counter",
                "ED25519-SK",
                sig(&signature(ED, 1, b"")[..99]),
                Unread,
            ),
            (
                "not base64",
                "ED25519-SK",
                format!("{BEGIN}\n!!!!\n-----END SSH SIGNATURE-----\n"),
                Unread,
            ),
        ];
        let want_fp = fp(&k);
        for (name, kind, sig, want) in rows {
            assert_eq!(presence(Some(kind), &want_fp, &sig), want, "{name}");
        }
        assert_eq!(presence(None, &want_fp, &block(0x01)), Unread);
    }

    #[test]
    fn touched_is_the_flag_alone_and_false_for_a_key_that_is_not_a_tokens() {
        let k = key(ED, 1);
        assert!(touched(&block(0x01), &fp(&k)));
        assert!(!touched(&block(0x00), &fp(&k)));
        assert!(!touched(&block(0x01), &fp(&key(ED, 2))));
        let plain = key(b"ssh-ed25519", 1);
        let mut s = Vec::new();
        string(&mut s, b"ssh-ed25519");
        string(&mut s, &[9; 64]);
        assert!(!touched(
            &armor(&sshsig(1, &plain, &s, b""), "\n"),
            &fp(&plain)
        ));
    }
}
