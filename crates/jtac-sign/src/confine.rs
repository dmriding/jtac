//! The allowed-signers lines a CI root may be trusted under (DESIGN.md section 15, Identity):
//! those whose `namespaces` option names the namespace in so many words. ssh-keygen reads a
//! line with no option as every namespace, so jtac reads the option itself before ssh-keygen
//! sees the file; a developer's line, which names none, is not in what it sees. A line is
//! read as ssh-keygen reads it, so no spelling means one thing here and another there.

use crate::Namespace;
use crate::fingerprint::of_key;

/// `trust` reduced to the lines whose `namespaces` option names `ns`, bytes unchanged.
pub fn confine(trust: &[u8], ns: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for line in trust.split(|b| *b == b'\n') {
        if names(&String::from_utf8_lossy(line), ns) {
            out.extend_from_slice(line);
            out.push(b'\n');
        }
    }
    out
}

/// ssh-keygen's field separators; no other whitespace counts.
const SPACE: [char; 4] = [' ', '\t', '\r', '\n'];

/// One line is `principals [options] key-type key [comment]`. The principals field ends at
/// the first separator or at a double quote, which runs to its match and ends the field; the
/// options token ends at a space or tab outside quotes, `\"` the one escape; a `namespaces`
/// value is double-quoted and comma separated, given once. A line ssh-keygen would reject
/// is not kept; the rows ssh-keygen and this must agree on are in
/// `only_a_line_whose_namespaces_option_names_the_namespace_survives`, which runs them
/// through ssh-keygen too.
fn names(line: &str, ns: &str) -> bool {
    let line = line.trim_start_matches(SPACE);
    if line.is_empty() || line.starts_with('#') {
        return false;
    }
    let Some(options) = past_principals(line).and_then(options_token) else {
        return false;
    };
    !is_key_type(options) && matches!(namespaces(options), Named::List(l) if listed(l, ns))
}

/// Whether `trust` holds the key `fingerprint` names on lines none of which lets it sign in
/// `ns` (DESIGN.md section 15.3): what tells a key the file confines from one it does not
/// name. ssh-keygen decides whether a signature is trusted; this only says why it was not.
/// A line with no option lets a key sign in every namespace `confine` does not guard
/// (`a_key_is_confined_only_where_every_line_for_it_names_other_namespaces`).
pub fn confined(trust: &[u8], fingerprint: &str, ns: Namespace) -> bool {
    let mut held = false;
    for line in trust.split(|b| *b == b'\n') {
        let line = String::from_utf8_lossy(line);
        let Some((options, key)) = key_line(&line) else {
            continue;
        };
        if of_key(key).as_deref() != Some(fingerprint) {
            continue;
        }
        let lets = match options.map_or(Named::None, namespaces) {
            Named::None => ns.confined().is_none(),
            Named::List(list) => listed(list, ns.as_str()),
            Named::Bad => false,
        };
        if lets {
            return false;
        }
        held = true;
    }
    held
}

/// A line's options token, when it has one, and its base64 key; `None` for a comment, a
/// blank line, or one with no key.
fn key_line(line: &str) -> Option<(Option<&str>, &str)> {
    let line = line.trim_start_matches(SPACE);
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let rest = past_principals(line)?;
    let first = options_token(rest)?;
    let (options, rest) = match is_key_type(first) {
        true => (None, rest),
        false => (Some(first), &rest[first.len()..]),
    };
    let key = rest.split(SPACE).filter(|f| !f.is_empty()).nth(1)?;
    Some((options, key))
}

/// What an options token says of `namespaces`.
enum Named<'a> {
    /// No such option.
    None,
    /// The quoted, comma-separated list.
    List(&'a str),
    /// Given twice or unquoted, which ssh-keygen rejects.
    Bad,
}

fn namespaces(options: &str) -> Named<'_> {
    let mut found = None;
    for opt in split_outside_quotes(options, ',') {
        let Some((name, value)) = opt.split_once('=') else {
            continue;
        };
        if !name.eq_ignore_ascii_case("namespaces") {
            continue;
        }
        if found.is_some() {
            return Named::Bad;
        }
        found = Some(value);
    }
    match found.map(|v| v.strip_prefix('"').and_then(|v| v.split_once('"'))) {
        None => Named::None,
        Some(Some((list, _))) => Named::List(list),
        Some(None) => Named::Bad,
    }
}

fn listed(list: &str, ns: &str) -> bool {
    list.split(',').any(|named| named == ns)
}

/// What follows the principals field; `None` for a line with nothing after it or an unmatched
/// quote, which ssh-keygen rejects.
fn past_principals(line: &str) -> Option<&str> {
    let end = line.find(|c| SPACE.contains(&c) || c == '"')?;
    let rest = match line[end..].strip_prefix('"') {
        Some(quoted) => &quoted[quoted.find('"')? + 1..],
        None => &line[end..],
    };
    Some(rest.trim_start_matches(SPACE))
}

/// The options token, `None` when a quote is left open.
fn options_token(rest: &str) -> Option<&str> {
    let mut quoted = false;
    let mut skip = false;
    for (i, c) in rest.char_indices() {
        match c {
            _ if skip => skip = false,
            '\\' if rest[i + 1..].starts_with('"') => skip = true,
            '"' => quoted = !quoted,
            ' ' | '\t' if !quoted => return Some(&rest[..i]),
            _ => {}
        }
    }
    (!quoted).then_some(rest)
}

fn split_outside_quotes(s: &str, sep: char) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    s.split(move |c: char| {
        if c == '"' {
            quoted = !quoted;
        }
        c == sep && !quoted
    })
}

fn is_key_type(token: &str) -> bool {
    ["ssh-", "ecdsa-sha2-", "sk-"]
        .iter()
        .any(|prefix| token.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExample comment";

    #[test]
    fn confine_keeps_the_matching_lines_byte_for_byte_and_drops_the_rest() {
        let trust = format!(
            "# comment\ndev@example.com {KEY}\n\nci@example.com namespaces=\"jtac-ci-root-v1\" {KEY}\r\n"
        );
        let got = confine(trust.as_bytes(), "jtac-ci-root-v1");
        assert_eq!(
            String::from_utf8(got).unwrap(),
            format!("ci@example.com namespaces=\"jtac-ci-root-v1\" {KEY}\r\n")
        );
        assert!(confine(b"dev@example.com ssh-ed25519 AAAA\n", "jtac-ci-root-v1").is_empty());
    }

    /// A public key made once for this table, and the fingerprint ssh-keygen printed for it.
    const BLOB: &str = "AAAAC3NzaC1lZDI1NTE5AAAAICY4X2GpUmjif0lWHDxjuU0T2mxHpactTWskXTnJCR/s";
    const FP: &str = "SHA256:gs/N6zyKqpPPZszLv9ptIA0mMbVSUHRFLRd9sENyYpQ";

    /// A key is confined only where the file holds it and every line for it names other
    /// namespaces; a line with no option lets it sign where `confine` does not guard, and
    /// any other key, a comment or a line with no key changes nothing.
    #[test]
    fn a_key_is_confined_only_where_every_line_for_it_names_other_namespaces() {
        let other = KEY.replace("ssh-ed25519 ", "");
        let rows: [(&str, String, Namespace, bool); 11] = [
            ("no line", String::new(), Namespace::Lever, false),
            (
                "plain line",
                format!("d ssh-ed25519 {BLOB}"),
                Namespace::Lever,
                false,
            ),
            (
                "root only",
                format!("d namespaces=\"jtac-root-v1\" ssh-ed25519 {BLOB}"),
                Namespace::Lever,
                true,
            ),
            (
                "names it",
                format!("d namespaces=\"jtac-root-v1,jtac-lever-v1\" ssh-ed25519 {BLOB} c"),
                Namespace::Lever,
                false,
            ),
            (
                "a second line names it",
                format!(
                    "d namespaces=\"jtac-root-v1\" ssh-ed25519 {BLOB}\ne namespaces=\"jtac-lever-v1\" ssh-ed25519 {BLOB}"
                ),
                Namespace::Lever,
                false,
            ),
            (
                "a plain second line",
                format!("d namespaces=\"jtac-root-v1\" ssh-ed25519 {BLOB}\ne ssh-ed25519 {BLOB}"),
                Namespace::Lever,
                false,
            ),
            (
                "another key confined",
                format!("d namespaces=\"jtac-root-v1\" ssh-ed25519 {other}"),
                Namespace::Lever,
                false,
            ),
            (
                "a plain line, a guarded namespace",
                format!("d ssh-ed25519 {BLOB}"),
                Namespace::CiRoot,
                true,
            ),
            (
                "given twice",
                format!("d namespaces=\"jtac-lever-v1\",namespaces=\"x\" ssh-ed25519 {BLOB}"),
                Namespace::Lever,
                true,
            ),
            (
                "commented out",
                format!("# d ssh-ed25519 {BLOB}"),
                Namespace::Lever,
                false,
            ),
            (
                "no key",
                "d namespaces=\"jtac-root-v1\" ssh-ed25519".to_owned(),
                Namespace::Lever,
                false,
            ),
        ];
        for (name, trust, ns, want) in rows {
            assert_eq!(confined(trust.as_bytes(), FP, ns), want, "{name}");
        }
        assert_eq!(of_key(BLOB).as_deref(), Some(FP));
        assert_eq!(of_key("not base64!"), None);
    }

    #[test]
    fn a_quoted_value_keeps_its_spaces_and_commas_in_one_option_token() {
        assert_eq!(options_token("a=\"b c\",d=e rest"), Some("a=\"b c\",d=e"));
        assert_eq!(options_token("a=\"b\\\" c\" rest"), Some("a=\"b\\\" c\""));
        assert_eq!(options_token("plain"), Some("plain"));
        assert_eq!(options_token("a=\"open"), None);
        assert_eq!(past_principals("a,\"b c\"  rest"), Some("rest"));
        assert_eq!(past_principals("a\u{0b}b rest"), Some("rest"));
        assert_eq!(past_principals("alone"), None);
        let parts: Vec<&str> = split_outside_quotes("a=\"x,y\",b=z", ',').collect();
        assert_eq!(parts, ["a=\"x,y\"", "b=z"]);
    }
}
