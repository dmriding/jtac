//! One check as the policy names it, in policy order.

use std::collections::BTreeMap;
use std::time::Duration;

use jtac_policy::{Policy, Source};

/// What the runner needs to run one check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    /// The check id from the policy.
    pub id: String,
    /// The argv to spawn. No shell.
    pub argv: Vec<String>,
    /// How long the check may run before it is killed.
    pub timeout: Duration,
    /// Set on top of the allowlist.
    pub env: BTreeMap<String, String>,
    /// Set over `env` on main's commit, `{base}` and `{head}` unfilled.
    pub before_env: BTreeMap<String, String>,
}

impl Spec {
    /// This check as it runs on main's commit `base` for the change at commit `head`.
    pub fn before(&self, base: &str, head: &str) -> Self {
        let fill = |v: &String| v.replace("{base}", base).replace("{head}", head);
        let mut env = self.env.clone();
        env.extend((self.before_env.iter()).map(|(k, v)| (k.clone(), fill(v))));
        Self {
            env,
            before_env: BTreeMap::new(),
            ..self.clone()
        }
    }
}

/// Every check of `policy` that jtac runs, in the order `jtac_policy::facts` lists them. One
/// read from CI has no argv and is left out.
pub fn specs(policy: &Policy) -> Vec<Spec> {
    let run = |(id, check): (&String, &jtac_policy::Check)| match &check.source {
        Source::Run {
            argv,
            timeout_secs,
            env,
            before_env,
            ..
        } => Some(Spec {
            id: id.clone(),
            argv: argv.clone(),
            timeout: Duration::from_secs(*timeout_secs),
            env: env.clone(),
            before_env: before_env.clone(),
        }),
        Source::Ci(_) => None,
    };
    policy.checks.iter().filter_map(run).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_follow_policy_order_with_argv_and_timeout() {
        let policy = jtac_policy::parse(
            "version = 3\n[checks.test]\nrun = [\"cargo\", \"test\"]\ntimeout_secs = 5\nenv = { A = \"1\" }\n[checks.fmt]\nrun = [\"cargo\", \"fmt\"]\n[checks.e2e]\nci = { workflow = \".github/workflows/ci.yml\" }\n",
        )
        .unwrap();
        assert_eq!(
            specs(&policy),
            vec![
                Spec {
                    id: "fmt".into(),
                    argv: vec!["cargo".into(), "fmt".into()],
                    timeout: Duration::from_secs(jtac_policy::DEFAULT_TIMEOUT_SECS),
                    env: BTreeMap::new(),
                    before_env: BTreeMap::new(),
                },
                Spec {
                    id: "test".into(),
                    argv: vec!["cargo".into(), "test".into()],
                    timeout: Duration::from_secs(5),
                    env: BTreeMap::from([("A".into(), "1".into())]),
                    before_env: BTreeMap::new(),
                },
            ]
        );
    }

    #[test]
    fn on_main_before_env_is_set_over_env_with_base_and_head_filled() {
        let policy = jtac_policy::parse(
            "version = 3\n[checks.web]\nrun = [\"nx\"]\nenv = { A = \"1\", NX_BASE = \"main\" }\n\
             before_env = { NX_BASE = \"{base}\", RANGE = \"{base}...{head}\" }\n",
        )
        .unwrap();
        let on_main = specs(&policy)[0].before("b1", "h2");
        let want = [("A", "1"), ("NX_BASE", "b1"), ("RANGE", "b1...h2")];
        let want: BTreeMap<String, String> = want
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect();
        assert_eq!((on_main.env, on_main.before_env.len()), (want, 0));
    }
}
