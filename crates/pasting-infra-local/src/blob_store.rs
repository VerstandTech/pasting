use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use pasting_domain::ports::BlobStore;
use pasting_domain::{BlobId, DomainError, DomainResult};

/// Content-addressed local blob store using 2-character sharded directories (`blobs/ab/abcdef...`).
///
/// Stores images, thumbnails, rich text payloads, and cached source app icons.
#[derive(Debug, Clone)]
pub struct FsBlobStore {
    root: PathBuf,
}

impl FsBlobStore {
    pub fn open(root: impl AsRef<Path>) -> DomainResult<Self> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root)
            .map_err(|err| DomainError::Storage(format!("create blob store dir: {err}")))?;
        Ok(Self { root })
    }

    fn path_for(&self, id: &BlobId) -> PathBuf {
        let hex = id.as_str();
        self.root.join(&hex[..2]).join(hex)
    }
}

impl BlobStore for FsBlobStore {
    fn put(&self, bytes: &[u8]) -> DomainResult<BlobId> {
        let id = BlobId::from_bytes(bytes);
        let final_path = self.path_for(&id);
        if final_path.exists() {
            return Ok(id);
        }

        if let Some(parent) = final_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| DomainError::Storage(format!("create blob shard dir: {err}")))?;
        }

        let tmp_path = final_path.with_extension("tmp");
        {
            let mut file = fs::File::create(&tmp_path)
                .map_err(|err| DomainError::Storage(format!("create tmp blob file: {err}")))?;
            file.write_all(bytes)
                .map_err(|err| DomainError::Storage(format!("write blob bytes: {err}")))?;
            file.sync_all()
                .map_err(|err| DomainError::Storage(format!("sync blob bytes: {err}")))?;
        }
        fs::rename(&tmp_path, &final_path)
            .map_err(|err| DomainError::Storage(format!("commit blob file: {err}")))?;

        Ok(id)
    }

    fn get(&self, id: &BlobId) -> DomainResult<Option<Vec<u8>>> {
        let path = self.path_for(id);
        match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(DomainError::Storage(format!("read blob {id}: {err}"))),
        }
    }

    fn exists(&self, id: &BlobId) -> DomainResult<bool> {
        Ok(self.path_for(id).exists())
    }

    fn delete(&self, id: &BlobId) -> DomainResult<()> {
        let path = self.path_for(id);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(DomainError::Storage(format!("delete blob {id}: {err}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_deduplicates_reads_and_deletes_blobs() {
        let dir = tempfile::tempdir().unwrap();
        let store = FsBlobStore::open(dir.path()).unwrap();

        let id1 = store.put(b"hello blob").unwrap();
        let id2 = store.put(b"hello blob").unwrap();
        assert_eq!(id1, id2);
        assert!(store.exists(&id1).unwrap());
        assert_eq!(store.get(&id1).unwrap().as_deref(), Some(b"hello blob".as_slice()));

        store.delete(&id1).unwrap();
        assert!(!store.exists(&id1).unwrap());
        assert!(store.get(&id1).unwrap().is_none());
        // Deleting missing blob is idempotent
        store.delete(&id1).unwrap();
    }
}
