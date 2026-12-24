//! Backend application services (Phase 4):
//! - Device authentication & token lifecycle
//! - Encrypted delta push/pull log orchestration
//! - Cloudflare R2 presigned blob upload/download authorization

pub mod error;
pub mod ports;
pub mod service;

pub use error::{ServerError, ServerResult};
pub use ports::{
    AuthenticatedDevice, BlobRegistryRepository, DeltaLogRepository, ObjectPresigner, TokenService,
    UserDeviceRepository, WakeupPublisher,
};
pub use service::{
    MAX_BLOB_BYTES, MAX_DELTAS_PER_BATCH, MAX_ENVELOPE_BYTES, PRESIGN_EXPIRES_SECS, SyncServerApp,
};
