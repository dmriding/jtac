//! The check cache: key, hit construction, and the one rule for what is stored
//! (DESIGN.md section 11.1). Backends implement `Cache`; `jtac-store` holds the file-backed one.

use std::collections::BTreeMap;

use jtac_core::{
    Body, CanonicalError, CheckBody, GitOid, Node, Outcome, Sha256Digest, Ts, canonical_digest,
};
use serde::{Deserialize, Serialize};

use crate::files::Files;

/// How long a pass on the files a check reads stands. A file list says nothing of the clock,
/// the network or the machine, so a check that depends on one of them is asked again.
pub(crate) const MAX_AGE_SECS: i64 = 7 * 86_400;

/// What a cached check result is keyed on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CacheKey {
    /// The files the check read.
    pub files: Files,
    /// Hash of the resolved policy.
    pub policy: Sha256Digest,
    /// The check id.
    pub id: String,
    /// What the tool's version probe printed; empty when it printed nothing, and then no pass is
    /// kept or taken.
    pub tool_version: String,
}

impl CacheKey {
    /// Whether `node` is a fresh pass of this check, under this policy, by a known tool. A
    /// node holds its tree and not the files its check read, so those are the entry's to say.
    fn names(&self, node: &Node) -> bool {
        let Body::Check(body) = &node.body else {
            return false;
        };
        let tree = match self.files {
            Files::Tree(tree) => tree == node.tree,
            Files::Read(_) => true,
        };
        tree && node.policy == self.policy
            && body.id == self.id
            && body.outcome == Outcome::Pass
            && body.cached_from.is_none()
            && body.tool_version == self.tool_version
            && !body.tool_version.is_empty()
    }

    /// One name per check, files and policy, usable as a file name. The tool version is a test
    /// on the entry, not part of the name, so a failure whose probe printed nothing still ends
    /// the pass (`a_run_that_did_not_pass_ends_the_kept_pass`).
    pub fn name(&self) -> Result<Sha256Digest, CanonicalError> {
        canonical_digest(&(&self.files, &self.policy, &self.id))
    }
}

/// One kept pass, and what it was kept under.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Its key, whose name the entry is under.
    pub key: CacheKey,
    /// The node.
    pub node: Node,
}

/// Where cached check nodes live. `store` and `lookup` are the only callers that decide.
pub trait Cache {
    /// The entry under `name`, if any. One that cannot be read is a miss.
    fn get(&self, name: &Sha256Digest) -> Option<Entry>;
    /// Keep `entry` under `name`. A write that fails is an error, so a full disk is loud
    /// instead of a silent rerun forever.
    fn put(&mut self, name: Sha256Digest, entry: Entry) -> Result<(), CacheError>;
    /// Drop the entry under `name`, if any.
    fn remove(&mut self, name: &Sha256Digest) -> Result<(), CacheError>;
}

/// Why a cache could not store or look up a node.
#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    /// The node has no canonical form.
    #[error(transparent)]
    Canonical(#[from] CanonicalError),
    /// The backend could not write.
    #[error("could not write the check cache at {path}: {source}")]
    Io {
        /// The file.
        path: std::path::PathBuf,
        /// The OS error.
        source: std::io::Error,
    },
}

/// A cache that forgets at exit. Tests and `--preview` use it.
#[derive(Debug, Default)]
pub struct MemoryCache(BTreeMap<Sha256Digest, Entry>);

impl Cache for MemoryCache {
    fn get(&self, name: &Sha256Digest) -> Option<Entry> {
        self.0.get(name).cloned()
    }

    fn put(&mut self, name: Sha256Digest, entry: Entry) -> Result<(), CacheError> {
        self.0.insert(name, entry);
        Ok(())
    }

    fn remove(&mut self, name: &Sha256Digest) -> Result<(), CacheError> {
        self.0.remove(name);
        Ok(())
    }
}

/// Keep `node` under `key` when it is the fresh pass `key` names. Returns whether it was kept.
pub fn store(cache: &mut dyn Cache, key: &CacheKey, node: &Node) -> Result<bool, CacheError> {
    if !key.names(node) {
        return Ok(false);
    }
    let entry = Entry {
        key: key.clone(),
        node: node.clone(),
    };
    cache.put(key.name()?, entry)?;
    Ok(true)
}

/// End the pass kept under `key` when `node`, a run under it, did not pass.
pub fn disprove(cache: &mut dyn Cache, key: &CacheKey, node: &Node) -> Result<(), CacheError> {
    match &node.body {
        Body::Check(b) if b.outcome != Outcome::Pass => cache.remove(&key.name()?),
        _ => Ok(()),
    }
}

/// The cached node for `key`, re-issued on `tree` at `now` as a hit. An entry that is not the
/// fresh pass `key` names, or is too old, is ignored, so a wrong file under a cache name yields
/// a rerun, not a pass.
pub fn lookup(
    cache: &dyn Cache,
    key: &CacheKey,
    tree: GitOid,
    now: Ts,
) -> Result<Option<Node>, CacheError> {
    let stands = |e: &Entry| {
        let age = now.timestamp().as_second() - e.node.ts.timestamp().as_second();
        let fresh = matches!(key.files, Files::Tree(_)) || (0..=MAX_AGE_SECS).contains(&age);
        e.key == *key && key.names(&e.node) && fresh
    };
    match cache.get(&key.name()?).filter(stands) {
        Some(e) => Ok(Some(hit(&e.node, tree, now)?)),
        None => Ok(None),
    }
}

// Wall time is zero because nothing ran. Only `lookup` calls this, with a check node.
fn hit(original: &Node, tree: GitOid, now: Ts) -> Result<Node, CanonicalError> {
    let body = match &original.body {
        Body::Check(body) => CheckBody {
            duration_ms: 0,
            cached_from: Some(original.id()?),
            ..body.clone()
        },
        _ => unreachable!("lookup hands hit a check node"),
    };
    Ok(Node {
        tree,
        policy: original.policy,
        ts: now,
        body: Body::Check(body),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jtac_core::Capture;

    const EMPTY: &str = "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    const POLICY: &str = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
    const TS: &str = "2026-10-10T18:30:00Z";
    const LATER: &str = "2026-10-11T18:30:00Z";
    const OTHER_TREE: &str = "sha1:0000000000000000000000000000000000000001";

    fn check(outcome: Outcome, tool_version: &str) -> Node {
        let empty = Capture {
            sha: EMPTY.parse().unwrap(),
            bytes: 0,
            truncated: false,
        };
        Node {
            tree: GitOid::EMPTY_TREE_SHA1.parse().unwrap(),
            policy: POLICY.parse().unwrap(),
            ts: TS.parse().unwrap(),
            body: Body::Check(CheckBody {
                id: "test".into(),
                argv: vec!["cargo".into(), "test".into()],
                tool_version: tool_version.into(),
                exit: 0,
                outcome,
                stdout: empty.clone(),
                stderr: empty,
                duration_ms: 1234,
                cached_from: None,
            }),
        }
    }

    fn key(node: &Node) -> CacheKey {
        let Body::Check(b) = &node.body else {
            unreachable!()
        };
        CacheKey {
            files: Files::Tree(node.tree),
            policy: node.policy,
            id: b.id.clone(),
            tool_version: b.tool_version.clone(),
        }
    }

    #[test]
    fn only_a_fresh_pass_with_a_tool_version_is_stored() {
        let pass = check(Outcome::Pass, "1.98.0");
        let hit_node = hit(&pass, pass.tree, TS.parse().unwrap()).unwrap();
        let rows = [
            ("pass", check(Outcome::Pass, "1.98.0"), true),
            ("fail", check(Outcome::Fail, "1.98.0"), false),
            ("error", check(Outcome::Error, "1.98.0"), false),
            ("skipped", check(Outcome::Skipped, "1.98.0"), false),
            ("no tool version", check(Outcome::Pass, ""), false),
            ("already a hit", hit_node, false),
        ];
        for (name, node, want) in rows {
            let mut cache = MemoryCache::default();
            assert_eq!(
                store(&mut cache, &key(&node), &node).unwrap(),
                want,
                "{name}"
            );
            assert_eq!(cache.0.len(), usize::from(want), "{name}");
        }
    }

    /// Otherwise the next plain `check` takes the pass a `--fresh` one just disproved.
    #[test]
    fn a_run_that_did_not_pass_ends_the_kept_pass() {
        let pass = check(Outcome::Pass, "1.98.0");
        let rows = [
            (Outcome::Pass, "1.98.0", true),
            (Outcome::Fail, "1.98.0", false),
            (Outcome::Error, "1.98.0", false),
            (Outcome::Skipped, "1.98.0", false),
            (Outcome::Fail, "", false),
            (Outcome::Fail, "2.0.0", false),
        ];
        for (outcome, version, stands) in rows {
            let mut cache = MemoryCache::default();
            store(&mut cache, &key(&pass), &pass).unwrap();
            let run = check(outcome, version);
            disprove(&mut cache, &key(&run), &run).unwrap();
            let hit = lookup(&cache, &key(&pass), pass.tree, pass.ts).unwrap();
            assert_eq!(hit.is_some(), stands, "{outcome:?} {version:?}");
        }
    }

    #[test]
    fn lookup_reissues_the_stored_pass_at_now_pointing_back() {
        let original = check(Outcome::Pass, "1.98.0");
        let mut cache = MemoryCache::default();
        store(&mut cache, &key(&original), &original).unwrap();
        let now: Ts = LATER.parse().unwrap();
        let got = lookup(&cache, &key(&original), original.tree, now)
            .unwrap()
            .unwrap();
        assert_eq!(got.ts, now);
        assert_eq!((got.tree, got.policy), (original.tree, original.policy));
        let (Body::Check(g), Body::Check(o)) = (&got.body, &original.body) else {
            unreachable!()
        };
        assert_eq!(g.cached_from, Some(original.id().unwrap()));
        assert_eq!(g.duration_ms, 0);
        assert_eq!(
            (&g.id, &g.argv, &g.tool_version, g.exit),
            (&o.id, &o.argv, &o.tool_version, o.exit)
        );
        assert_ne!(got.id().unwrap(), original.id().unwrap());
    }

    #[test]
    fn a_pass_on_the_files_a_check_reads_is_reissued_on_another_tree() {
        let original = check(Outcome::Pass, "1.98.0");
        let key = CacheKey {
            files: Files::Read(Sha256Digest::of(b"its files")),
            ..key(&original)
        };
        let mut cache = MemoryCache::default();
        assert!(store(&mut cache, &key, &original).unwrap());
        let now: Ts = LATER.parse().unwrap();
        let other: GitOid = OTHER_TREE.parse().unwrap();
        let got = lookup(&cache, &key, other, now).unwrap().unwrap();
        let Body::Check(body) = &got.body else {
            unreachable!()
        };
        assert_eq!(got.tree, other);
        assert_eq!(body.cached_from, Some(original.id().unwrap()));
        let changed = CacheKey {
            files: Files::Read(Sha256Digest::of(b"its files, edited")),
            ..key
        };
        assert!(lookup(&cache, &changed, other, now).unwrap().is_none());
    }

    #[test]
    fn a_pass_on_the_files_a_check_reads_stands_seven_days_and_one_on_the_tree_stands() {
        let original = check(Outcome::Pass, "1.98.0");
        let on_tree = key(&original);
        let on_files = CacheKey {
            files: Files::Read(Sha256Digest::of(b"its files")),
            ..on_tree.clone()
        };
        let mut cache = MemoryCache::default();
        for key in [&on_tree, &on_files] {
            store(&mut cache, key, &original).unwrap();
        }
        let rows = [
            ("2026-10-10T18:29:59Z", false),
            (TS, true),
            ("2026-10-17T18:30:00Z", true),
            ("2026-10-17T18:30:01Z", false),
        ];
        for (now, want) in rows {
            let now: Ts = now.parse().unwrap();
            let hit = |key| lookup(&cache, key, original.tree, now).unwrap().is_some();
            assert_eq!((hit(&on_tree), hit(&on_files)), (true, want), "{now}");
        }
    }

    #[test]
    fn lookup_misses_on_any_key_change_or_a_wrong_node_under_the_name() {
        let original = check(Outcome::Pass, "1.98.0");
        let mut cache = MemoryCache::default();
        let base = key(&original);
        store(&mut cache, &base, &original).unwrap();
        let now: Ts = LATER.parse().unwrap();
        let tree = original.tree;
        let rows = [
            (
                "other tool version",
                CacheKey {
                    tool_version: "1.99.0".into(),
                    ..base.clone()
                },
            ),
            (
                "other id",
                CacheKey {
                    id: "fmt".into(),
                    ..base.clone()
                },
            ),
            (
                "other tree",
                CacheKey {
                    files: Files::Tree(OTHER_TREE.parse().unwrap()),
                    ..base.clone()
                },
            ),
            (
                "its files alone, of a pass on the tree",
                CacheKey {
                    files: Files::Read(Sha256Digest::of(b"its files")),
                    ..base.clone()
                },
            ),
            (
                "other policy",
                CacheKey {
                    policy: Sha256Digest::of(b"other"),
                    ..base.clone()
                },
            ),
        ];
        for (name, key) in rows {
            assert!(lookup(&cache, &key, tree, now).unwrap().is_none(), "{name}");
        }
        let mut under = |key: &CacheKey, node: Node| {
            let key = key.clone();
            cache
                .put(base.name().unwrap(), Entry { key, node })
                .unwrap();
            lookup(&cache, &base, tree, now).unwrap()
        };
        assert!(
            under(&base, check(Outcome::Fail, "1.98.0")).is_none(),
            "fail under the name"
        );
        assert!(
            under(&base, check(Outcome::Pass, "1.99.0")).is_none(),
            "other version under the name"
        );
        let other_tree = Node {
            tree: OTHER_TREE.parse().unwrap(),
            ..original.clone()
        };
        assert!(
            under(&base, other_tree).is_none(),
            "other tree under the name"
        );
        let other_key = CacheKey {
            id: "fmt".into(),
            ..base.clone()
        };
        assert!(
            under(&other_key, original.clone()).is_none(),
            "other key under the name"
        );
        assert!(under(&base, original).is_some(), "its own pass again");
    }
}
