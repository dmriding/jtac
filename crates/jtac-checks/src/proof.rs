//! What one machine keeps of a check it ran, for the gate that signs nothing (DESIGN.md
//! section 11.11): the files and the command a result holds for, and how long it stands.

use std::collections::BTreeMap;

use jtac_core::{CanonicalError, Capture, CheckBody, Outcome, Sha256Digest, Ts, canonical_digest};
use serde::{Deserialize, Serialize};

use crate::cache::MAX_AGE_SECS;
use crate::files::Files;
use crate::spec::Spec;

/// A tool no probe knows may change under the result, so it stands a day.
const UNVERSIONED_SECS: i64 = 86_400;

/// What a result is kept under. No policy hash: another check's edit costs this one nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProofKey {
    /// The command.
    pub argv: Vec<String>,
    /// Its variables.
    pub env: BTreeMap<String, String>,
    /// The files it read.
    pub files: Files,
    /// For a run on main's commit, the files of the change it ran for: it counts for that
    /// change alone. Left out of every other key, so their names stand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<Files>,
}

impl ProofKey {
    /// The key of `spec` on `files`.
    pub fn of(spec: &Spec, files: Files) -> Self {
        Self {
            argv: spec.argv.clone(),
            env: spec.env.clone(),
            files,
            change: None,
        }
    }

    /// The key of `spec` run on main's `files` for the change that reads `change`: `env` with
    /// `before_env` over it, unfilled, since the files already name base and change.
    pub fn before(spec: &Spec, files: Files, change: Files) -> Self {
        let mut env = spec.env.clone();
        env.extend(spec.before_env.clone());
        Self {
            argv: spec.argv.clone(),
            env,
            files,
            change: Some(change),
        }
    }

    /// One name per key, usable as a file name.
    pub fn name(&self) -> Result<Sha256Digest, CanonicalError> {
        canonical_digest(self)
    }
}

/// The last run under a key, pass or not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    /// What it was run under.
    pub key: ProofKey,
    /// What it came to.
    pub body: CheckBody,
    /// When it ended.
    pub ts: Ts,
}

impl Proof {
    /// Whether it still answers for `key` at `now`, where the tool says it is `tool_version`.
    /// Where it says nothing, as in a shell that cannot see it, the run's own word holds: a
    /// push from such a shell is no reason to run the check again.
    pub fn stands(&self, key: &ProofKey, tool_version: &str, now: Ts) -> bool {
        let age = now.timestamp().as_second() - self.ts.timestamp().as_second();
        let most = match self.body.tool_version.is_empty() {
            true => UNVERSIONED_SECS,
            false => MAX_AGE_SECS,
        };
        let same = tool_version.is_empty() || tool_version == self.body.tool_version;
        self.key == *key && same && (0..=most).contains(&age)
    }
}

/// The body of a check that did not run here: never a pass.
pub fn absent(spec: &Spec) -> CheckBody {
    let nothing = Capture {
        sha: Sha256Digest::of(b""),
        bytes: 0,
        truncated: false,
    };
    CheckBody {
        id: spec.id.clone(),
        argv: spec.argv.clone(),
        tool_version: String::new(),
        exit: -1,
        outcome: Outcome::Skipped,
        stdout: nothing.clone(),
        stderr: nothing,
        duration_ms: 0,
        cached_from: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proof(tool_version: &str) -> Proof {
        let spec = Spec {
            id: "web".into(),
            argv: vec!["x".into()],
            timeout: std::time::Duration::from_secs(1),
            env: BTreeMap::new(),
            before_env: BTreeMap::new(),
        };
        let nothing = Capture {
            sha: Sha256Digest::of(b""),
            bytes: 0,
            truncated: false,
        };
        Proof {
            key: ProofKey::of(&spec, Files::Read(Sha256Digest::of(b"files"))),
            body: CheckBody {
                tool_version: tool_version.into(),
                outcome: Outcome::Pass,
                id: spec.id.clone(),
                argv: spec.argv.clone(),
                exit: 0,
                stdout: nothing.clone(),
                stderr: nothing,
                duration_ms: 1,
                cached_from: None,
            },
            ts: "2026-10-10T18:30:00Z".parse().unwrap(),
        }
    }

    #[test]
    fn a_result_stands_a_week_and_one_of_a_tool_nobody_can_version_a_day() {
        let rows = [
            ("2026-10-10T18:29:59Z", false, false),
            ("2026-10-10T18:30:00Z", true, true),
            ("2026-10-11T18:30:00Z", true, true),
            ("2026-10-11T18:30:01Z", true, false),
            ("2026-10-17T18:30:00Z", true, false),
            ("2026-10-17T18:30:01Z", false, false),
        ];
        for (now, versioned, not) in rows {
            let now = now.parse().unwrap();
            for (tool, want) in [("1.0", versioned), ("", not)] {
                let p = proof(tool);
                assert_eq!(p.stands(&p.key, tool, now), want, "{now} `{tool}`");
            }
        }
    }

    #[test]
    fn a_result_stands_for_its_own_command_files_variables_and_tool_alone() {
        let p = proof("1.0");
        let others = [
            ProofKey {
                argv: vec!["y".into()],
                ..p.key.clone()
            },
            ProofKey {
                env: BTreeMap::from([("A".into(), "1".into())]),
                ..p.key.clone()
            },
            ProofKey {
                files: Files::Read(Sha256Digest::of(b"edited")),
                ..p.key.clone()
            },
            ProofKey {
                change: Some(p.key.files),
                ..p.key.clone()
            },
        ];
        let bytes = jtac_core::canonical_bytes(&p.key).unwrap();
        assert!(!String::from_utf8(bytes).unwrap().contains("change"));
        for (tool, want) in [("1.0", true), ("", true), ("2.0", false)] {
            assert_eq!(p.stands(&p.key, tool, p.ts), want, "{tool}");
        }
        for key in others {
            assert!(!p.stands(&key, "1.0", p.ts), "{key:?}");
            assert_ne!(key.name().unwrap(), p.key.name().unwrap());
        }
    }
}
