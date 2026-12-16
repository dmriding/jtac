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

    /// What a tree with `runner`'s lockfile installs with, where `text` reads a root-level
    /// file: the command its CI runs, which never writes the lockfile. None for npm with no
    /// lockfile, since `npm install` would write one. Yarn 2 and later is told by
    /// `.yarnrc.yml` or its lockfile's `__metadata:`; it may make no `node_modules`.
    pub fn for_tree(runner: Runner, text: &dyn Fn(&str) -> Option<String>) -> Option<Self> {
        let berry = || {
            text(".yarnrc.yml").is_some()
                || text("yarn.lock").is_some_and(|t| t.contains("__metadata:"))
        };
        let (run, makes): (&[&str], &str) = match runner {
            Runner::Pnpm => (&["pnpm", "install", "--frozen-lockfile"], "node_modules"),
            Runner::Yarn if berry() => (
                &["yarn", "install", "--immutable"],
                ".yarn/install-state.gz",
            ),
            Runner::Yarn => (&["yarn", "install", "--frozen-lockfile"], "node_modules"),
            Runner::Bun => (&["bun", "install", "--frozen-lockfile"], "node_modules"),
            Runner::Npm if text("package-lock.json").is_some() => (&["npm", "ci"], "node_modules"),
            Runner::Npm => return None,
        };
        Some(Self {
            run: run.iter().map(|s| (*s).to_owned()).collect(),
            makes: vec![makes.to_owned()],
        })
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

    /// Root-level files and their text.
    type Tree<'a> = &'a [(&'a str, &'a str)];
    /// The install's argv, joined, and what it makes.
    type Want<'a> = Option<(&'a str, &'a str)>;

    #[test]
    fn the_install_for_a_tree_is_the_one_that_never_writes_its_lockfile() {
        let berry = "# yarn install\n\n__metadata:\n  version: 8\n";
        let classic = "# yarn lockfile v1\n\n";
        let immutable = ("yarn install --immutable", ".yarn/install-state.gz");
        let frozen = |runner| {
            (
                format!("{runner} install --frozen-lockfile"),
                "node_modules",
            )
        };
        let (pnpm, yarn, bun) = (frozen("pnpm"), frozen("yarn"), frozen("bun"));
        let rows: [(Runner, Tree, Want); 7] = [
            (Runner::Pnpm, &[], Some((&pnpm.0, pnpm.1))),
            (
                Runner::Yarn,
                &[(".yarnrc.yml", ""), ("yarn.lock", classic)],
                Some(immutable),
            ),
            (Runner::Yarn, &[("yarn.lock", berry)], Some(immutable)),
            (
                Runner::Yarn,
                &[("yarn.lock", classic)],
                Some((&yarn.0, yarn.1)),
            ),
            (Runner::Bun, &[], Some((&bun.0, bun.1))),
            (
                Runner::Npm,
                &[("package-lock.json", "{}")],
                Some(("npm ci", "node_modules")),
            ),
            (Runner::Npm, &[], None),
        ];
        for (runner, files, want) in rows {
            let text = |n: &str| {
                files
                    .iter()
                    .find(|(f, _)| *f == n)
                    .map(|(_, t)| (*t).to_owned())
            };
            let got = Install::for_tree(runner, &text);
            let run = got.as_ref().map(|i| i.run.join(" "));
            assert_eq!(run.as_deref(), want.map(|w| w.0), "{runner:?} {files:?}");
            let makes = got.as_ref().map(|i| i.makes.join(" "));
            assert_eq!(makes.as_deref(), want.map(|w| w.1), "{runner:?} {files:?}");
        }
    }
}
