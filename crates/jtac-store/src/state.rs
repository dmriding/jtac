//! `state.json`: the last verdict, written by `jtac check` and read by `status` and `why`
//! (DESIGN.md section 9.6). The shape is the binary's; the store keeps the bytes. The store
//! is the clone's and this file is the work tree's own, or two sessions at work in linked
//! worktrees would each read the other's verdict
//! (`a_linked_worktree_keeps_its_own_last_verdict`).

use std::path::{Path, PathBuf};

use jtac_checks::git::git;

use crate::{Store, StoreError, fs};

const FILE: &str = "state.json";

impl Store {
    /// Replace the last verdict.
    pub fn put_state(&self, bytes: &[u8]) -> Result<(), StoreError> {
        fs::write(&self.state_file()?, bytes)
    }

    /// The last verdict, or `None` when no check has written one.
    pub fn state(&self) -> Result<Option<Vec<u8>>, StoreError> {
        fs::read(&self.state_file()?)
    }

    fn state_file(&self) -> Result<PathBuf, StoreError> {
        let out = git(
            self.repo(),
            &["rev-parse", "--path-format=absolute", "--git-dir"],
        )?;
        let dir = String::from_utf8(out).map_err(|_| StoreError::Output {
            what: "git dir is not UTF-8".into(),
        })?;
        let dir = Path::new(dir.trim_end_matches(['\n', '\r']));
        Ok(dir.join("jtac").join(FILE))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jtac_testkit::Repo;

    #[test]
    fn state_is_absent_until_written_and_the_last_write_wins() {
        let repo = Repo::init(&[]);
        let store = Store::open(repo.path()).unwrap();
        assert_eq!(store.state().unwrap(), None);
        store.put_state(b"one").unwrap();
        store.put_state(b"two").unwrap();
        assert_eq!(store.state().unwrap().as_deref(), Some(&b"two"[..]));
    }
}
