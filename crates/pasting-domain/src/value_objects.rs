use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{DomainError, DomainResult};

/// Globally unique, time-sortable clipboard item identifier (`UUIDv7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ItemId(Uuid);

impl ItemId {
    pub fn new() -> Self {
        Self(Uuid::now_v7())
    }

    pub const fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    pub const fn as_uuid(self) -> Uuid {
        self.0
    }

    pub fn parse(input: &str) -> DomainResult<Self> {
        Uuid::parse_str(input)
            .map(Self)
            .map_err(|err| DomainError::Validation(format!("invalid ItemId '{input}': {err}")))
    }
}

impl Default for ItemId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for ItemId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Collection / pinboard identifier (`UUIDv7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CollectionId(Uuid);

impl CollectionId {
    pub fn new() -> Self {
        Self(Uuid::now_v7())
    }

    pub const fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    pub const fn as_uuid(self) -> Uuid {
        self.0
    }

    pub fn parse(input: &str) -> DomainResult<Self> {
        Uuid::parse_str(input).map(Self).map_err(|err| {
            DomainError::Validation(format!("invalid CollectionId '{input}': {err}"))
        })
    }
}

impl Default for CollectionId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for CollectionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Unique device identifier participating in multi-device sync.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceId(String);

impl DeviceId {
    pub fn new(raw: impl Into<String>) -> DomainResult<Self> {
        let value = raw.into().trim().to_string();
        if value.is_empty() || value.len() > 128 {
            return Err(DomainError::Validation(
                "DeviceId must be 1..=128 non-empty characters".into(),
            ));
        }
        Ok(Self(value))
    }

    pub fn generate() -> Self {
        Self(Uuid::new_v4().to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Content-addressed BLAKE3 hash (hex-encoded, 64 lowercase ASCII chars).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ContentHash(String);

impl ContentHash {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(blake3::hash(bytes).to_hex().to_string())
    }

    pub fn from_hex(hex: impl Into<String>) -> DomainResult<Self> {
        let value = hex.into();
        if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(DomainError::Validation(
                "ContentHash must be a 64-char hex BLAKE3 digest".into(),
            ));
        }
        Ok(Self(value.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Content-addressed blob identifier (same 64-char BLAKE3 hex key used in local FS & Cloudflare R2).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BlobId(ContentHash);

impl BlobId {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(ContentHash::from_bytes(bytes))
    }

    pub fn from_hex(hex: impl Into<String>) -> DomainResult<Self> {
        ContentHash::from_hex(hex).map(Self)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Hybrid Logical Clock timestamp for deterministic multi-device LWW conflict resolution.
///
/// Ordered lexicographically by `(wall_ms, logical, device_id)`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct HlcTimestamp {
    pub wall_ms: i64,
    pub logical: u32,
    pub device_id: DeviceId,
}

impl HlcTimestamp {
    pub const fn new(wall_ms: i64, logical: u32, device_id: DeviceId) -> Self {
        Self {
            wall_ms,
            logical,
            device_id,
        }
    }

    /// Generates the next strictly monotonic timestamp on `local_device` given `now_ms`.
    pub fn tick(previous: Option<&Self>, now_ms: i64, local_device: DeviceId) -> Self {
        match previous {
            Some(prev) if now_ms <= prev.wall_ms => Self {
                wall_ms: prev.wall_ms,
                logical: prev.logical.saturating_add(1),
                device_id: local_device,
            },
            _ => Self {
                wall_ms: now_ms,
                logical: 0,
                device_id: local_device,
            },
        }
    }

    /// Advances the local HLC upon receiving a remote timestamp.
    pub fn observe(local: Option<&Self>, remote: &Self, now_ms: i64, local_device: DeviceId) -> Self {
        let local_wall = local.map_or(i64::MIN, |l| l.wall_ms);
        let max_wall = now_ms.max(local_wall).max(remote.wall_ms);

        let logical = if max_wall == local_wall && max_wall == remote.wall_ms {
            local
                .map_or(0, |l| l.logical)
                .max(remote.logical)
                .saturating_add(1)
        } else if max_wall == local_wall {
            local.map_or(0, |l| l.logical).saturating_add(1)
        } else if max_wall == remote.wall_ms {
            remote.logical.saturating_add(1)
        } else {
            0
        };

        Self {
            wall_ms: max_wall,
            logical,
            device_id: local_device,
        }
    }
}

/// Parsed RGBA color value for swatch previews.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ColorRgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl ColorRgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn to_hex(self) -> String {
        if self.a == 255 {
            format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
        } else {
            format!("#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, self.a)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hlc_tick_is_strictly_monotonic_even_when_clock_moves_backward() {
        let dev = DeviceId::new("macbook-pro").unwrap();
        let t1 = HlcTimestamp::tick(None, 1_000, dev.clone());
        let t2 = HlcTimestamp::tick(Some(&t1), 900, dev.clone());
        let t3 = HlcTimestamp::tick(Some(&t2), 1_500, dev);

        assert!(t2 > t1);
        assert_eq!(t2.wall_ms, 1_000);
        assert_eq!(t2.logical, 1);
        assert!(t3 > t2);
        assert_eq!(t3.wall_ms, 1_500);
        assert_eq!(t3.logical, 0);
    }

    #[test]
    fn content_hash_validation_rejects_short_strings() {
        assert!(ContentHash::from_hex("abc123").is_err());
        let valid = ContentHash::from_bytes(b"hello pasting");
        assert!(ContentHash::from_hex(valid.as_str()).is_ok());
    }

    #[test]
    fn hlc_observe_advances_past_remote_clock_and_validates_ids() {
        let local_dev = DeviceId::new("macbook").unwrap();
        let remote_dev = DeviceId::new("pixel").unwrap();
        let local = HlcTimestamp::new(1_000, 2, local_dev.clone());
        let remote = HlcTimestamp::new(5_000, 4, remote_dev);

        let observed = HlcTimestamp::observe(Some(&local), &remote, 2_000, local_dev);
        assert!(observed > remote);
        assert_eq!(observed.wall_ms, 5_000);
        assert_eq!(observed.logical, 5);

        assert!(DeviceId::new("   ").is_err());
        assert!(DeviceId::new("x".repeat(129)).is_err());
        assert!(ItemId::parse("not-a-uuid").is_err());
        assert!(CollectionId::parse("not-a-uuid").is_err());
        assert_eq!(ColorRgba::new(99, 102, 241, 255).to_hex(), "#6366F1");
        assert_eq!(ColorRgba::new(99, 102, 241, 128).to_hex(), "#6366F180");
    }
}
