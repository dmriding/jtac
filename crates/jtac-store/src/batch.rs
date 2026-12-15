//! Every root in the clone through one `cat-file --batch`. Reading a ref costs three git
//! children; an audit over a long history reads them all, so the namespace is read in one.

use jtac_checks::batch::{Object, objects};
use jtac_core::{Root, from_canonical};

use crate::refs::{Listed, Roots, Space, one_line};
use crate::roots::StoredRoot;
use crate::{Store, StoreError};

/// One ref as read: the root, or why its content is not a root for its commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    /// The ref.
    pub listed: Listed,
    /// The root, or what was wrong.
    pub stored: Result<StoredRoot, String>,
}

impl Store {
    /// Read every listed ref. A ref whose content is not its namespace's document is an
    /// `Err` in its slot, never a refusal of the rest.
    pub fn read_all(&self, roots: &Roots) -> Result<Vec<Read>, StoreError> {
        let (space, listed) = (roots.space, &roots.listed);
        let specs: Vec<String> = (listed.iter())
            .flat_map(|l| {
                let oid = l.root_commit.hex();
                [
                    oid.clone(),
                    format!("{oid}:root.json"),
                    format!("{oid}:root.sig"),
                ]
            })
            .collect();
        let records = objects(self.repo(), &specs)?;
        Ok(listed
            .iter()
            .zip(records.chunks(3))
            .map(|(l, chunk)| Read {
                listed: l.clone(),
                stored: stored(space, l, chunk),
            })
            .collect())
    }
}

/// A root from its three records: the ref's object, `root.json`, `root.sig`.
fn stored(space: Space, l: &Listed, chunk: &[Option<Object>]) -> Result<StoredRoot, String> {
    match &chunk[0] {
        Some(o) if o.kind == "commit" => {}
        Some(o) => {
            return Err(format!("the ref points at a {}, not a root commit", o.kind));
        }
        None => return Err("the ref points at nothing".to_owned()),
    }
    let blob = |r: &Option<Object>, name: &str| match r {
        Some(o) if o.kind == "blob" => Ok(o.bytes.clone()),
        Some(o) => Err(format!("{name} is a {}, not a file", o.kind)),
        None => Err(format!("the root commit has no {name}")),
    };
    let json = blob(&chunk[1], "root.json")?;
    let root: Root = from_canonical(&json).map_err(one_line)?;
    space.admits(&root).map_err(one_line)?;
    if root.commit != l.commit {
        return Err(format!("the root is for {}", root.commit));
    }
    let sig = blob(&chunk[2], "root.sig")?;
    Ok(StoredRoot { root, sig })
}
