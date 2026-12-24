use serde::{Deserialize, Serialize};

use crate::model::SyncCursor;
use crate::value_objects::{CollectionId, ItemId};

/// Domain events emitted by application use cases for reactive UI updates and telemetry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DomainEvent {
    ClipCaptured { item_id: ItemId },
    ClipDeduplicated { item_id: ItemId },
    ClipPinnedChanged { item_id: ItemId, is_pinned: bool },
    ClipDeleted { item_id: ItemId },
    CollectionUpdated { collection_id: CollectionId },
    SyncCursorAdvanced { cursor: SyncCursor },
}
