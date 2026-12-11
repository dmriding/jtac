//! `proofs/<key name hex>`: the last run of a check on the files it read (DESIGN.md section
//! 11.11), and the tree those files make on disk.

use jtac_checks::git::git_with;
use jtac_checks::{Proof, ProofKey};
use jtac_core::{GitOid, canonical_bytes, from_canonical};

use crate::{Store, StoreError, fs};

impl Store {
    /// The run kept under `key`. One that cannot be read is a miss.
    pub fn proof(&self, key: &ProofKey) -> Option<Proof> {
        let path = self.dir.join("proofs").join(fs::hex(&key.name().ok()?));
        from_canonical(&std::fs::read(path).ok()?).ok()
    }

    /// Keep `proof` in place of the last run under its key.
    pub fn put_proof(&self, proof: &Proof) -> Result<(), StoreError> {
        let name = fs::hex(&proof.key.name()?);
        fs::write(
            &self.dir.join("proofs").join(name),
            &canonical_bytes(proof)?,
        )
    }

    /// The tree a commit of everything on disk would hold: what a check run now reads, under
    /// the names git will give it. It is built in an index of its own, so neither the clone's
    /// nor HEAD moves, and its objects belong to no ref, so no push carries them. An ignored
    /// file, or one only this clone excludes, is not in it. The copy keeps its source's time:
    /// git reads a file as edited by it when the edit came within one tick of the index.
    pub fn on_disk(&self) -> Result<GitOid, StoreError> {
        std::fs::create_dir_all(&self.dir).map_err(StoreError::io(&self.dir))?;
        let scratch = tempfile::tempdir_in(&self.dir).map_err(StoreError::io(&self.dir))?;
        let index = scratch.path().join("index");
        let own = git_with(
            &self.repo,
            &["rev-parse", "--path-format=absolute", "--git-path", "index"],
            None,
            &[],
        )?;
        let own = String::from_utf8_lossy(&own);
        let own = std::path::Path::new(own.trim_end_matches(['\n', '\r']));
        if own.exists() {
            std::fs::copy(own, &index).map_err(StoreError::io(own))?;
            let when = std::fs::metadata(own).and_then(|m| m.modified());
            std::fs::File::options()
                .write(true)
                .open(&index)
                .and_then(|copy| copy.set_modified(when?))
                .map_err(StoreError::io(&index))?;
        }
        let at = index.to_string_lossy();
        let env = [("GIT_INDEX_FILE", at.as_ref())];
        git_with(&self.repo, &["add", "-A"], None, &env)?;
        let hex = git_with(&self.repo, &["write-tree", "--missing-ok"], None, &env)?;
        let hex = String::from_utf8_lossy(&hex).trim().to_owned();
        let format = if hex.len() == 40 { "sha1" } else { "sha256" };
        format!("{format}:{hex}")
            .parse()
            .map_err(|_| StoreError::Output {
                what: format!("`git write-tree` answered `{hex}`"),
            })
    }
}
