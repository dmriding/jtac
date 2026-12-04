//! Who signs and what signed (DESIGN.md section 11.8): the key git config names, resolved
//! before any check runs so a missing key costs nothing, and the digest of this binary.

use std::path::Path;

use jtac_core::{GateRef, Sha256Digest};
use jtac_sign::{GitConfig, Identity, KeyRef, ResolveError, Resolved, resolve, resolve_waiver};

use crate::refuse::Refusal;
use crate::repo::config;

/// The identity a root signs with; a refusal names `command` as the one to run again.
pub fn identity(repo: &Path, command: &str) -> Result<Identity, Refusal> {
    signer(repo, command, resolve)
}

/// The identity a waiver signs with: `jtac.waivekey`, else the root's (decision 72).
pub fn waiver(repo: &Path, command: &str) -> Result<Identity, Refusal> {
    signer(repo, command, resolve_waiver)
}

fn signer(
    repo: &Path,
    command: &str,
    pick: fn(&GitConfig) -> Result<Resolved, ResolveError>,
) -> Result<Identity, Refusal> {
    let r = pick(&git_config(repo)?).map_err(|e| Refusal::no_identity(&e, command))?;
    let from = r.from;
    jtac_sign::identity(rooted(repo, r)).map_err(|e| Refusal::sign(&e, from, command))
}

/// The settings the key lookup reads, as git config answers them in `repo`.
pub fn git_config(repo: &Path) -> Result<GitConfig, Refusal> {
    let get = |key: &str| config(repo, key).map_err(|e| Refusal::repository(&e));
    Ok(GitConfig {
        jtac_signingkey: get("jtac.signingkey")?,
        jtac_waivekey: get("jtac.waivekey")?,
        user_signingkey: get("user.signingkey")?,
        gpg_format: get("gpg.format")?,
        gpg_ssh_program: get("gpg.ssh.program")?,
        user_email: get("user.email")?,
    })
}

/// [`resolve`], with a relative key path read from the repository root, where git reads it,
/// not from where `jtac` was run.
pub fn resolved(repo: &Path, cfg: &GitConfig) -> Result<Resolved, ResolveError> {
    resolve(cfg).map(|r| rooted(repo, r))
}

fn rooted(repo: &Path, mut resolved: Resolved) -> Resolved {
    if let KeyRef::File(path) = &resolved.key
        && !path.has_root()
        && !path.to_string_lossy().starts_with('~')
    {
        resolved.key = KeyRef::File(repo.join(path));
    }
    resolved
}

/// This binary's version and digest, what the root names as its gate.
pub fn gate_ref() -> Result<GateRef, Refusal> {
    let exe = std::env::current_exe().map_err(|e| Refusal::exe(&e))?;
    let bytes = std::fs::read(&exe).map_err(|e| Refusal::exe(&e))?;
    Ok(GateRef {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        binary: Sha256Digest::of(bytes),
    })
}
