//! What `jtac check` leaves in the store (DESIGN.md section 11.1 steps 6 and 7): nodes and
//! captures on every verdict, then the cache entries that name them, the signed root on a pass.

use jtac_checks::Cache;
use jtac_core::{Root, Sha256Digest};
use jtac_sign::{Identity, Namespace, sign};
use jtac_store::{Store, StoreError};

use crate::judge::Judged;
use crate::refuse::Refusal;

/// Keep the resolved policy (its name is the policy hash, what `replay` reads it by), every
/// capture and node, and only then each fresh pass in the cache, so an interrupted run never
/// leaves a cache entry whose evidence is missing.
pub fn evidence(
    store: &Store,
    policy: &[u8],
    j: &Judged,
    cache: &mut dyn Cache,
) -> Result<(), Refusal> {
    store.put_blob(policy).map_err(Refusal::store)?;
    for bytes in &j.captures {
        store.put_blob(bytes).map_err(Refusal::store)?;
    }
    for node in &j.nodes {
        store.put_node(node).map_err(Refusal::store)?;
    }
    for (key, node) in &j.keys {
        jtac_checks::store(cache, key, node).map_err(Refusal::store)?;
    }
    Ok(())
}

/// End every kept pass a run of `j`'s disproved. A check that failed and also changed the tree
/// keeps nothing else, so this comes first
/// (`a_fresh_check_that_fails_and_dirties_the_tree_ends_the_pass_too`).
pub fn disproved(j: &Judged, cache: &mut dyn Cache) -> Result<(), Refusal> {
    for (key, node) in &j.keys {
        jtac_checks::disprove(cache, key, node).map_err(Refusal::store)?;
    }
    Ok(())
}

/// Sign `root` over its canonical bytes and create its ref. Returns the root id, or `None`
/// when another run created the tip's ref first (issue 27): the caller reports that root.
pub fn root(
    store: &Store,
    id: &Identity,
    root: &Root,
    leaves: &[Sha256Digest],
) -> Result<Option<Sha256Digest>, Refusal> {
    let bytes = root.canonical_bytes().map_err(Refusal::internal)?;
    let sig = sign(id, Namespace::of_root(root), &bytes)
        .map_err(|e| Refusal::sign(&e, id.from, "jtac check"))?;
    match store.put_root(root, sig.as_bytes(), leaves) {
        Ok(id) => Ok(Some(id)),
        Err(StoreError::Exists { .. }) => Ok(None),
        Err(e) => Err(Refusal::store(e)),
    }
}
