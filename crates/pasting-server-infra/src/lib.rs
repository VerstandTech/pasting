//! Backend infrastructure adapters (Phase 4):
//! - `PostgreSQL` (`sqlx`) delta log & user/device repositories (`PostgresServerStore`)
//! - In-memory store for fast unit/BDD tests (`InMemoryServerStore`)
//! - Cloudflare R2 (S3-compatible) `SigV4` presigned blob URL generator (`CloudflareR2Presigner`)
//! - HS256 JWT device token service (`HmacTokenService`)
//! - `WebSocket` wakeup broadcast hub (`BroadcastWakeupHub`)

pub mod auth;
pub mod memory;
pub mod postgres;
pub mod r2;
pub mod wakeup;

pub use auth::HmacTokenService;
pub use memory::InMemoryServerStore;
pub use postgres::PostgresServerStore;
pub use r2::{CloudflareR2Config, CloudflareR2Presigner};
pub use wakeup::BroadcastWakeupHub;
