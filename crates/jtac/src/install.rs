//! Whether this work tree ran the install its policy names (DESIGN.md sections 10.4 and
//! 11.11). Until it has, no check runs here: each would fail for want of it, and that failure
//! is not the change's.

use std::path::Path;

use jtac_policy::Policy;

use crate::output::plain;
use crate::reason::shown;
use crate::refuse::Refusal;

/// The install a work tree has not run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uninstalled {
    /// What it makes that the tree lacks, as the policy spells it.
    pub absent: Vec<String>,
    /// The command that makes it, as a person pastes it.
    pub run: String,
}

/// What `policy`'s install makes that the work tree at `root` lacks; `None` where it lacks
/// nothing or the policy names no install.
pub fn uninstalled(root: &Path, policy: &Policy) -> Option<Uninstalled> {
    let install = policy.install.as_ref()?;
    let absent = install.absent(|path| root.join(path).exists());
    (!absent.is_empty()).then(|| Uninstalled {
        absent,
        run: shown(&install.run),
    })
}

impl Uninstalled {
    /// What is missing, as a clause.
    pub fn what(&self) -> String {
        let named: Vec<String> = (self.absent.iter())
            .map(|p| format!("`{}`", plain(p)))
            .collect();
        format!(
            "{} is not in this work tree, so the install has not run here",
            named.join(", ")
        )
    }

    /// The next step; `ci` where the gate can be a CI job's step, so the command to run again
    /// is the caller's (`the_pull_request_job_runs_no_check_where_the_install_has_not_run`). A
    /// path made by hand is the predictable dodge.
    pub fn how(&self, ci: bool) -> String {
        let then = match ci {
            true => "this jtac command again; in a CI job, that is a step before jtac's",
            false => "`jtac check`",
        };
        format!(
            "Run `{}` in this work tree, then {then}. Not a path made by hand: it only hides \
             that the install never ran.",
            plain(&self.run)
        )
    }

    /// The refusal to run checks here.
    pub fn refusal(&self, ci: bool) -> Refusal {
        Refusal::new(format!("no check ran: {}.", self.what()), WHY, self.how(ci))
    }
}

/// Why a check does not run before the install.
pub const WHY: &str = "Each check would fail for want of what the install makes, for a reason \
                       that is not the change's, and the gate would call that the change's \
                       failure.";

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(install: &str) -> Policy {
        jtac_policy::parse(&format!("version = 3\n{install}")).unwrap()
    }

    #[test]
    fn a_tree_lacks_the_install_until_every_path_it_makes_is_there() {
        let repo = jtac_testkit::Repo::empty();
        let dir = repo.path();
        let p = policy(
            "[install]\nrun = [\"pnpm\", \"install\"]\nmakes = [\"node_modules\", \"web/.venv\"]",
        );
        let none = uninstalled(dir, &p).unwrap();
        assert_eq!(none.absent, ["node_modules", "web/.venv"]);
        assert_eq!(none.run, "pnpm install");
        std::fs::create_dir(dir.join("node_modules")).unwrap();
        assert_eq!(uninstalled(dir, &p).unwrap().absent, ["web/.venv"]);
        std::fs::create_dir_all(dir.join("web/.venv")).unwrap();
        assert_eq!(uninstalled(dir, &p), None);
        assert_eq!(uninstalled(dir, &policy("")), None);
    }

    #[test]
    fn the_refusal_names_what_is_missing_why_and_the_install_to_run() {
        let u = Uninstalled {
            absent: vec!["node_modules".into(), "a\u{1b}b".into()],
            run: "pnpm install --frozen-lockfile".into(),
        };
        let machine = u.refusal(false);
        assert!(
            machine.what.contains("`node_modules`, `a b`"),
            "{}",
            machine.what
        );
        assert!(machine.why.contains("not the change's"), "{}", machine.why);
        assert!(
            (machine.how).starts_with(
                "Run `pnpm install --frozen-lockfile` in this work tree, then `jtac check`. \
                 Not a path made by hand"
            ),
            "{}",
            machine.how
        );
        assert!(!machine.how.contains("CI job"), "{}", machine.how);
        let ci = u.refusal(true);
        assert!(
            ci.how.contains(
                "then this jtac command again; in a CI job, that is a step before jtac's."
            ),
            "{}",
            ci.how
        );
        assert!(!ci.how.contains("`jtac check`"), "{}", ci.how);
    }
}
