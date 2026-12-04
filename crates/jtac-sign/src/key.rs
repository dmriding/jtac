//! Which key signs, from git's own settings (DESIGN.md section 11.7, decision 32): a
//! dedicated `jtac.signingkey`, else the commit-signing key when git signs with SSH; a waiver
//! takes `jtac.waivekey` first (decision 72). Pure.

use std::path::PathBuf;

/// What git config says, gathered by the caller with `git config --get`; `None` where unset.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitConfig {
    /// `jtac.signingkey`.
    pub jtac_signingkey: Option<String>,
    /// `jtac.waivekey`.
    pub jtac_waivekey: Option<String>,
    /// `user.signingkey`.
    pub user_signingkey: Option<String>,
    /// `gpg.format`.
    pub gpg_format: Option<String>,
    /// `gpg.ssh.program`.
    pub gpg_ssh_program: Option<String>,
    /// `user.email`.
    pub user_email: Option<String>,
}

/// A key as git spells `user.signingkey` for SSH.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyRef {
    /// A private key file, or a public key file whose private half is in the agent.
    File(PathBuf),
    /// A public key line, after `key::` or bare from `ssh-`, or a public file's text
    /// (`Identity::agent_only`); the private half is in the agent.
    Literal(String),
}

impl KeyRef {
    /// Read git's spelling, including its older bare one.
    pub fn parse(value: &str) -> Self {
        match value.strip_prefix("key::") {
            Some(line) => Self::Literal(line.to_owned()),
            None if value.starts_with("ssh-") => Self::Literal(value.to_owned()),
            None => Self::File(PathBuf::from(value)),
        }
    }
}

/// The signing setup the config resolves to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// The key.
    pub key: KeyRef,
    /// The identity the trust file keys on: `user.email`, as git verifies SSH commits.
    pub principal: String,
    /// The ssh-keygen binary: `gpg.ssh.program`, else the name on PATH.
    pub program: PathBuf,
    /// The git config entry that named the key, for a refusal to name.
    pub from: &'static str,
}

/// Why no identity could be resolved. The CLI names `jtac init` for either.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    /// Neither `jtac.signingkey` nor an SSH `user.signingkey` is set.
    #[error("no signing key: set jtac.signingkey, or user.signingkey with gpg.format=ssh")]
    NoKey,
    /// `user.email` is unset.
    #[error("no principal: user.email is unset")]
    NoPrincipal,
}

/// Decide the identity a root signs with. An empty value counts as unset.
pub fn resolve(cfg: &GitConfig) -> Result<Resolved, ResolveError> {
    let git_ssh = set(&cfg.gpg_format) == Some("ssh");
    let (key, from) = (set(&cfg.jtac_signingkey).map(|k| (k, "jtac.signingkey")))
        .or_else(|| (set(&cfg.user_signingkey).filter(|_| git_ssh)).map(|k| (k, "user.signingkey")))
        .ok_or(ResolveError::NoKey)?;
    named(cfg, key, from)
}

/// Decide the identity a waiver signs with: `jtac.waivekey`, else the root's.
pub fn resolve_waiver(cfg: &GitConfig) -> Result<Resolved, ResolveError> {
    match set(&cfg.jtac_waivekey) {
        Some(key) => named(cfg, key, "jtac.waivekey"),
        None => resolve(cfg),
    }
}

fn named(cfg: &GitConfig, key: &str, from: &'static str) -> Result<Resolved, ResolveError> {
    let principal = set(&cfg.user_email).ok_or(ResolveError::NoPrincipal)?;
    Ok(Resolved {
        key: KeyRef::parse(key),
        principal: principal.to_owned(),
        program: program(set(&cfg.gpg_ssh_program)),
        from,
    })
}

fn set(v: &Option<String>) -> Option<&str> {
    v.as_deref().filter(|s| !s.is_empty())
}

/// `gpg.ssh.program` when set, else the name on PATH.
pub(crate) fn program(gpg_ssh_program: Option<&str>) -> PathBuf {
    PathBuf::from(
        gpg_ssh_program
            .filter(|s| !s.is_empty())
            .unwrap_or("ssh-keygen"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(jtac: &str, user: &str, format: &str, program: &str, email: &str) -> GitConfig {
        let opt = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        GitConfig {
            jtac_signingkey: opt(jtac),
            jtac_waivekey: None,
            user_signingkey: opt(user),
            gpg_format: opt(format),
            gpg_ssh_program: opt(program),
            user_email: opt(email),
        }
    }

    #[test]
    fn the_dedicated_key_wins_then_the_git_key_only_when_git_signs_with_ssh() {
        let file = |p: &str| KeyRef::File(PathBuf::from(p));
        let rows = [
            (
                cfg("/k/jtac", "/k/git", "ssh", "", "dev@example.com"),
                Ok(file("/k/jtac")),
            ),
            (
                cfg("", "/k/git", "ssh", "", "dev@example.com"),
                Ok(file("/k/git")),
            ),
            (
                cfg("", "/k/git", "", "", "dev@example.com"),
                Err(ResolveError::NoKey),
            ),
            (
                cfg("", "/k/git", "openpgp", "", "dev@example.com"),
                Err(ResolveError::NoKey),
            ),
            (
                cfg("", "", "ssh", "", "dev@example.com"),
                Err(ResolveError::NoKey),
            ),
            (
                cfg("/k/jtac", "", "", "", ""),
                Err(ResolveError::NoPrincipal),
            ),
            (
                cfg("key::ssh-ed25519 AAAA", "", "", "", "dev@example.com"),
                Ok(KeyRef::Literal("ssh-ed25519 AAAA".into())),
            ),
            (
                cfg("ssh-ed25519 AAAA", "", "", "", "dev@example.com"),
                Ok(KeyRef::Literal("ssh-ed25519 AAAA".into())),
            ),
            (
                cfg(
                    "key::ecdsa-sha2-nistp256 AAAA",
                    "",
                    "",
                    "",
                    "dev@example.com",
                ),
                Ok(KeyRef::Literal("ecdsa-sha2-nistp256 AAAA".into())),
            ),
        ];
        for (c, want) in rows {
            assert_eq!(resolve(&c).map(|r| r.key), want, "{c:?}");
        }
    }

    #[test]
    fn a_waiver_takes_the_waivekey_first_then_the_roots_key_and_says_which() {
        let with = |waive: &str, c: GitConfig| GitConfig {
            jtac_waivekey: (!waive.is_empty()).then(|| waive.to_owned()),
            ..c
        };
        let file = |p: &str| KeyRef::File(PathBuf::from(p));
        let rows = [
            (
                with(
                    "/k/override.pub",
                    cfg("/k/jtac", "", "", "", "dev@example.com"),
                ),
                Ok((file("/k/override.pub"), "jtac.waivekey")),
            ),
            (
                with("", cfg("/k/jtac", "", "", "", "dev@example.com")),
                Ok((file("/k/jtac"), "jtac.signingkey")),
            ),
            (
                with("", cfg("", "/k/git", "ssh", "", "dev@example.com")),
                Ok((file("/k/git"), "user.signingkey")),
            ),
            (
                with(
                    "key::sk-ssh-ed25519@openssh.com AAAA",
                    cfg("", "", "", "", "dev@example.com"),
                ),
                Ok((
                    KeyRef::Literal("sk-ssh-ed25519@openssh.com AAAA".into()),
                    "jtac.waivekey",
                )),
            ),
            (
                with("", cfg("", "", "", "", "dev@example.com")),
                Err(ResolveError::NoKey),
            ),
            (
                with("/k/override.pub", cfg("", "", "", "", "")),
                Err(ResolveError::NoPrincipal),
            ),
        ];
        for (c, want) in rows {
            assert_eq!(resolve_waiver(&c).map(|r| (r.key, r.from)), want, "{c:?}");
        }
        let roots = with(
            "/k/override.pub",
            cfg("/k/jtac", "", "", "", "dev@example.com"),
        );
        assert_eq!(resolve(&roots).unwrap().key, file("/k/jtac"));
    }

    #[test]
    fn the_program_is_gits_or_the_name_on_path() {
        let on_path = resolve(&cfg("/k", "", "", "", "dev@example.com")).unwrap();
        assert_eq!(on_path.program, PathBuf::from("ssh-keygen"));
        assert_eq!(on_path.principal, "dev@example.com");
        let gits = resolve(&cfg(
            "/k",
            "",
            "",
            "/opt/ssh/bin/ssh-keygen",
            "dev@example.com",
        ))
        .unwrap();
        assert_eq!(gits.program, PathBuf::from("/opt/ssh/bin/ssh-keygen"));
    }
}
