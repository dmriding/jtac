//! `[install]`, policy version 3 (DESIGN.md section 10.4): the step a fresh work tree needs
//! before a check can say anything about a change, and the paths that show it has run.

use serde::{Deserialize, Serialize};

use crate::Runner;

/// How a work tree gets what its checks need.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Install {
    /// The argv that installs. No shell.
    pub run: Vec<String>,
    /// Paths from the root that exist once `run` has run here, such as `node_modules`.
    pub makes: Vec<String>,
}

impl Install {
    /// The paths of `makes` this work tree lacks, where `here` says whether one exists.
    pub fn absent(&self, here: impl Fn(&str) -> bool) -> Vec<String> {
        (self.makes.iter()).filter(|p| !here(p)).cloned().collect()
    }

    /// What a tree with `runner`'s lockfile installs with, where `file` says whether a
    /// root-level name is a file: the command its CI runs, which never writes the lockfile.
    pub fn for_tree(runner: Runner, file: &dyn Fn(&str) -> bool) -> Self {
        let (run, makes): (&[&str], &str) = match runner {
            Runner::Pnpm => (&["pnpm", "install", "--frozen-lockfile"], "node_modules"),
            Runner::Yarn if file(".yarnrc.yml") => (
                &["yarn", "install", "--immutable"],
                ".yarn/install-state.gz",
            ),
            Runner::Yarn => (&["yarn", "install", "--frozen-lockfile"], "node_modules"),
            Runner::Bun => (&["bun", "install", "--frozen-lockfile"], "node_modules"),
            Runner::Npm if file("package-lock.json") => (&["npm", "ci"], "node_modules"),
            Runner::Npm => (&["npm", "install"], "node_modules"),
        };
        Self {
            run: run.iter().map(|s| (*s).to_owned()).collect(),
            makes: vec![makes.to_owned()],
        }
    }
}

/// Why `path` cannot be one of `makes`: it is read from the root on every platform, so it is
/// `/`-separated and names one place.
pub(crate) fn not_a_path(path: &str) -> Option<&'static str> {
    if path.starts_with('/') || path.contains('\\') || path.contains(':') {
        return Some("a path from the root, `/`-separated, with no drive or leading `/`");
    }
    if path.split('/').any(|c| matches!(c, "" | "." | "..")) {
        return Some("a path that names one place: no empty, `.` or `..` part");
    }
    if path.contains(['*', '?', '[', ']', '{', '}']) {
        return Some("a path, not a glob: jtac looks for that one file or directory");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_that_names_one_place_under_the_root_is_the_only_one_taken() {
        for good in [
            "node_modules",
            ".venv",
            ".yarn/install-state.gz",
            "web/node_modules",
        ] {
            assert_eq!(not_a_path(good), None, "{good}");
        }
        for bad in [
            "",
            "/node_modules",
            "C:/x",
            "a\\b",
            "a//b",
            "./x",
            "x/.",
            "a/../b",
            "..",
            "node_*",
            "a?",
            "[ab]",
            "{a,b}",
        ] {
            assert!(not_a_path(bad).is_some(), "{bad:?} was taken");
        }
    }

    #[test]
    fn absent_names_each_path_the_tree_lacks_in_policy_order() {
        let install = Install {
            run: vec!["x".into()],
            makes: vec!["b".into(), "a".into(), "c".into()],
        };
        assert_eq!(install.absent(|p| p == "a"), ["b", "c"]);
        assert!(install.absent(|_| true).is_empty());
    }

    #[test]
    fn the_install_for_a_tree_is_the_one_that_never_writes_its_lockfile() {
        let frozen = "--frozen-lockfile";
        let rows = [
            (
                Runner::Pnpm,
                None,
                ["pnpm", "install", frozen],
                "node_modules",
            ),
            (
                Runner::Yarn,
                Some(".yarnrc.yml"),
                ["yarn", "install", "--immutable"],
                ".yarn/install-state.gz",
            ),
            (
                Runner::Yarn,
                None,
                ["yarn", "install", frozen],
                "node_modules",
            ),
            (
                Runner::Bun,
                None,
                ["bun", "install", frozen],
                "node_modules",
            ),
            (
                Runner::Npm,
                Some("package-lock.json"),
                ["npm", "ci", ""],
                "node_modules",
            ),
            (Runner::Npm, None, ["npm", "install", ""], "node_modules"),
        ];
        for (runner, there, run, makes) in rows {
            let install = Install::for_tree(runner, &|n| Some(n) == there);
            let run: Vec<&str> = run.into_iter().filter(|a| !a.is_empty()).collect();
            assert_eq!(install.run, run, "{runner:?}");
            assert_eq!(install.makes, [makes], "{runner:?}");
        }
    }
}
