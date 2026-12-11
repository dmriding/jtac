//! Which files a check reads (DESIGN.md section 10.4). A file no list names belongs to every
//! check, so a list that forgets one costs a run and never a pass nobody earned
//! (`a_file_no_list_names_belongs_to_every_check`).

use std::collections::BTreeMap;

use crate::check::Source;
use crate::error::PolicyError;
use crate::glob::{Matcher, policy_matcher, unmatchable};
use crate::schema::Policy;

/// Every `reads` list of a policy and its `files.unchecked`, compiled.
#[derive(Clone, Debug)]
pub struct Reads {
    lists: BTreeMap<String, Matcher>,
    claimed: Matcher,
    unchecked: Matcher,
}

/// Whether `pattern` says whose its files are: its first component is spelled out. One that
/// opens with a wildcard says what kind of file it wants, so a linter's `**/*.ts` takes no
/// file off another check (`a_pattern_that_opens_with_a_wildcard_claims_no_file`).
fn claims(pattern: &str) -> bool {
    let first = pattern.split('/').next().unwrap_or(pattern);
    !first.contains(['*', '?'])
}

impl Reads {
    pub(crate) fn of(policy: &Policy) -> Result<Self, PolicyError> {
        let compile = |key: String, globs: &[String]| policy_matcher(&key, globs, unmatchable);
        let mut lists = BTreeMap::new();
        let mut claimed = Vec::new();
        for (id, check) in &policy.checks {
            if let Source::Run { reads: Some(r), .. } = &check.source {
                lists.insert(id.clone(), compile(format!("checks.{id}.reads"), r)?);
                claimed.extend(r.iter().filter(|p| claims(p)).cloned());
            }
        }
        Ok(Self {
            lists,
            claimed: compile("checks.*.reads".to_owned(), &claimed)?,
            unchecked: compile("files.unchecked".to_owned(), &policy.files.unchecked)?,
        })
    }

    /// The list of check `id`; `None` when it reads every file.
    pub fn list(&self, id: &str) -> Option<&Matcher> {
        self.lists.get(id)
    }

    /// Whether any check has a list.
    pub fn any(&self) -> bool {
        !self.lists.is_empty()
    }

    /// Whether check `id` reads `path`.
    pub fn reads(&self, id: &str, path: &str) -> bool {
        self.list(id)
            .is_none_or(|own| own.is_match(path) || self.unnamed(path))
    }

    fn unnamed(&self, path: &str) -> bool {
        !self.unchecked.is_match(path) && !self.claimed.is_match(path)
    }
}

#[cfg(test)]
mod tests {
    use crate::parse::parse;

    const WEB: &str = "[checks.web]\nrun = [\"x\"]\nreads = [\"web/**\", \"shared/**\"]\n";
    const API: &str = "[checks.api]\nrun = [\"x\"]\nreads = [\"api/**\", \"shared/**\"]\n";
    const ALL: &str = "[checks.all]\nrun = [\"x\"]\n";

    #[test]
    fn a_file_no_list_names_belongs_to_every_check() {
        let text = format!("version = 3\n{WEB}{API}{ALL}[files]\nunchecked = [\"**/*.md\"]");
        let reads = parse(&text).unwrap().matchers().unwrap().reads;
        let table: &[(&str, &[&str])] = &[
            ("web/a.ts", &["all", "web"]),
            ("api/a.ts", &["all", "api"]),
            ("shared/a.ts", &["all", "api", "web"]),
            ("new-dir/a.ts", &["all", "api", "web"]),
            ("package.json", &["all", "api", "web"]),
            ("docs/a.md", &["all"]),
            ("web/README.md", &["all", "web"]),
        ];
        for (path, want) in table {
            let got: Vec<&str> = ["all", "api", "web"]
                .into_iter()
                .filter(|id| reads.reads(id, path))
                .collect();
            assert_eq!(got, *want, "{path}");
        }
        assert!(reads.list("all").is_none() && reads.list("web").is_some());
    }

    #[test]
    fn a_pattern_that_opens_with_a_wildcard_claims_no_file() {
        let table: &[(&str, &str, bool)] = &[
            ("**/*.ts", "lib/a.ts", true),
            ("**", "lib/a.ts", true),
            ("*", "lib/a.ts", true),
            ("l*/**", "lib/a.ts", true),
            ("?ib/**", "lib/a.ts", true),
            ("lib/**", "lib/a.ts", false),
            ("lib/*.ts", "lib/a.ts", false),
            ("package.json", "package.json", false),
        ];
        for (pattern, path, web_reads) in table {
            let lint = format!("[checks.lint]\nrun = [\"x\"]\nreads = [\"{pattern}\"]\n");
            let policy = parse(&format!("version = 3\n{WEB}{lint}")).unwrap();
            let reads = policy.matchers().unwrap().reads;
            assert!(reads.reads("lint", path), "{pattern}");
            assert_eq!(reads.reads("web", path), *web_reads, "{pattern}");
        }
    }

    /// Section 10.4's example, so the design and the reader cannot drift.
    #[test]
    fn the_design_example_parses() {
        let design = include_str!("../../../DESIGN.md");
        let section = &design[design.find("### 10.4 ").expect("10.4 exists")..];
        let body = &section[section.find("```toml\n").expect("a toml block") + 8..];
        let policy = parse(&body[..body.find("```").expect("it closes")]).unwrap();
        assert!(policy.matchers().unwrap().reads.list("web").is_some());
        assert!(!policy.files.unchecked.is_empty());
    }
}
