//! Application layer (use cases & orchestration) for Pasting.
//!
//! Depends strictly on `pasting-domain` and `pasting-protocol`. Reusable across
//! GPUI Desktop and future iOS / Android mobile clients (via `UniFFI`).

pub mod capture;
pub mod classifier;
pub mod history;
pub mod sync;

pub use capture::{CaptureClipUseCase, CaptureOutcome, DeviceContext};
pub use classifier::classify_text;
pub use history::{ManageItemsUseCase, PasteItemUseCase, PasteMode, SearchHistoryUseCase};
pub use sync::{SyncReport, SyncService, SyncTransport};
