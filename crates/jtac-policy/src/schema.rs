//! The policy file's shape, versions 1 to 3 (DESIGN.md sections 10.2, 10.4 and 15.2). Every section is
//! optional and defaulted; the serialized form is the resolved policy that gets hashed (decision 25).

use std::collections::BTreeMap;

use jtac_core::{Pin, Severity};
use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};

use crate::check::Check;
use crate::install::Install;

/// A resolved policy: the file as written with every default filled in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Schema version: 1, 2 where a check may be read from CI, or 3 where one may name the
    /// files it reads.
    pub version: u32,
    /// Checks by id.
    #[serde(default)]
    pub checks: BTreeMap<String, Check>,
    /// What the files that are no check's are. Left out of the hash when empty.
    #[serde(default, skip_serializing_if = "Files::is_empty")]
    pub files: Files,
    /// Diff-integrity settings (DESIGN.md section 10.3).
    #[serde(default)]
    pub integrity: Integrity,
    /// Paths whose change escalates.
    #[serde(default)]
    pub protected: Protected,
    /// Path sets by tier name.
    #[serde(default)]
    pub tiers: BTreeMap<String, Tier>,
    /// Git operations the gate refuses.
    #[serde(default)]
    pub fences: Fences,
    /// Where an agent is cleared to work. Never narrows what the gate checks.
    #[serde(default)]
    pub scope: Scope,
    /// What a work tree runs before its checks can say anything. Left out of the hash when
    /// absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install: Option<Install>,
}

impl Policy {
    /// Every check read from CI, with its pin, in policy order.
    pub fn ci_checks(&self) -> impl Iterator<Item = (&str, &Pin)> {
        (self.checks.iter()).filter_map(|(id, check)| Some((id.as_str(), check.pin()?)))
    }
}

/// Files by what reads them (DESIGN.md section 10.4).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Files {
    /// Globs of the files no check reads. One a check's own `reads` also names is read by it.
    #[serde(deserialize_with = "not_empty")]
    pub unchecked: Vec<String>,
}

/// An older file is refused for using the key; this refuses it for saying nothing with it.
fn not_empty<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let globs = Vec::deserialize(d)?;
    if globs.is_empty() {
        return Err(D::Error::custom(
            "an empty `unchecked` says nothing: take it out",
        ));
    }
    Ok(globs)
}

impl Files {
    fn is_empty(&self) -> bool {
        self.unchecked.is_empty()
    }
}

/// Diff-integrity thresholds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Integrity {
    /// Lowest finding severity that fails the verdict. Default major; minor is advisory.
    /// `Severity` orders `Blocker` first, so "at or above `block_at`" is `severity <= block_at`.
    pub block_at: Severity,
    /// New suppressions allowed before `JT-SUP-001` blocks.
    pub max_new_suppressions: u64,
    /// Whether removing a test is allowed.
    pub allow_removed_tests: bool,
    /// Whether newly skipping a test is allowed.
    pub allow_newly_skipped_tests: bool,
    /// Production-line cap per file.
    pub max_file_lines: u64,
    /// Line cap per function.
    pub max_function_lines: u64,
    /// Added-line cap per diff. Absent means none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_added_lines: Option<u64>,
}

impl Default for Integrity {
    fn default() -> Self {
        Self {
            block_at: Severity::Major,
            max_new_suppressions: 0,
            allow_removed_tests: false,
            allow_newly_skipped_tests: false,
            max_file_lines: 800,
            max_function_lines: 150,
            max_added_lines: None,
        }
    }
}

/// Protected paths. `.jtac/**` is always among them (DESIGN.md section 10.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Protected {
    /// Globs over repository-relative paths.
    pub paths: Vec<String>,
}

/// The pattern that keeps the policy itself protected.
pub const JTAC_DIR_GLOB: &str = ".jtac/**";

/// The check id diff-integrity findings point at (DESIGN.md section 10.3). `facts` lists it as
/// required, so a run that skipped integrity fails; a policy file may not name it.
pub const INTEGRITY_CHECK_ID: &str = "integrity";

/// `paths` with `.jtac/**` appended when absent. Appended, so `paths[i]` in an error still
/// points at the entry written. `parse` and `Policy::matchers` both go through here.
pub(crate) fn with_jtac_dir(paths: &[String]) -> Vec<String> {
    let mut paths = paths.to_vec();
    if !paths.iter().any(|path| path == JTAC_DIR_GLOB) {
        paths.push(JTAC_DIR_GLOB.to_owned());
    }
    paths
}

impl Default for Protected {
    fn default() -> Self {
        Self {
            paths: strings(&[
                JTAC_DIR_GLOB,
                ".github/**",
                ".gitlab-ci.yml",
                ".circleci/**",
                ".buildkite/**",
                "Jenkinsfile",
                "azure-pipelines.yml",
                "bitbucket-pipelines.yml",
                ".travis.yml",
                ".drone.yml",
                ".woodpecker.yml",
                "clippy.toml",
                "deny.toml",
                "rust-toolchain.toml",
            ]),
        }
    }
}

/// Paths that put a change in a tier.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tier {
    /// Globs over repository-relative paths.
    pub paths: Vec<String>,
}

/// Git operations the gate refuses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Fences {
    /// Branch globs the fences guard.
    pub protected_branches: Vec<String>,
    /// A force push to a protected branch.
    pub force_push_protected: FenceMode,
    /// A commit or push that skips hooks.
    pub no_verify: FenceMode,
}

impl Default for Fences {
    fn default() -> Self {
        Self {
            protected_branches: strings(&["main", "release/*"]),
            force_push_protected: FenceMode::Deny,
            no_verify: FenceMode::Deny,
        }
    }
}

/// Whether a fence holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FenceMode {
    /// Refused. The only value `init` writes.
    #[default]
    Deny,
    /// Let through.
    Allow,
}

/// The area an agent is cleared to work in, shown by `jtac scope` and named by the tool-call
/// advisory (DESIGN.md 7.2, 10.2). It never narrows what the gate checks: the gate judges the
/// whole tree.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scope {
    /// Branch globs.
    pub branches: Vec<String>,
    /// Path globs.
    pub paths: Vec<String>,
}

impl Default for Scope {
    fn default() -> Self {
        Self {
            branches: strings(&["*"]),
            paths: strings(&["**"]),
        }
    }
}

pub(crate) fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}
