use std::collections::HashMap;
use std::sync::Mutex;

use pasting_protocol::SyncWakeupEvent;
use pasting_server_app::WakeupPublisher;
use tokio::sync::broadcast;

const CHANNEL_CAPACITY: usize = 64;

/// In-process per-user broadcast hub delivering real-time `WebSocket` wakeup events.
pub struct BroadcastWakeupHub {
    channels: Mutex<HashMap<String, broadcast::Sender<SyncWakeupEvent>>>,
}

impl Default for BroadcastWakeupHub {
    fn default() -> Self {
        Self::new()
    }
}

impl BroadcastWakeupHub {
    pub fn new() -> Self {
        Self {
            channels: Mutex::new(HashMap::new()),
        }
    }

    pub fn subscribe(&self, user_id: &str) -> broadcast::Receiver<SyncWakeupEvent> {
        let mut guard = self.channels.lock().expect("wakeup hub poisoned");
        let sender = guard
            .entry(user_id.to_string())
            .or_insert_with(|| broadcast::channel(CHANNEL_CAPACITY).0);
        sender.subscribe()
    }
}

impl WakeupPublisher for BroadcastWakeupHub {
    fn publish(&self, user_id: &str, event: SyncWakeupEvent) {
        let sender = self
            .channels
            .lock()
            .expect("wakeup hub poisoned")
            .get(user_id)
            .cloned();
        if let Some(tx) = sender {
            let _ = tx.send(event);
        }
    }
}
