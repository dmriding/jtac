//! What a push needs where one clone holds the policy and no commit does (DESIGN.md section
//! 11.11): nothing that leaves is a secret, and every check the change can break has passed.

/// What this machine can say of one check on the files a push changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// The change touches no file the check reads.
    Untouched,
    /// It passed on these files.
    Passed,
    /// It failed on these files.
    Failed,
    /// It failed on these files and on the ones the change started from.
    FailedBefore,
    /// It has not run on these files.
    Unproved,
    /// This machine cannot run it.
    Elsewhere,
}

impl Standing {
    /// As `--json` spells it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Untouched => "untouched",
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::FailedBefore => "failed_before",
            Self::Unproved => "unproved",
            Self::Elsewhere => "elsewhere",
        }
    }
}

/// One check of the clone's policy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    /// Its id.
    pub id: String,
    /// Whether a push needs it.
    pub required: bool,
    /// Where it stands.
    pub standing: Standing,
}

/// One thing that stops the push.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The secret at this index of the caller's list.
    Secret(usize),
    /// A check that failed.
    Failed(String),
    /// The checks that have not run.
    Unproved(Vec<String>),
    /// How many judgement calls nobody has said why of.
    Unsaid(usize),
}

/// What stops a push that carries `secrets` secrets and `unsaid` judgement calls with no
/// reason, worst first; nothing is a push that goes. A check this machine cannot run stops nothing and is never called passed: the caller says
/// so.
pub fn stops(secrets: usize, checks: &[Check], unsaid: usize) -> Vec<Stop> {
    let at = |standing: Standing| {
        checks
            .iter()
            .filter(move |c| c.required && c.standing == standing)
            .map(|c| c.id.clone())
    };
    let mut out: Vec<Stop> = (0..secrets).map(Stop::Secret).collect();
    out.extend(at(Standing::Failed).map(Stop::Failed));
    let unproved: Vec<String> = at(Standing::Unproved).collect();
    if !unproved.is_empty() {
        out.push(Stop::Unproved(unproved));
    }
    if unsaid > 0 {
        out.push(Stop::Unsaid(unsaid));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(id: &str, required: bool, standing: Standing) -> Check {
        Check {
            id: id.into(),
            required,
            standing,
        }
    }

    #[test]
    fn a_secret_a_failed_check_and_one_that_has_not_run_each_stop_a_push() {
        let rows = [
            (Standing::Untouched, vec![]),
            (Standing::Passed, vec![]),
            (Standing::Failed, vec![Stop::Failed("web".into())]),
            (Standing::FailedBefore, vec![]),
            (Standing::Unproved, vec![Stop::Unproved(vec!["web".into()])]),
            (Standing::Elsewhere, vec![]),
        ];
        for (standing, want) in rows {
            assert_eq!(stops(0, &[check("web", true, standing)], 0), want);
            assert_eq!(stops(0, &[check("web", false, standing)], 0), vec![]);
        }
        let all = [
            check("a", true, Standing::Unproved),
            check("b", true, Standing::Failed),
            check("c", true, Standing::Unproved),
        ];
        assert_eq!(
            stops(2, &all, 3),
            vec![
                Stop::Secret(0),
                Stop::Secret(1),
                Stop::Failed("b".into()),
                Stop::Unproved(vec!["a".into(), "c".into()]),
                Stop::Unsaid(3),
            ]
        );
    }
}
