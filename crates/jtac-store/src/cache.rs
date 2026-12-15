//! `cache/<key name hex>`: the file-backed check cache. An entry holds the passing node and
//! its key as canonical bytes; `jtac_checks::lookup` re-checks both, so a wrong file is a rerun.

use std::path::PathBuf;

use jtac_checks::{Cache, CacheError, Entry};
use jtac_core::{Sha256Digest, canonical_bytes, from_canonical};

use crate::fs;

/// The cache under one store.
#[derive(Clone, Debug)]
pub struct FileCache {
    dir: PathBuf,
}

impl FileCache {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn path(&self, name: &Sha256Digest) -> PathBuf {
        self.dir.join(fs::hex(name))
    }
}

impl Cache for FileCache {
    fn get(&self, name: &Sha256Digest) -> Option<Entry> {
        let bytes = std::fs::read(self.path(name)).ok()?;
        from_canonical(&bytes).ok()
    }

    fn put(&mut self, name: Sha256Digest, entry: Entry) -> Result<(), CacheError> {
        let path = self.path(&name);
        fs::write(&path, &canonical_bytes(&entry)?).map_err(|e| match e {
            crate::StoreError::Io { path, source } => CacheError::Io { path, source },
            other => CacheError::Io {
                path,
                source: std::io::Error::other(other.to_string()),
            },
        })
    }

    fn remove(&mut self, name: &Sha256Digest) -> Result<(), CacheError> {
        let path = self.path(name);
        match std::fs::remove_file(&path) {
            Err(source) if source.kind() != std::io::ErrorKind::NotFound => {
                Err(CacheError::Io { path, source })
            }
            _ => Ok(()),
        }
    }
}
