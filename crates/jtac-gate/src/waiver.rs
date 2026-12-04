//! Whether a reader counts one waiver (DESIGN.md section 15.3, decisions 70 to 74): the one
//! judgement `check`, `status`, `ci`, the merge job, `verify`, `audit` and `release` call,
//! each with the facts it gathered under its own trust file. ssh-keygen decided whether the
//! signer is trusted and jtac read a token's flags; this picks the one reason a waiver is
//! withheld.

use jtac_core::{GitOid, Presence};

/// What the reader's trust file says of a waiver's signer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaiverTrust {
    /// ssh-keygen named the key under its principal for `jtac-lever-v1` at the waiver's
    /// `ts`, with what its signature says of a person at a token.
    Trusted(Presence),
    /// ssh-keygen trusts the signer once the file's `namespaces` options are taken off: its
    /// line does not let it sign waivers.
    Confined,
    /// Anything else ssh-keygen refused: no line for the key under its principal valid at
    /// its `ts`, or no file.
    Unknown,
}

impl WaiverTrust {
    /// A refusal by ssh-keygen, by whether the file confines the key.
    pub const fn refused(confined: bool) -> Self {
        if confined {
            Self::Confined
        } else {
            Self::Unknown
        }
    }
}

/// The commits after the one a commit waiver names that no root the reader trusts covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uncovered {
    /// How many.
    pub count: usize,
    /// The first of them.
    pub first: GitOid,
}

/// The facts one reader gathered for one waiver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaiverFact {
    /// The reader trusts the root that carries it; `true` for a stored waiver, which no root
    /// carries yet.
    pub root_trusted: bool,
    /// What the reader's file says of its signer.
    pub signer: WaiverTrust,
    /// For CI, a commit waiver's later commits that no trusted root covers.
    pub after: Option<Uncovered>,
}

/// Why a reader withheld a waiver. `code` is stable output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Withheld {
    /// The root carrying it is not trusted by this reader's file.
    RootUntrusted,
    /// A commit waiver with a later commit no trusted root covers.
    AfterUncovered(Uncovered),
    /// The file holds the signer's key, and no line for it names `jtac-lever-v1`.
    NotPermitted,
    /// Anything else the file does not trust the signer for.
    UnknownSigner,
    /// A hardware key signed it without the user-presence flag.
    NoPresence,
    /// A hardware key's signature whose flags this gate does not read.
    FlagsUnread,
}

impl Withheld {
    /// The reason code readers print.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::RootUntrusted => "root-untrusted",
            Self::AfterUncovered(_) => "after-uncovered",
            Self::NotPermitted => "not-permitted",
            Self::UnknownSigner => "unknown-signer",
            Self::NoPresence => "no-presence",
            Self::FlagsUnread => "flags-unread",
        }
    }

    /// The reason in words.
    pub fn why(&self) -> String {
        match self {
            Self::RootUntrusted => "the root carrying it is signed by a key not in signers".into(),
            Self::AfterUncovered(u) => format!(
                "{} commits after the one it names are not covered by a root base trusts, {} \
                 among them",
                u.count,
                &u.first.hex()[..12]
            ),
            Self::NotPermitted => "signers names its signer, but the `namespaces` option on \
                                   its line does not let it sign jtac-lever-v1"
                .into(),
            Self::UnknownSigner => "its signer is not in signers".into(),
            Self::NoPresence => "its signer's hardware key signed it with nobody at the token: \
                                 the signature lacks the user-presence flag"
                .into(),
            Self::FlagsUnread => "its signer's key is a hardware token's, and its signature is \
                                  not one whose flags jtac reads"
                .into(),
        }
    }
}

/// Counted, or withheld for the first reason in this order: the root, the signer, the
/// token's flag, the commits after it.
pub fn waiver(f: &WaiverFact) -> Result<(), Withheld> {
    if !f.root_trusted {
        return Err(Withheld::RootUntrusted);
    }
    match f.signer {
        WaiverTrust::Confined => return Err(Withheld::NotPermitted),
        WaiverTrust::Unknown => return Err(Withheld::UnknownSigner),
        WaiverTrust::Trusted(Presence::Untouched) => return Err(Withheld::NoPresence),
        WaiverTrust::Trusted(Presence::Unread) => return Err(Withheld::FlagsUnread),
        WaiverTrust::Trusted(Presence::NoToken | Presence::Touched) => {}
    }
    match &f.after {
        Some(u) => Err(Withheld::AfterUncovered(u.clone())),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_reason_per_withheld_waiver_root_first_then_signer_then_later_commits() {
        let first: GitOid = format!("sha1:{:040x}", 7).parse().unwrap();
        let after = Some(Uncovered { count: 2, first });
        let fact = |root_trusted, signer, after: &Option<Uncovered>| WaiverFact {
            root_trusted,
            signer,
            after: after.clone(),
        };
        use WaiverTrust::{Confined, Unknown};
        let trusted = WaiverTrust::Trusted(Presence::NoToken);
        let rows: [(&str, WaiverFact, Option<&str>); 7] = [
            (
                "trusted root, trusted signer",
                fact(true, trusted, &None),
                None,
            ),
            (
                "confined key",
                fact(true, Confined, &None),
                Some("not-permitted"),
            ),
            (
                "unknown key",
                fact(true, Unknown, &None),
                Some("unknown-signer"),
            ),
            (
                "later commits",
                fact(true, trusted, &after),
                Some("after-uncovered"),
            ),
            (
                "untrusted root",
                fact(false, trusted, &None),
                Some("root-untrusted"),
            ),
            (
                "root before signer",
                fact(false, Confined, &after),
                Some("root-untrusted"),
            ),
            (
                "signer before later",
                fact(true, Unknown, &after),
                Some("unknown-signer"),
            ),
        ];
        for (name, f, want) in rows {
            assert_eq!(
                waiver(&f).err().as_ref().map(Withheld::code),
                want,
                "{name}"
            );
        }
    }

    #[test]
    fn a_tokens_flag_is_judged_after_the_root_and_signer_and_before_later_commits() {
        let first: GitOid = format!("sha1:{:040x}", 7).parse().unwrap();
        let after = Some(Uncovered { count: 2, first });
        let fact = |root_trusted, presence, after: &Option<Uncovered>| WaiverFact {
            root_trusted,
            signer: WaiverTrust::Trusted(presence),
            after: after.clone(),
        };
        use Presence::{NoToken, Touched, Unread, Untouched};
        let rows = [
            ("no token", fact(true, NoToken, &None), None),
            ("touched", fact(true, Touched, &None), None),
            (
                "untouched",
                fact(true, Untouched, &None),
                Some("no-presence"),
            ),
            ("unread", fact(true, Unread, &None), Some("flags-unread")),
            (
                "root first",
                fact(false, Untouched, &None),
                Some("root-untrusted"),
            ),
            (
                "flag before later",
                fact(true, Unread, &after),
                Some("flags-unread"),
            ),
            (
                "touched, later",
                fact(true, Touched, &after),
                Some("after-uncovered"),
            ),
        ];
        for (name, f, want) in rows {
            assert_eq!(
                waiver(&f).err().as_ref().map(Withheld::code),
                want,
                "{name}"
            );
        }
        assert!(Withheld::NoPresence.why().contains("user-presence flag"));
        assert!(Withheld::FlagsUnread.why().contains("hardware token"));
    }

    #[test]
    fn each_reason_says_why_in_words_and_a_refusal_is_confined_only_when_the_file_says_so() {
        let first: GitOid = format!("sha1:{:040x}", 7).parse().unwrap();
        let later = Withheld::AfterUncovered(Uncovered { count: 2, first });
        assert!(
            later.why().starts_with("2 commits after"),
            "{}",
            later.why()
        );
        assert!(later.why().contains("000000000000 among them"));
        assert!(Withheld::NotPermitted.why().contains("jtac-lever-v1"));
        assert!(Withheld::UnknownSigner.why().contains("not in signers"));
        assert!(Withheld::RootUntrusted.why().contains("root carrying it"));
        assert_eq!(WaiverTrust::refused(true), WaiverTrust::Confined);
        assert_eq!(WaiverTrust::refused(false), WaiverTrust::Unknown);
    }
}
