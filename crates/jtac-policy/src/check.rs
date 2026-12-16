//! One check of a policy, versions 1 to 3 (DESIGN.md sections 10.2, 10.4 and 15.2). `CheckFile`
//! is the shape on disk and in the hash: a `run` check that uses no later version's key keeps
//! version 1's, so its hash stands.

use std::collections::BTreeMap;

use jtac_core::Pin;
use serde::{Deserialize, Serialize};

/// One configured check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "CheckFile", into = "CheckFile")]
pub struct Check {
    /// Who produces the result.
    pub source: Source,
    /// Whether the verdict needs this check to pass.
    pub required: bool,
}

/// Who produces a check's result: one or the other, never both and never neither.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// jtac runs it at every gate.
    Run {
        /// The argv to spawn. No shell.
        argv: Vec<String>,
        /// Seconds before the check is killed.
        timeout_secs: u64,
        /// Globs of the files the check reads; `None` reads every file. Policy version 3.
        reads: Option<Vec<String>>,
        /// Variables set for the check on top of the allowlist. Policy version 3.
        env: BTreeMap<String, String>,
        /// Variables set over `env` when it runs on main's commit, with `{base}` and `{head}`
        /// filled in, so a check scoped by the change runs that scope there. Policy version 3.
        before_env: BTreeMap<String, String>,
    },
    /// The team's CI ran it; the merge job reads the result. Policy version 2.
    Ci(Pin),
}

impl Check {
    /// The pin of a check read from CI; `None` for one jtac runs.
    pub fn pin(&self) -> Option<&Pin> {
        match &self.source {
            Source::Ci(pin) => Some(pin),
            Source::Run { .. } => None,
        }
    }
}

/// Seconds a check runs before it is killed, unless the policy says otherwise.
pub const DEFAULT_TIMEOUT_SECS: u64 = 600;

const BOTH: &str = "a check has `run` or `ci`, never both";
const NEITHER: &str = "a check needs `run`, or `ci` under policy version 2";
const EMPTY: &str = "an empty `reads`, `env` or `before_env` says nothing: take it out";
const RUNS: &str = "`timeout_secs`, `reads`, `env` and `before_env` belong to `run`: jtac does \
                    not run a `ci` check";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    run: Option<Vec<String>>,
    #[serde(default = "yes")]
    required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    timeout_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reads: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ci: Option<Pin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    env: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before_env: Option<BTreeMap<String, String>>,
}

fn yes() -> bool {
    true
}

impl TryFrom<CheckFile> for Check {
    type Error = &'static str;

    fn try_from(file: CheckFile) -> Result<Self, Self::Error> {
        let runs = file.timeout_secs.is_some()
            || file.reads.is_some()
            || file.env.is_some()
            || file.before_env.is_some();
        let empty =
            |env: &Option<BTreeMap<String, String>>| env.as_ref().is_some_and(BTreeMap::is_empty);
        if file.reads.as_ref().is_some_and(Vec::is_empty)
            || empty(&file.env)
            || empty(&file.before_env)
        {
            return Err(EMPTY);
        }
        let source = match (file.run, file.ci) {
            (Some(argv), None) => Source::Run {
                argv,
                timeout_secs: file.timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS),
                reads: file.reads,
                env: file.env.unwrap_or_default(),
                before_env: file.before_env.unwrap_or_default(),
            },
            (None, Some(pin)) if !runs => Source::Ci(pin),
            (None, Some(_)) => return Err(RUNS),
            (Some(_), Some(_)) => return Err(BOTH),
            (None, None) => return Err(NEITHER),
        };
        Ok(Self {
            source,
            required: file.required,
        })
    }
}

impl From<Check> for CheckFile {
    fn from(check: Check) -> Self {
        let required = check.required;
        match check.source {
            Source::Run {
                argv,
                timeout_secs,
                reads,
                env,
                before_env,
            } => Self {
                run: Some(argv),
                required,
                timeout_secs: Some(timeout_secs),
                reads,
                ci: None,
                env: (!env.is_empty()).then_some(env),
                before_env: (!before_env.is_empty()).then_some(before_env),
            },
            Source::Ci(pin) => Self {
                run: None,
                required,
                timeout_secs: None,
                reads: None,
                ci: Some(pin),
                env: None,
                before_env: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jtac_core::canonical_bytes;

    fn read(toml: &str) -> Result<Check, String> {
        toml::from_str(toml).map_err(|e| e.message().to_owned())
    }

    #[test]
    fn a_run_check_writes_the_keys_version_1_hashed() {
        let check = read("run = [\"cargo\", \"test\"]").unwrap();
        assert_eq!(
            String::from_utf8(canonical_bytes(&check).unwrap()).unwrap(),
            r#"{"required":true,"run":["cargo","test"],"timeout_secs":600}"#
        );
    }

    #[test]
    fn a_ci_check_writes_its_pin_and_no_timeout() {
        let table = [
            (
                "ci = { workflow = \".github/workflows/ci.yml\", job = \"test\" }",
                r#"{"ci":{"job":"test","workflow":".github/workflows/ci.yml"},"required":true}"#,
            ),
            (
                "ci = { workflow = \"ci.yml\" }\nrequired = false",
                r#"{"ci":{"workflow":"ci.yml"},"required":false}"#,
            ),
        ];
        for (toml, want) in table {
            let check = read(toml).unwrap();
            assert!(check.pin().is_some(), "{toml}");
            let bytes = canonical_bytes(&check).unwrap();
            assert_eq!(String::from_utf8(bytes).unwrap(), want);
        }
    }

    #[test]
    fn a_run_check_writes_reads_and_env_only_when_the_file_does() {
        let check = read("run = [\"x\"]\nreads = [\"a/**\"]\nenv = { A = \"1\" }").unwrap();
        assert_eq!(
            String::from_utf8(canonical_bytes(&check).unwrap()).unwrap(),
            r#"{"env":{"A":"1"},"reads":["a/**"],"required":true,"run":["x"],"timeout_secs":600}"#
        );
        let check = read("run = [\"x\"]\nbefore_env = { B = \"{base}\" }").unwrap();
        assert_eq!(
            String::from_utf8(canonical_bytes(&check).unwrap()).unwrap(),
            r#"{"before_env":{"B":"{base}"},"required":true,"run":["x"],"timeout_secs":600}"#
        );
    }

    #[test]
    fn both_neither_a_ci_timeout_and_an_unknown_key_are_refused() {
        let ci = "ci = { workflow = \"ci.yml\" }";
        let table = [
            (format!("run = [\"x\"]\n{ci}"), BOTH),
            (format!("run = [\"x\"]\n{ci}\ntimeout_secs = 5"), BOTH),
            ("required = true".to_owned(), NEITHER),
            ("timeout_secs = 5".to_owned(), NEITHER),
            (format!("{ci}\ntimeout_secs = 5"), RUNS),
            (format!("{ci}\nreads = [\"a\"]"), RUNS),
            (format!("{ci}\nenv = {{ A = \"b\" }}"), RUNS),
            (format!("{ci}\nenv = {{}}"), EMPTY),
            (format!("{ci}\nbefore_env = {{ A = \"b\" }}"), RUNS),
            ("run = [\"x\"]\nbefore_env = {}".to_owned(), EMPTY),
            ("run = [\"x\"]\nenv = {}".to_owned(), EMPTY),
            ("run = [\"x\"]\nreads = []".to_owned(), EMPTY),
            (format!("{ci}\nwhen = \"x\""), "unknown field `when`"),
            (
                "ci = { workflow = \"ci.yml\", jobs = \"x\" }".to_owned(),
                "unknown field `jobs`",
            ),
            (
                "ci = { job = \"x\" }".to_owned(),
                "missing field `workflow`",
            ),
            ("ci = \"ci.yml\"".to_owned(), "invalid type"),
        ];
        for (toml, want) in table {
            let got = read(&toml).unwrap_err();
            assert!(got.contains(want), "{toml}: {got}");
        }
    }
}
