//! Immutable chunk storage. The transfer service must hold the authorization
//! and reservation checks around storage calls and dispatch them off the async worker.

use std::{
    fs::{self, File},
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
};

use cords_protocol::attachments::ChunkLayout;
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum BlobError {
    #[error("attachment chunk is outside the reserved layout")]
    InvalidChunk,
    #[error("attachment chunk differs from the stored bytes")]
    Conflict,
    #[error("attachment chunk storage failed")]
    Storage(#[from] io::Error),
}

pub trait AttachmentBlobs: Send + Sync {
    /// Store an immutable chunk. Repeating identical bytes succeeds.
    ///
    /// # Errors
    /// Rejects conflicting writes, invalid lengths and storage errors.
    fn put(
        &self,
        object_id: Uuid,
        layout: ChunkLayout,
        index: u64,
        ciphertext: &[u8],
    ) -> Result<(), BlobError>;

    /// # Errors
    /// Rejects invalid indexes and fails if a chunk is missing, unreadable or truncated.
    fn read(&self, object_id: Uuid, layout: ChunkLayout, index: u64) -> Result<Vec<u8>, BlobError>;
}

/// File storage rooted in a server-owned, persistent directory.
#[derive(Debug)]
pub struct LocalAttachmentBlobs {
    root: PathBuf,
}

impl LocalAttachmentBlobs {
    /// # Errors
    /// Returns an error when the blob directory cannot be created.
    pub fn new(root: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    fn chunk(&self, object_id: Uuid, index: u64) -> PathBuf {
        self.root
            .join(object_id.to_string())
            .join(index.to_string())
    }

    /// Remove an object whose reservation is locked for cleanup.
    ///
    /// # Errors
    /// Returns an error for an invalid identifier or failed removal.
    pub fn remove_object(&self, object_id: Uuid) -> Result<(), BlobError> {
        if object_id.is_nil() {
            return Err(BlobError::InvalidChunk);
        }
        match fs::remove_dir_all(self.root.join(object_id.to_string())) {
            Ok(()) => sync_directory(&self.root)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        Ok(())
    }
}

impl LocalAttachmentBlobs {
    fn put_with(
        &self,
        object_id: Uuid,
        layout: ChunkLayout,
        index: u64,
        ciphertext: &[u8],
        write: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
    ) -> Result<(), BlobError> {
        if object_id.is_nil() || layout.ciphertext_chunk_len(index) != Some(ciphertext.len()) {
            return Err(BlobError::InvalidChunk);
        }
        let destination = self.chunk(object_id, index);
        let directory = destination.parent().ok_or(BlobError::InvalidChunk)?;
        fs::create_dir_all(directory)?;
        let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
        write(temporary.as_file_mut(), ciphertext)?;
        temporary.as_file().sync_all()?;
        match temporary.persist_noclobber(&destination) {
            Ok(_) => {}
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                if self.read(object_id, layout, index)? != ciphertext {
                    return Err(BlobError::Conflict);
                }
            }
            Err(error) => return Err(error.error.into()),
        }
        sync_directory(directory)?;
        sync_directory(&self.root)?;
        Ok(())
    }
}

impl AttachmentBlobs for LocalAttachmentBlobs {
    fn put(
        &self,
        object_id: Uuid,
        layout: ChunkLayout,
        index: u64,
        ciphertext: &[u8],
    ) -> Result<(), BlobError> {
        self.put_with(object_id, layout, index, ciphertext, |file, bytes| {
            file.write_all(bytes)
        })
    }

    fn read(&self, object_id: Uuid, layout: ChunkLayout, index: u64) -> Result<Vec<u8>, BlobError> {
        let expected = layout
            .ciphertext_chunk_len(index)
            .ok_or(BlobError::InvalidChunk)?;
        if object_id.is_nil() {
            return Err(BlobError::InvalidChunk);
        }
        let limit = u64::try_from(expected + 1).map_err(|_| BlobError::InvalidChunk)?;
        let mut ciphertext = Vec::with_capacity(expected);
        File::open(self.chunk(object_id, index))?
            .take(limit)
            .read_to_end(&mut ciphertext)?;
        if ciphertext.len() != expected {
            return Err(BlobError::InvalidChunk);
        }
        Ok(ciphertext)
    }
}

fn sync_directory(directory: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(directory)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_write_on_full_storage_never_publishes_a_partial_chunk()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = tempfile::tempdir()?;
        let store = LocalAttachmentBlobs::new(scratch.path().to_path_buf())?;
        let layout = ChunkLayout::new(4).ok_or(BlobError::InvalidChunk)?;
        let object = Uuid::now_v7();
        let full = |file: &mut File, bytes: &[u8]| {
            file.write_all(&bytes[..7])?;
            Err(io::Error::from(io::ErrorKind::StorageFull))
        };
        for _ in 0..32 {
            assert!(matches!(store.put_with(object, layout, 0, &[1;20], full),
                Err(BlobError::Storage(e)) if e.kind() == io::ErrorKind::StorageFull));
        }
        let directory = scratch.path().join(object.to_string());
        assert_eq!(fs::read_dir(&directory)?.count(), 0);
        store.put(object, layout, 0, &[2; 20])?;
        assert!(store.put_with(object, layout, 0, &[3; 20], full).is_err());
        assert_eq!(fs::read_dir(directory)?.count(), 1);
        assert_eq!(store.read(object, layout, 0)?, [2; 20]);
        Ok(())
    }

    #[test]
    fn immutable_chunk_survives_reopening() -> Result<(), Box<dyn std::error::Error>> {
        let scratch = tempfile::tempdir()?;
        let object = Uuid::now_v7();
        let layout = ChunkLayout::new(4).unwrap();
        let store = LocalAttachmentBlobs::new(scratch.path().to_path_buf())?;
        let ciphertext = [21; 20];
        assert!(store.read(object, layout, 0).is_err());
        assert!(matches!(
            store.put(object, layout, 1, &ciphertext),
            Err(BlobError::InvalidChunk)
        ));
        store.put(object, layout, 0, &ciphertext)?;
        drop(store);

        let store = LocalAttachmentBlobs::new(scratch.path().to_path_buf())?;
        store.put(object, layout, 0, &ciphertext)?;
        assert!(matches!(
            store.put(object, layout, 0, &[22; 20]),
            Err(BlobError::Conflict)
        ));
        assert_eq!(store.read(object, layout, 0)?, ciphertext);
        fs::write(store.chunk(object, 0), [0; 19])?;
        assert!(matches!(
            store.read(object, layout, 0),
            Err(BlobError::InvalidChunk)
        ));
        Ok(())
    }

    #[test]
    fn conflicting_concurrent_writes_never_replace_the_winner()
    -> Result<(), Box<dyn std::error::Error>> {
        let scratch = tempfile::tempdir()?;
        let object = Uuid::now_v7();
        let layout = ChunkLayout::new(1).unwrap();
        let store = LocalAttachmentBlobs::new(scratch.path().to_path_buf())?;
        let first = [11; 17];
        let second = [12; 17];
        let (left, right) = std::thread::scope(|scope| {
            let left = scope.spawn(|| store.put(object, layout, 0, &first));
            let right = scope.spawn(|| store.put(object, layout, 0, &second));
            (left.join().unwrap(), right.join().unwrap())
        });
        match (left, right) {
            (Ok(()), Err(BlobError::Conflict)) => {
                assert_eq!(store.read(object, layout, 0)?, first);
            }
            (Err(BlobError::Conflict), Ok(())) => {
                assert_eq!(store.read(object, layout, 0)?, second);
            }
            other => panic!("expected one immutable chunk and one conflict, got {other:?}"),
        }
        Ok(())
    }
}
