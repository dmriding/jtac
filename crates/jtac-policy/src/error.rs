//! Why a policy was refused. Display is the WHAT line, as `jtac_core::RootError` does;
//! `three_parts` adds the why and the next command for the CLI (DESIGN.md section 12).
//! Text copied from the policy file arrives through `echo::shown`, never raw.

use jtac_core::canonical::MAX_SAFE_INTEGER;

use crate::POLICY_PATH;
use crate::check::DEFAULT_TIMEOUT_SECS;
use crate::schema::JTAC_DIR_GLOB;

/// A policy that does not parse or does not validate. Every one denies; nothing falls back to
/// defaults (DESIGN.md section 10.2).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PolicyError {
    /// Not TOML, not this shape, an unknown key, a float, or a negative integer.
    #[error("{}", parse_at(.position, .detail, POLICY_PATH))]
    Parse {
        /// 1-based line and column (in chars) of the offending text, when the parser knows.
        position: Option<(u32, u32)>,
        /// The parser's message.
        detail: String,
    },
    /// A schema version this build has no reader for.
    #[error("{}", version_in(.found, POLICY_PATH))]
    Version {
        /// The version in the file.
        found: u32,
    },
    /// `protected.paths` without `.jtac/**`.
    #[error("protected.paths does not include `{glob}`", glob = JTAC_DIR_GLOB)]
    JtacUnprotected,
    /// A check id outside `[a-z0-9_-]{1,64}`.
    #[error("check id `{id}` is not 1 to 64 bytes of a-z, 0-9, _ and -")]
    CheckId {
        /// The id as written.
        id: String,
    },
    /// A check named for the built-in diff-integrity check.
    #[error("check id `{id}` is reserved for the built-in diff-integrity check")]
    ReservedId {
        /// The id as written.
        id: String,
    },
    /// A check whose argv has no program.
    #[error("checks.{id}.run names no program")]
    EmptyArgv {
        /// The check.
        id: String,
    },
    /// A check with `timeout_secs = 0`.
    #[error("checks.{id}.timeout_secs is 0")]
    Timeout {
        /// The check.
        id: String,
    },
    /// An integer past 2^53-1.
    #[error("{key} is larger than 2^53-1")]
    TooLarge {
        /// Dotted key, as `integrity.max_file_lines`.
        key: String,
    },
    /// A tier name outside `[a-z0-9_-]{1,64}`.
    #[error("tier name `{name}` is not 1 to 64 bytes of a-z, 0-9, _ and -")]
    TierName {
        /// The name as written.
        name: String,
    },
    /// A path or branch glob that does not compile or can never match.
    #[error("{key} pattern `{pattern}` is refused: {detail}")]
    Glob {
        /// Dotted key with index, as `protected.paths[2]`.
        key: String,
        /// The pattern as written.
        pattern: String,
        /// Why it is refused.
        detail: String,
    },
    /// A check read from CI in a version 1 file.
    #[error("checks.{id}.ci is policy version 2's, and the file says version 1")]
    CiVersion {
        /// The check.
        id: String,
    },
    /// A version 3 key in an older file.
    #[error("{key} is policy version 3's, and the file says version {found}")]
    Newer {
        /// Dotted key, as `checks.test.reads`.
        key: String,
        /// The version in the file.
        found: u32,
    },
    /// A check's variable that is not spelled as one or is jtac's own.
    #[error("{key} is refused: {detail}")]
    Env {
        /// Dotted key, as `checks.test.env.NODE_OPTIONS`.
        key: String,
        /// Why it is refused.
        detail: String,
    },
    /// An `[install]` that names no program, no path, or a path that is not one place.
    #[error("{key} is refused: {detail}")]
    Install {
        /// Dotted key, as `install.makes[0]`, with the path where one was given.
        key: String,
        /// Why it is refused.
        detail: String,
    },
    /// A `ci` check's definition file or job that is not spelled in full.
    #[error("{key} `{value}` is refused: {detail}")]
    CiPin {
        /// Dotted key, as `checks.test.ci.workflow`.
        key: String,
        /// The value as written.
        value: String,
        /// Why it is refused.
        detail: String,
    },
    /// A `ci` check whose definition file no `protected.paths` pattern matches.
    #[error("checks.{id}.ci.workflow `{workflow}` matches no protected.paths pattern")]
    CiUnprotected {
        /// The check.
        id: String,
        /// The definition file's path, already a printable-ASCII literal.
        workflow: String,
    },
}

/// The tail every `how` shares: the edit leaves the tree dirty, and only `--preview` runs there.
pub(crate) const NEXT: &str = ", then run: jtac check";

fn parse_at(position: &Option<(u32, u32)>, detail: &str, file: &str) -> String {
    match position {
        Some((line, column)) => format!("{file} line {line}, column {column}: {detail}"),
        None => format!("in {file}: {detail}"),
    }
}

fn version_in(found: &u32, file: &str) -> String {
    format!("{file} has version {found}; this build reads policy versions 1 to 3")
}

impl PolicyError {
    /// What happened, why the rule exists, and the next command, for the CLI to print.
    pub fn three_parts(&self) -> [String; 3] {
        [self.to_string(), self.why().to_owned(), self.how()]
    }

    /// What happened, why, and the edit that fixes it, for a policy read from `file` and not
    /// the tree's own: the caller adds its own next command (`jtac backtest --policy`).
    pub fn parts_in(&self, file: &str) -> [String; 3] {
        let what = match self {
            Self::Parse { position, detail } => parse_at(position, detail, file),
            Self::Version { found } => version_in(found, file),
            other => other.to_string(),
        };
        [what, self.why().to_owned(), self.fix(file)]
    }

    fn why(&self) -> &'static str {
        match self {
            Self::Parse { .. } => {
                "A policy that does not parse denies and never falls back to defaults, and an \
                 unknown key is an error so a typo cannot disable a rule. Do not delete the file \
                 to get past this: no policy file is a refusal too."
            }
            Self::Version { found: 0 } => {
                "Policy versions start at 1, and a version this build has no reader for is \
                 refused, never guessed at."
            }
            Self::Version { .. } => {
                "Policy schemas are versioned and a shipped version is never edited, so a \
                 version this build has no reader for is refused, never guessed at. Do not \
                 rewrite the number to get past this: the keys were written for that version."
            }
            Self::JtacUnprotected => {
                "`.jtac/` holds the policy and its trust files, so a policy file cannot \
                 unprotect itself."
            }
            Self::CheckId { .. } => {
                "A check id names node bodies and cache keys, so it has one safe spelling."
            }
            Self::ReservedId { .. } => {
                "Diff-integrity findings point at a check node with this id, and the verdict \
                 requires it, so a policy check under the same name would be two checks with \
                 one id."
            }
            Self::EmptyArgv { .. } => {
                "run is the argv a check spawns, with no shell. With no program the check cannot \
                 run, and a check that did not run must never look like one that passed."
            }
            Self::Timeout { .. } => {
                "Every check runs under a timeout. Zero kills it before it starts, so it could \
                 never pass."
            }
            Self::TooLarge { .. } => {
                "The policy hash is over canonical JSON (RFC 8785), which writes every number as \
                 a double; a larger integer would hash differently in another implementation."
            }
            Self::TierName { .. } => {
                "A tier name is recorded in evidence, so it has the same safe spelling as a \
                 check id."
            }
            Self::Glob { .. } => {
                "A pattern that does not compile, or can never match a repository-relative path \
                 or branch, would silently guard nothing."
            }
            Self::CiVersion { .. } => {
                "A version 1 file keeps version 1's rules and its hash, so no root written \
                 under one changes meaning; reading a check from CI is version 2's. A gate \
                 older than 0.2.21 refuses a version 2 file, so every clone's gate and the \
                 pinned action move before the file does."
            }
            Self::Newer { .. } => {
                "An older file keeps its own rules and its hash, so no root written under one \
                 changes meaning; a check that names its files or its environment, and \
                 `[install]`, are version 3's. A gate older than 0.2.49 refuses a version 3 file, so every clone's gate \
                 and the pinned action move before the file does."
            }
            Self::Env { .. } => {
                "A check's variables are part of the policy, so each is spelled so that a diff \
                 shows every byte. A secret is never one: the policy is a file in the tree."
            }
            Self::Install { .. } => {
                "A work tree whose install never ran fails every check for a reason that is \
                 not the change's; the paths it makes are how jtac tells, on every platform."
            }
            Self::CiPin { .. } => {
                "A check read from CI is pinned to one definition file and one job by name. \
                 Both are written in full and in printable ASCII, so a diff shows every byte of \
                 what the gate will read."
            }
            Self::CiUnprotected { .. } => {
                "An unprotected CI definition could be rewritten to pass with no finding, so a \
                 check is read only from a file whose change escalates."
            }
        }
    }

    fn how(&self) -> String {
        format!("{}{NEXT}", self.fix(POLICY_PATH))
    }

    fn fix(&self, file: &str) -> String {
        let spelling = "1 to 64 bytes of [a-z0-9_-]";
        match self {
            Self::Parse {
                position: Some((line, column)),
                ..
            } => format!("edit {file} line {line}, column {column}"),
            Self::Parse { position: None, .. } => format!("edit {file}"),
            Self::Version { found: 0 } => format!("set version = 1 in {file}"),
            Self::Version { found } => format!("install a jtac that reads policy version {found}"),
            Self::JtacUnprotected => {
                format!("add \"{JTAC_DIR_GLOB}\" to protected.paths in {file}")
            }
            Self::CheckId { id } => {
                format!("rename the check id \"{id}\" in {file} to {spelling}")
            }
            Self::ReservedId { id } => {
                format!(
                    "rename [checks.{id}] in {file}; diff-integrity runs without a policy entry"
                )
            }
            Self::EmptyArgv { id } => format!(
                "set run under [checks.{id}] in {file} to the program and its arguments, \
                 as run = [\"cargo\", \"test\"]"
            ),
            Self::Timeout { id } => {
                format!("set timeout_secs = {DEFAULT_TIMEOUT_SECS} under [checks.{id}] in {file}")
            }
            Self::TooLarge { key } => {
                format!("set {key} to {MAX_SAFE_INTEGER} or less in {file}")
            }
            Self::TierName { name } => {
                format!("rename the tier name \"{name}\" in {file} to {spelling}")
            }
            Self::Glob { key, .. } => format!(
                "fix {key} in {file}: literals, ?, * and ** only, relative to the \
                 repository root, / between directories"
            ),
            Self::CiVersion { id } => format!(
                "set version = 2 in {file} once every gate that reads it is 0.2.21 or newer, \
                 or give [checks.{id}] a run"
            ),
            Self::Newer { key, .. } => format!(
                "set version = 3 in {file} once every gate that reads it is 0.2.49 or newer, \
                 or take {key} out"
            ),
            Self::Env { key, .. } => format!("fix or take out {key} in {file}"),
            Self::Install { key, .. } => format!(
                "fix {key} in {file}: `run` is the argv that installs, `makes` the paths it \
                 creates, such as node_modules"
            ),
            Self::CiPin { key, .. } => format!(
                "fix {key} in {file}: the definition file's path from the repository root \
                 with / between directories, and the job's name as the forge reports it"
            ),
            Self::CiUnprotected { workflow, .. } => {
                format!("add the path `{workflow}` to protected.paths in {file}")
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Variant name, so tables assert the variant and not the text.
    pub(crate) fn kind(error: &PolicyError) -> &'static str {
        match error {
            PolicyError::Parse { .. } => "parse",
            PolicyError::Version { .. } => "version",
            PolicyError::JtacUnprotected => "jtac_unprotected",
            PolicyError::CheckId { .. } => "check_id",
            PolicyError::ReservedId { .. } => "reserved_id",
            PolicyError::EmptyArgv { .. } => "empty_argv",
            PolicyError::Timeout { .. } => "timeout",
            PolicyError::TooLarge { .. } => "too_large",
            PolicyError::TierName { .. } => "tier_name",
            PolicyError::Glob { .. } => "glob",
            PolicyError::CiVersion { .. } => "ci_version",
            PolicyError::Newer { .. } => "newer",
            PolicyError::Env { .. } => "env",
            PolicyError::Install { .. } => "install",
            PolicyError::CiPin { .. } => "ci_pin",
            PolicyError::CiUnprotected { .. } => "ci_unprotected",
        }
    }

    fn samples() -> Vec<PolicyError> {
        let text = |s: &str| s.to_owned();
        vec![
            PolicyError::Parse {
                position: Some((3, 1)),
                detail: text("unknown field `when`"),
            },
            PolicyError::Parse {
                position: None,
                detail: text("recursion limit"),
            },
            PolicyError::Version { found: 0 },
            PolicyError::Version { found: 4 },
            PolicyError::JtacUnprotected,
            PolicyError::CheckId { id: text("Fmt") },
            PolicyError::ReservedId {
                id: text("integrity"),
            },
            PolicyError::EmptyArgv { id: text("test") },
            PolicyError::Timeout { id: text("test") },
            PolicyError::TooLarge {
                key: text("integrity.max_file_lines"),
            },
            PolicyError::TierName { name: text("High") },
            PolicyError::Glob {
                key: text("protected.paths[0]"),
                pattern: text("["),
                detail: text("unclosed character class"),
            },
            PolicyError::CiVersion { id: text("test") },
            PolicyError::Newer {
                key: text("checks.test.reads"),
                found: 2,
            },
            PolicyError::Env {
                key: text("checks.test.env.JTAC_CHECK"),
                detail: text("jtac sets the JTAC_ names itself"),
            },
            PolicyError::Install {
                key: text("install.makes[0] `/node_modules`"),
                detail: text("a path from the root"),
            },
            PolicyError::CiPin {
                key: text("checks.test.ci.job"),
                value: text(""),
                detail: text("an empty name names no job"),
            },
            PolicyError::CiUnprotected {
                id: text("test"),
                workflow: text("ci/build.yml"),
            },
        ]
    }

    #[test]
    fn every_error_variant_renders_three_parts() {
        let samples = samples();
        let variants: std::collections::BTreeSet<_> = samples.iter().map(kind).collect();
        assert_eq!(variants.len(), 16, "a variant has no sample");
        for error in &samples {
            let [what, why, how] = error.three_parts();
            assert_eq!(what, error.to_string());
            assert!(!what.is_empty() && !why.is_empty(), "{error:?}");
            let fix = how.strip_suffix(NEXT).unwrap_or_default();
            assert!(
                !fix.trim().is_empty(),
                "{error:?}: no fix before the shared tail"
            );
            assert!(!how.contains('{'), "{error:?}: unfilled value in {how}");
        }
    }

    #[test]
    fn parts_in_names_the_file_given_and_agrees_with_three_parts_on_the_tree_policy() {
        for error in samples() {
            let [what, why, how] = error.three_parts();
            assert_eq!(
                error.parts_in(POLICY_PATH),
                [what, why, how.strip_suffix(NEXT).unwrap().to_owned()],
                "{error:?}"
            );
            let [what, _, fix] = error.parts_in("own.toml");
            assert!(
                !what.contains(POLICY_PATH) && !fix.contains(POLICY_PATH),
                "{error:?}: names the tree's policy in {what} / {fix}"
            );
            assert!(!fix.contains("jtac check"), "{error:?}: {fix}");
        }
        let [what, _, fix] = samples()[0].parts_in("own.toml");
        assert!(what.starts_with("own.toml line 3, column 1: "), "{what}");
        assert_eq!(fix, "edit own.toml line 3, column 1");
    }

    #[test]
    fn parse_names_the_position_only_when_known() {
        let [what, _, how] = samples()[0].three_parts();
        assert!(
            what.starts_with(".jtac/policy.toml line 3, column 1: "),
            "{what}"
        );
        assert!(
            how.starts_with("edit .jtac/policy.toml line 3, column 1"),
            "{how}"
        );
        let [what, _, how] = samples()[1].three_parts();
        assert_eq!(what, "in .jtac/policy.toml: recursion limit");
        assert_eq!(how, format!("edit .jtac/policy.toml{NEXT}"));
    }

    #[test]
    fn version_why_and_how_agree() {
        let table: &[(u32, &str, &str)] = &[
            (0, "start at 1", "set version = 1"),
            (
                4,
                "Do not rewrite the number",
                "install a jtac that reads policy version 4",
            ),
        ];
        for (found, why_has, how_starts) in table {
            let [_, why, how] = PolicyError::Version { found: *found }.three_parts();
            assert!(why.contains(why_has), "{found}: {why}");
            assert!(how.starts_with(how_starts), "{found}: {how}");
        }
        let [_, why, _] = PolicyError::Version { found: 0 }.three_parts();
        assert!(!why.contains("Do not rewrite"), "{why}");
    }

    #[test]
    fn rename_fix_quotes_the_name_and_states_the_spelling() {
        let tail = format!(" in .jtac/policy.toml to 1 to 64 bytes of [a-z0-9_-]{NEXT}");
        let table = [
            (
                PolicyError::CheckId { id: "Fmt".into() },
                r#"the check id "Fmt""#,
            ),
            (
                PolicyError::CheckId { id: "a.b".into() },
                r#"the check id "a.b""#,
            ),
            (
                PolicyError::TierName { name: "x]y".into() },
                r#"the tier name "x]y""#,
            ),
        ];
        for (error, named) in table {
            let [_, _, how] = error.three_parts();
            assert_eq!(how, format!("rename {named}{tail}"));
        }
    }
}
