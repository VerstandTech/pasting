use thiserror::Error;

use crate::value_objects::{BlobId, CollectionId, ItemId};

#[derive(Debug, Error)]
pub enum DomainError {
    #[error("clipboard item not found: {0}")]
    ItemNotFound(ItemId),

    #[error("collection not found: {0}")]
    CollectionNotFound(CollectionId),

    #[error("blob not found: {0}")]
    BlobNotFound(BlobId),

    #[error("invalid value: {0}")]
    Validation(String),

    #[error("encryption error: {0}")]
    Crypto(String),

    #[error("storage error: {0}")]
    Storage(String),

    #[error("platform adapter error: {0}")]
    Platform(String),

    #[error("sync transport error: {0}")]
    Sync(String),
}

pub type DomainResult<T> = Result<T, DomainError>;
