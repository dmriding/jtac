//! What a check's pass stands for (DESIGN.md section 10.4): every file of a tree, or the files
//! the check reads. Pure: the tree's listing comes in as bytes.

use jtac_core::{GitOid, Sha256Digest};
use jtac_policy::Reads;
use serde::{Deserialize, Serialize};

/// The files a pass holds for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Files {
    /// Every file of this tree.
    Tree(GitOid),
    /// The files the check's `reads` list gives it, each by mode, content and path.
    Read(Sha256Digest),
}

/// What check `id` reads of `tree`, whose `git ls-tree -r -z` is `listing`, and which patterns
/// of its list match nothing there. With one that does, the check reads every file: a
/// misspelled pattern would keep a pass the files it meant no longer earn
/// (`a_pattern_that_matches_nothing_makes_the_check_read_every_file`).
///
/// Under a policy with any list no pass is the tree's, which is the one CI takes: a check may
/// read what another left outside the tree, and a list can have skipped that other
/// (`ci_takes_no_pass_from_the_files_a_check_reads`).
pub fn files(reads: &Reads, id: &str, tree: GitOid, listing: &[u8]) -> (Files, Vec<usize>) {
    if !reads.any() {
        return (Files::Tree(tree), Vec::new());
    }
    let every = || Files::Read(Sha256Digest::of(listing));
    let Some(list) = reads.list(id) else {
        return (every(), Vec::new());
    };
    let mut live = vec![false; list.len()];
    let mut read = Vec::new();
    for entry in listing.split_inclusive(|b| *b == 0) {
        let path = entry.splitn(2, |b| *b == b'\t').nth(1).unwrap_or_default();
        let path = String::from_utf8_lossy(path.strip_suffix(&[0]).unwrap_or(path));
        for index in list.matching(&path) {
            live[index] = true;
        }
        if reads.reads(id, &path) {
            read.extend_from_slice(entry);
        }
    }
    let dead: Vec<usize> = (0..live.len()).filter(|i| !live[*i]).collect();
    let read = if dead.is_empty() {
        Files::Read(Sha256Digest::of(&read))
    } else {
        every()
    };
    (read, dead)
}

#[cfg(test)]
mod tests {
    use super::*;

    const POLICY: &str = "version = 3\n\
        [checks.web]\nrun = [\"x\"]\nreads = [\"web/**\", \"lock\"]\n\
        [checks.api]\nrun = [\"x\"]\nreads = [\"api/**\"]\n\
        [checks.gone]\nrun = [\"x\"]\nreads = [\"api/**\", \"wbe/**\"]\n\
        [checks.all]\nrun = [\"x\"]\n\
        [files]\nunchecked = [\"**/*.md\"]\n";

    fn reads() -> Reads {
        jtac_policy::parse(POLICY)
            .unwrap()
            .matchers()
            .unwrap()
            .reads
    }

    fn tree() -> GitOid {
        GitOid::EMPTY_TREE_SHA1.parse().unwrap()
    }

    fn listing(rows: &[(&str, &str)]) -> Vec<u8> {
        rows.iter()
            .flat_map(|(meta, path)| format!("{meta}\t{path}\0").into_bytes())
            .collect()
    }

    const BASE: &[(&str, &str)] = &[
        ("100644 blob aa", "a.md"),
        ("100644 blob aa", "api/a.ts"),
        ("100644 blob aa", "lock"),
        ("100644 blob aa", "web/a.ts"),
        ("100644 blob aa", "web/b.ts"),
    ];

    fn web(rows: &[(&str, &str)]) -> Files {
        of("web", &listing(rows))
    }

    fn of(id: &str, rows: &[u8]) -> Files {
        files(&reads(), id, tree(), rows).0
    }

    #[test]
    fn a_pass_holds_until_a_file_the_check_reads_changes() {
        let base = web(BASE);
        assert!(matches!(base, Files::Read(_)));
        let with = |at: usize, row| {
            let mut rows = BASE.to_vec();
            rows[at] = row;
            web(&rows)
        };
        let kept = [
            ("docs", with(0, ("100644 blob bb", "a.md"))),
            (
                "another check's file",
                with(1, ("100644 blob bb", "api/a.ts")),
            ),
            (
                "another check's file renamed",
                with(1, ("100644 blob aa", "api/z.ts")),
            ),
        ];
        for (name, got) in kept {
            assert_eq!(got, base, "{name}");
        }
        let lost = [
            ("content", with(3, ("100644 blob bb", "web/a.ts"))),
            ("mode", with(3, ("100755 blob aa", "web/a.ts"))),
            ("rename", with(3, ("100644 blob aa", "web/z.ts"))),
            ("lockfile", with(2, ("100644 blob bb", "lock"))),
            (
                "a file no list names",
                with(0, ("100644 blob aa", "new.ts")),
            ),
            (
                "a symlink put in its place",
                with(3, ("120000 blob aa", "web/a.ts")),
            ),
        ];
        for (name, got) in lost {
            assert_ne!(got, base, "{name}");
        }
        let deleted: Vec<_> = BASE.iter().filter(|r| r.1 != "web/b.ts").copied().collect();
        assert_ne!(web(&deleted), base, "deleted");
    }

    #[test]
    fn a_pattern_that_matches_nothing_makes_the_check_read_every_file() {
        let all = files(&reads(), "all", tree(), &listing(BASE)).0;
        let got = files(&reads(), "gone", tree(), &listing(BASE));
        assert_eq!(got, (all, vec![1]));
        let got = files(&reads(), "web", tree(), b"");
        assert_eq!(got.1, [0, 1]);
    }

    #[test]
    fn a_check_with_no_list_reads_every_file() {
        let all = |rows: &[(&str, &str)]| files(&reads(), "all", tree(), &listing(rows));
        let (base, dead) = all(BASE);
        assert!(matches!(base, Files::Read(_)) && dead.is_empty());
        let mut docs = BASE.to_vec();
        docs[0] = ("100644 blob bb", "a.md");
        assert_ne!(all(&docs).0, base);
    }

    #[test]
    fn under_a_policy_with_no_list_a_pass_is_the_trees() {
        let policy = jtac_policy::parse("version = 3\n[checks.all]\nrun = [\"x\"]\n").unwrap();
        let reads = policy.matchers().unwrap().reads;
        let got = files(&reads, "all", tree(), b"");
        assert_eq!(got, (Files::Tree(tree()), vec![]));
    }

    /// One that no list names.
    #[test]
    fn a_path_that_is_not_utf_8_is_read_by_every_check() {
        let mut odd = listing(BASE);
        let base = web(BASE);
        odd.extend_from_slice(b"100644 blob aa\t\xff.ts\0");
        assert_ne!(files(&reads(), "web", tree(), &odd).0, base);
        assert_ne!(of("api", &odd), of("api", &listing(BASE)));
    }

    #[test]
    fn a_path_that_is_not_utf_8_under_a_list_is_that_checks_alone() {
        let mut odd = listing(BASE);
        odd.extend_from_slice(b"100644 blob aa\tweb/\xff.ts\0");
        assert_ne!(of("web", &odd), web(BASE));
        assert_eq!(of("api", &odd), of("api", &listing(BASE)));
    }
}
