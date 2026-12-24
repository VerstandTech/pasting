#![allow(clippy::needless_pass_by_value, clippy::needless_raw_string_hashes)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use cucumber::gherkin::Step;
use cucumber::{World, given, then, when};
use pasting_application::{
    CaptureClipUseCase, DeviceContext, ManageItemsUseCase, PasteItemUseCase, PasteMode,
    SearchHistoryUseCase, SyncService, SyncTransport,
};
use pasting_domain::ports::{
    ClipboardSource, Clock, HistoryFilter, ItemRepository, OutboxRepository,
};
use pasting_domain::{
    BlobId, ClipKind, ClipboardItem, CollectionId, DeviceId, DomainError, DomainResult,
    PrivacyPolicy, RawClipboardCapture, SourceApp,
};
use pasting_infra_local::{
    DerivedKeyBundle, FsBlobStore, HttpSyncClient, SqliteStore, UpdateInfo, XChaCha20Crypto,
    check_for_update, download_and_verify_artifact,
};
use pasting_protocol::{
    BlobTicketRequest, BlobTicketResponse, BlobTransferDirection, PlatformArtifact,
    PullDeltasRequest, PullDeltasResponse, PushDeltasRequest, PushDeltasResponse,
    RegisterDeviceRequest, ReleaseManifest, SyncDeltaRecord,
};
use pasting_server::{build_in_memory_state, build_router};
use tempfile::TempDir;
use tokio::net::TcpListener;

struct TestClock(Mutex<DateTime<Utc>>);

impl TestClock {
    fn new() -> Self {
        Self(Mutex::new(Utc::now()))
    }

    fn advance_secs(&self, secs: i64) {
        let mut guard = self.0.lock().expect("clock poisoned");
        *guard += Duration::seconds(secs);
    }
}

impl Clock for TestClock {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().expect("clock poisoned")
    }
}

#[derive(Default)]
struct FakeClipboard {
    last_plain: Mutex<Option<String>>,
    paste_triggered: Mutex<bool>,
}

impl FakeClipboard {
    fn last_plain(&self) -> Option<String> {
        self.last_plain.lock().expect("clipboard poisoned").clone()
    }

    fn was_paste_triggered(&self) -> bool {
        *self.paste_triggered.lock().expect("clipboard poisoned")
    }
}

impl ClipboardSource for FakeClipboard {
    fn write_plain_text(&self, text: &str) -> DomainResult<()> {
        *self.last_plain.lock().expect("clipboard poisoned") = Some(text.to_string());
        Ok(())
    }

    fn write_rich_bytes(
        &self,
        _format: &str,
        _rich: &[u8],
        plain_fallback: &str,
    ) -> DomainResult<()> {
        *self.last_plain.lock().expect("clipboard poisoned") = Some(plain_fallback.to_string());
        Ok(())
    }

    fn write_image_png(&self, _png_bytes: &[u8]) -> DomainResult<()> {
        Ok(())
    }

    fn trigger_paste(&self) -> DomainResult<()> {
        *self.paste_triggered.lock().expect("clipboard poisoned") = true;
        Ok(())
    }

    fn read_snapshot(&self) -> DomainResult<Option<RawClipboardCapture>> {
        Ok(None)
    }
}

#[derive(Default)]
struct InMemoryRelayServer {
    log: Mutex<Vec<SyncDeltaRecord>>,
}

impl SyncTransport for InMemoryRelayServer {
    fn push_deltas(&self, req: PushDeltasRequest) -> DomainResult<PushDeltasResponse> {
        let mut log = self.log.lock().expect("server log poisoned");
        let accepted_count = req.deltas.len();
        for mut delta in req.deltas {
            delta.sync_seq = (log.len() as u64) + 1;
            log.push(delta);
        }
        Ok(PushDeltasResponse {
            accepted_count,
            latest_sync_seq: log.len() as u64,
        })
    }

    fn pull_deltas(&self, req: PullDeltasRequest) -> DomainResult<PullDeltasResponse> {
        let log = self.log.lock().expect("server log poisoned");
        let deltas: Vec<SyncDeltaRecord> = log
            .iter()
            .filter(|d| d.sync_seq > req.since_seq)
            .take(req.limit)
            .cloned()
            .collect();
        let next_cursor = deltas.last().map_or(req.since_seq, |last| last.sync_seq);
        let has_more = (log.len() as u64) > next_cursor;
        Ok(PullDeltasResponse {
            deltas,
            next_cursor,
            has_more,
        })
    }
}

struct DeviceNode {
    _temp_dir: TempDir,
    store: Arc<SqliteStore>,
    clipboard: Arc<FakeClipboard>,
    capture: CaptureClipUseCase,
    search: SearchHistoryUseCase,
    paste: PasteItemUseCase,
    manage: ManageItemsUseCase,
    sync: Option<SyncService>,
    http_endpoint: Option<(String, String, String, DeviceId, String)>,
}

impl DeviceNode {
    fn new(
        name: &str,
        clock: Arc<TestClock>,
        sync_cfg: Option<(&str, Arc<InMemoryRelayServer>)>,
    ) -> Self {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let store = Arc::new(SqliteStore::open_in_memory().expect("sqlite in memory"));
        let blobs = Arc::new(FsBlobStore::open(temp_dir.path()).expect("blob store"));
        let clipboard = Arc::new(FakeClipboard::default());
        let dev_id = DeviceId::new(name.to_ascii_lowercase().replace(' ', "-")).expect("device id");

        let capture = CaptureClipUseCase::new(
            store.clone(),
            blobs.clone(),
            store.clone(),
            clock.clone(),
            DeviceContext {
                device_id: dev_id.clone(),
                device_name: name.to_string(),
            },
            PrivacyPolicy::default(),
        );
        let search = SearchHistoryUseCase::new(store.clone());
        let paste = PasteItemUseCase::new(
            store.clone(),
            blobs,
            clipboard.clone(),
            clock.clone(),
            dev_id.clone(),
        );
        let manage = ManageItemsUseCase::new(
            store.clone(),
            store.clone(),
            store.clone(),
            clock,
            dev_id.clone(),
        );

        let sync = sync_cfg.map(|(passphrase, server)| {
            let bundle = DerivedKeyBundle::from_passphrase(
                passphrase.as_bytes(),
                b"0123456789abcdef_pasting_bdd",
            )
            .expect("derive key bundle");
            let crypto = Arc::new(XChaCha20Crypto::new("bdd-key-v1", bundle.payload_key));
            SyncService::new(
                "bdd-user-1",
                dev_id,
                store.clone(),
                store.clone(),
                store.clone(),
                crypto,
                server,
            )
        });

        Self {
            _temp_dir: temp_dir,
            store,
            clipboard,
            capture,
            search,
            paste,
            manage,
            sync,
            http_endpoint: None,
        }
    }

    fn new_http(
        name: &str,
        clock: Arc<TestClock>,
        base_url: String,
        access_token: String,
        user_id: String,
        device_id: DeviceId,
        passphrase: String,
    ) -> Self {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let store = Arc::new(SqliteStore::open_in_memory().expect("sqlite in memory"));
        let blobs = Arc::new(FsBlobStore::open(temp_dir.path()).expect("blob store"));
        let clipboard = Arc::new(FakeClipboard::default());

        let capture = CaptureClipUseCase::new(
            store.clone(),
            blobs.clone(),
            store.clone(),
            clock.clone(),
            DeviceContext {
                device_id: device_id.clone(),
                device_name: name.to_string(),
            },
            PrivacyPolicy::default(),
        );
        let search = SearchHistoryUseCase::new(store.clone());
        let paste = PasteItemUseCase::new(
            store.clone(),
            blobs,
            clipboard.clone(),
            clock.clone(),
            device_id.clone(),
        );
        let manage = ManageItemsUseCase::new(
            store.clone(),
            store.clone(),
            store.clone(),
            clock,
            device_id.clone(),
        );

        Self {
            _temp_dir: temp_dir,
            store,
            clipboard,
            capture,
            search,
            paste,
            manage,
            sync: None,
            http_endpoint: Some((base_url, access_token, user_id, device_id, passphrase)),
        }
    }

    fn recent(&self) -> Vec<ClipboardItem> {
        self.search
            .execute(&HistoryFilter::recent(50))
            .expect("search recent")
    }
}

/// Lightweight deterministic popover controller model matching `apps/desktop`'s Split Spotlight Popover
/// for BDD specification verification (full GPUI rendering + keystrokes are additionally tested via
/// `#[gpui::test]` inside `apps/desktop`).
#[derive(Default)]
struct PopoverSession {
    is_open: bool,
    search_query: String,
    items: Vec<ClipboardItem>,
    selected_index: usize,
    empty_guidance: Option<String>,
}

impl PopoverSession {
    fn open(&mut self, device: &DeviceNode) {
        self.is_open = true;
        self.search_query.clear();
        self.selected_index = 0;
        self.refresh(device);
    }

    fn refresh(&mut self, device: &DeviceNode) {
        let query = (!self.search_query.trim().is_empty()).then(|| self.search_query.clone());
        self.items = device
            .search
            .execute(&HistoryFilter {
                query,
                ..HistoryFilter::recent(50)
            })
            .expect("popover search");
        if self.items.is_empty() {
            self.selected_index = 0;
            self.empty_guidance =
                Some("Press ⌘C anywhere — items appear here automatically.".into());
        } else {
            self.empty_guidance = None;
            if self.selected_index >= self.items.len() {
                self.selected_index = self.items.len() - 1;
            }
        }
    }

    fn move_selection(&mut self, delta: isize) {
        if self.items.is_empty() {
            return;
        }
        let len = isize::try_from(self.items.len()).unwrap_or(1);
        let cur = isize::try_from(self.selected_index).unwrap_or(0);
        let next = (cur + delta).rem_euclid(len);
        self.selected_index = usize::try_from(next).unwrap_or(0);
    }
}

#[derive(World)]
#[world(init = Self::new)]
struct PastingWorld {
    clock: Arc<TestClock>,
    server: Arc<InMemoryRelayServer>,
    live_server_url: Option<String>,
    release_manifest_url: Option<String>,
    offered_update: Option<UpdateInfo>,
    last_http_status: Option<u16>,
    last_blob_ticket: Option<BlobTicketResponse>,
    last_ticket_user_id: Option<String>,
    devices: HashMap<String, DeviceNode>,
    primary_device: String,
    collections_by_name: HashMap<String, CollectionId>,
    popover: PopoverSession,
}

impl std::fmt::Debug for PastingWorld {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PastingWorld")
            .field("primary_device", &self.primary_device)
            .field("devices", &self.devices.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl PastingWorld {
    fn new() -> Self {
        Self {
            clock: Arc::new(TestClock::new()),
            server: Arc::new(InMemoryRelayServer::default()),
            live_server_url: None,
            release_manifest_url: None,
            offered_update: None,
            last_http_status: None,
            last_blob_ticket: None,
            last_ticket_user_id: None,
            devices: HashMap::new(),
            primary_device: "MacBook Pro".into(),
            collections_by_name: HashMap::new(),
            popover: PopoverSession::default(),
        }
    }

    fn primary(&self) -> &DeviceNode {
        self.devices
            .get(&self.primary_device)
            .expect("primary device initialized")
    }

    fn device(&self, name: &str) -> &DeviceNode {
        self.devices
            .get(name)
            .unwrap_or_else(|| panic!("device '{name}' not initialized"))
    }
}

fn kind_label_snake(kind: ClipKind) -> &'static str {
    match kind {
        ClipKind::PlainText => "plain_text",
        ClipKind::RichText => "rich_text",
        ClipKind::Link => "link",
        ClipKind::Code => "code",
        ClipKind::Color => "color",
        ClipKind::Image => "image",
        ClipKind::Files => "files",
    }
}

fn source_app_for_name(app: &str) -> SourceApp {
    SourceApp {
        bundle_id: format!("com.example.{}", app.to_ascii_lowercase()),
        display_name: app.to_string(),
        icon_blob_id: None,
        accent_hex: Some("#6366F1".into()),
    }
}

fn unescape_step_text(raw: &str) -> String {
    raw.replace("\\n", "\n").replace("\\t", "\t")
}

// --- Given steps ---

#[given(regex = r#"^a clean local Pasting store on "([^"]+)"$"#)]
fn given_clean_store(world: &mut PastingWorld, device_name: String) {
    world.primary_device.clone_from(&device_name);
    world.devices.insert(
        device_name.clone(),
        DeviceNode::new(&device_name, world.clock.clone(), None),
    );
}

#[given(
    regex = r#"^two devices "([^"]+)" and "([^"]+)" sharing E2EE passphrase "([^"]+)"$"#
)]
fn given_two_devices_shared_passphrase(
    world: &mut PastingWorld,
    dev_a: String,
    dev_b: String,
    passphrase: String,
) {
    world.primary_device.clone_from(&dev_a);
    world.devices.insert(
        dev_a.clone(),
        DeviceNode::new(
            &dev_a,
            world.clock.clone(),
            Some((&passphrase, world.server.clone())),
        ),
    );
    world.devices.insert(
        dev_b.clone(),
        DeviceNode::new(
            &dev_b,
            world.clock.clone(),
            Some((&passphrase, world.server.clone())),
        ),
    );
}

#[given(
    regex = r#"^device "([^"]+)" with E2EE passphrase "([^"]+)" and device "([^"]+)" with passphrase "([^"]+)"$"#
)]
fn given_two_devices_different_passphrases(
    world: &mut PastingWorld,
    dev_a: String,
    pass_a: String,
    dev_b: String,
    pass_b: String,
) {
    world.primary_device.clone_from(&dev_a);
    world.devices.insert(
        dev_a.clone(),
        DeviceNode::new(
            &dev_a,
            world.clock.clone(),
            Some((&pass_a, world.server.clone())),
        ),
    );
    world.devices.insert(
        dev_b.clone(),
        DeviceNode::new(
            &dev_b,
            world.clock.clone(),
            Some((&pass_b, world.server.clone())),
        ),
    );
}

#[given("the Split Spotlight Popover opens with an empty clipboard history")]
fn given_popover_empty(world: &mut PastingWorld) {
    given_clean_store(world, "MacBook Pro".into());
    let dev = world.primary();
    let mut pop = PopoverSession::default();
    pop.open(dev);
    world.popover = pop;
}

#[given("the Split Spotlight Popover opens with recent clips:")]
fn given_popover_with_clips(world: &mut PastingWorld, step: &Step) {
    given_clean_store(world, "MacBook Pro".into());
    if let Some(table) = step.table.as_ref() {
        for row in table.rows.iter().skip(1) {
            let content = &row[0];
            let app = &row[1];
            world.clock.advance_secs(5);
            world
                .primary()
                .capture
                .execute(RawClipboardCapture {
                    plain_text: Some(content.clone()),
                    rich_bytes: None,
                    image_png: None,
                    files: vec![],
                    source_app: Some(source_app_for_name(app)),
                    pasteboard_markers: vec![],
                })
                .expect("capture seed clip");
        }
    }
    let dev = world.primary();
    let mut pop = PopoverSession::default();
    pop.open(dev);
    world.popover = pop;
}

// --- When steps ---

#[when(regex = r#"^the user copies text "(.*)" from app "([^"]+)"$"#)]
fn when_user_copies_text(world: &mut PastingWorld, content: String, app: String) {
    world.clock.advance_secs(1);
    world
        .primary()
        .capture
        .execute(RawClipboardCapture {
            plain_text: Some(unescape_step_text(&content)),
            rich_bytes: None,
            image_png: None,
            files: vec![],
            source_app: Some(source_app_for_name(&app)),
            pasteboard_markers: vec![],
        })
        .expect("capture text");
}

#[when(regex = r#"^(\d+) seconds pass$"#)]
fn when_seconds_pass(world: &mut PastingWorld, secs: i64) {
    world.clock.advance_secs(secs);
}

#[when(regex = r#"^a concealed secret "([^"]+)" is copied with marker "([^"]+)"$"#)]
fn when_concealed_secret(world: &mut PastingWorld, secret: String, marker: String) {
    world
        .primary()
        .capture
        .execute(RawClipboardCapture {
            plain_text: Some(secret),
            rich_bytes: None,
            image_png: None,
            files: vec![],
            source_app: None,
            pasteboard_markers: vec![marker],
        })
        .expect("capture concealed");
}

#[when(regex = r#"^text "([^"]+)" is copied from bundle "([^"]+)" named "([^"]+)"$"#)]
fn when_copied_from_bundle(
    world: &mut PastingWorld,
    text: String,
    bundle_id: String,
    name: String,
) {
    world
        .primary()
        .capture
        .execute(RawClipboardCapture {
            plain_text: Some(text),
            rich_bytes: None,
            image_png: None,
            files: vec![],
            source_app: Some(SourceApp {
                bundle_id,
                display_name: name,
                icon_blob_id: None,
                accent_hex: None,
            }),
            pasteboard_markers: vec![],
        })
        .expect("capture from bundle");
}

#[when(regex = r#"^the user copies a (\d+) by (\d+) PNG image from app "([^"]+)"$"#)]
fn when_copies_png(world: &mut PastingWorld, width: u32, height: u32, app: String) {
    world
        .primary()
        .capture
        .execute(RawClipboardCapture {
            plain_text: None,
            rich_bytes: None,
            image_png: Some((vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A], width, height)),
            files: vec![],
            source_app: Some(source_app_for_name(&app)),
            pasteboard_markers: vec![],
        })
        .expect("capture png");
}

#[when("the user pins the latest history item")]
fn when_pins_latest(world: &mut PastingWorld) {
    let latest = world.primary().recent().into_iter().next().expect("latest");
    world
        .primary()
        .manage
        .set_pinned(latest.id, true)
        .expect("pin item");
}

#[when(regex = r#"^the user prunes unpinned history to keep at most (\d+) item$"#)]
fn when_prunes(world: &mut PastingWorld, max_items: usize) {
    world
        .primary()
        .store
        .prune_unpinned_older_than(max_items)
        .expect("prune history");
}

#[when(regex = r#"^the user creates a collection named "([^"]+)" with color "([^"]+)"$"#)]
fn when_creates_collection(world: &mut PastingWorld, name: String, color: String) {
    let col = world
        .primary()
        .manage
        .create_collection(&name, color, 1)
        .expect("create collection");
    world.collections_by_name.insert(name, col.id);
}

#[when(regex = r#"^the user assigns the latest history item to collection "([^"]+)"$"#)]
fn when_assigns_collection(world: &mut PastingWorld, name: String) {
    let col_id = *world
        .collections_by_name
        .get(&name)
        .expect("collection exists");
    let latest = world.primary().recent().into_iter().next().expect("latest");
    world
        .primary()
        .manage
        .assign_collection(latest.id, col_id)
        .expect("assign collection");
}

#[when(
    regex = r#"^the user copies rich HTML "([^"]+)" with plain text "([^"]+)" from app "([^"]+)"$"#
)]
fn when_copies_rich_html(world: &mut PastingWorld, html: String, plain: String, app: String) {
    world
        .primary()
        .capture
        .execute(RawClipboardCapture {
            plain_text: Some(plain),
            rich_bytes: Some(("html".into(), html.into_bytes())),
            image_png: None,
            files: vec![],
            source_app: Some(source_app_for_name(&app)),
            pasteboard_markers: vec![],
        })
        .expect("capture rich html");
}

#[when(regex = r#"^the user pastes the latest item in "([^"]+)" mode$"#)]
fn when_pastes_latest(world: &mut PastingWorld, mode: String) {
    let latest = world.primary().recent().into_iter().next().expect("latest");
    let paste_mode = match mode.as_str() {
        "plain_text" => PasteMode::PlainTextOnly,
        _ => PasteMode::Original,
    };
    world
        .primary()
        .paste
        .execute(latest.id, paste_mode)
        .expect("paste latest");
}

#[when("the user deletes the latest history item")]
fn when_deletes_latest(world: &mut PastingWorld) {
    let latest = world.primary().recent().into_iter().next().expect("latest");
    world.primary().manage.delete_item(latest.id).expect("delete");
}

#[when(regex = r#"^"([^"]+)" copies text "([^"]+)" from app "([^"]+)"$"#)]
fn when_device_copies(world: &mut PastingWorld, device: String, text: String, app: String) {
    world.clock.advance_secs(1);
    world
        .device(&device)
        .capture
        .execute(RawClipboardCapture {
            plain_text: Some(text),
            rich_bytes: None,
            image_png: None,
            files: vec![],
            source_app: Some(source_app_for_name(&app)),
            pasteboard_markers: vec![],
        })
        .expect("device capture");
}

#[when(regex = r#"^"([^"]+)" syncs with the server$"#)]
fn when_device_syncs(world: &mut PastingWorld, device: String) {
    world
        .device(&device)
        .sync
        .as_ref()
        .expect("sync configured")
        .sync_once(50)
        .expect("sync succeeds");
}

#[when(regex = r#"^"([^"]+)" deletes its latest history item$"#)]
fn when_device_deletes_latest(world: &mut PastingWorld, device: String) {
    let dev = world.device(&device);
    let latest = dev.recent().into_iter().next().expect("latest");
    dev.manage.delete_item(latest.id).expect("delete");
}

#[when(regex = r#"^"([^"]+)" pins its latest history item$"#)]
fn when_device_pins_latest(world: &mut PastingWorld, device: String) {
    let dev = world.device(&device);
    let latest = dev.recent().into_iter().next().expect("latest");
    dev.manage.set_pinned(latest.id, true).expect("pin");
}

#[when("the user presses Down arrow")]
fn when_presses_down(world: &mut PastingWorld) {
    world.popover.move_selection(1);
}

#[when("the user presses Up arrow")]
fn when_presses_up(world: &mut PastingWorld) {
    world.popover.move_selection(-1);
}

#[when(regex = r#"^the user types "([^"]+)" into the popover$"#)]
fn when_types_into_popover(world: &mut PastingWorld, query: String) {
    world.popover.search_query.push_str(&query);
    world.popover.selected_index = 0;
    let dev = world.devices.get(&world.primary_device).expect("primary");
    world.popover.refresh(dev);
}

#[when("the user presses Escape")]
fn when_presses_escape(world: &mut PastingWorld) {
    if world.popover.search_query.is_empty() {
        world.popover.is_open = false;
    } else {
        world.popover.search_query.clear();
        let dev = world.devices.get(&world.primary_device).expect("primary");
        world.popover.refresh(dev);
    }
}

#[when("the user presses Shift+Enter")]
fn when_presses_shift_enter(world: &mut PastingWorld) {
    let selected = world.popover.items[world.popover.selected_index].id;
    world
        .primary()
        .paste
        .execute(selected, PasteMode::PlainTextOnly)
        .expect("shift-enter paste");
    world.popover.is_open = false;
}

// --- Then steps ---

#[then(regex = r#"^the latest history item has kind "([^"]+)"$"#)]
fn then_latest_kind(world: &mut PastingWorld, expected: String) {
    let latest = world.primary().recent().into_iter().next().expect("latest");
    assert_eq!(kind_label_snake(latest.kind()), expected);
}

#[then(regex = r#"^the latest history item shows source app "([^"]+)"$"#)]
fn then_latest_source_app(world: &mut PastingWorld, expected: String) {
    let latest = world.primary().recent().into_iter().next().expect("latest");
    assert_eq!(
        latest.source_app.as_ref().map(|a| a.display_name.as_str()),
        Some(expected.as_str())
    );
}

#[then(regex = r#"^the history contains (\d+) items$"#)]
fn then_history_count(world: &mut PastingWorld, expected: usize) {
    assert_eq!(world.primary().recent().len(), expected);
}

#[then("the history is empty")]
fn then_history_empty(world: &mut PastingWorld) {
    assert_eq!(world.primary().recent().len(), 0);
}

#[then(regex = r#"^the latest history item preview title is "([^"]+)"$"#)]
fn then_latest_preview_title_eq(world: &mut PastingWorld, expected: String) {
    let latest = world.primary().recent().into_iter().next().expect("latest");
    assert_eq!(latest.payload.preview_title(), expected);
}

#[then(regex = r#"^the latest history item preview title contains "([^"]+)"$"#)]
fn then_latest_preview_title_contains(world: &mut PastingWorld, expected: String) {
    let latest = world.primary().recent().into_iter().next().expect("latest");
    assert!(
        latest.payload.preview_title().contains(&expected),
        "expected '{}' to contain '{}'",
        latest.payload.preview_title(),
        expected
    );
}

#[then(regex = r#"^the sync outbox has (\d+) pending changes$"#)]
fn then_outbox_count(world: &mut PastingWorld, expected: usize) {
    let pending = world.primary().store.pending(100).expect("outbox pending");
    assert_eq!(pending.len(), expected);
}

#[then(regex = r#"^searching history for "([^"]+)" returns (\d+) items?$"#)]
fn then_search_count(world: &mut PastingWorld, query: String, expected: usize) {
    let results = world
        .primary()
        .search
        .execute(&HistoryFilter {
            query: Some(query),
            ..HistoryFilter::recent(50)
        })
        .expect("search");
    assert_eq!(results.len(), expected);
}

#[then(regex = r#"^filtering history by collection "([^"]+)" returns (\d+) items?$"#)]
fn then_filter_collection_count(world: &mut PastingWorld, name: String, expected: usize) {
    let col_id = *world.collections_by_name.get(&name).expect("col id");
    let results = world
        .primary()
        .search
        .execute(&HistoryFilter {
            collection_id: Some(col_id),
            ..HistoryFilter::recent(50)
        })
        .expect("filter collection");
    assert_eq!(results.len(), expected);
}

#[then(regex = r#"^the (?:system )?clipboard received plain text "([^"]+)"$"#)]
fn then_clipboard_plain(world: &mut PastingWorld, expected: String) {
    assert_eq!(
        world.primary().clipboard.last_plain().as_deref(),
        Some(expected.as_str())
    );
}

#[then("auto-paste was triggered")]
fn then_autopaste_triggered(world: &mut PastingWorld) {
    assert!(world.primary().clipboard.was_paste_triggered());
}

#[then(regex = r#"^every record stored on the sync server is opaque ciphertext hiding "([^"]+)"$"#)]
fn then_server_hides_plaintext(world: &mut PastingWorld, needle: String) {
    let log = world.server.log.lock().expect("server log");
    assert!(!log.is_empty(), "expected encrypted records on server");
    for record in log.iter() {
        let lossy = String::from_utf8_lossy(&record.envelope.ciphertext);
        assert!(
            !lossy.contains(&needle),
            "plaintext '{needle}' leaked in server ciphertext"
        );
    }
}

#[then(regex = r#"^"([^"]+)" history contains (\d+) items?$"#)]
fn then_device_history_count(world: &mut PastingWorld, device: String, expected: usize) {
    assert_eq!(world.device(&device).recent().len(), expected);
}

#[then(regex = r#"^the latest item on "([^"]+)" has source app "([^"]+)"$"#)]
fn then_device_latest_app(world: &mut PastingWorld, device: String, expected: String) {
    let latest = world
        .device(&device)
        .recent()
        .into_iter()
        .next()
        .expect("latest");
    assert_eq!(
        latest.source_app.as_ref().map(|a| a.display_name.as_str()),
        Some(expected.as_str())
    );
}

#[then(regex = r#"^the latest item on "([^"]+)" is pinned$"#)]
fn then_device_latest_pinned(world: &mut PastingWorld, device: String) {
    let latest = world
        .device(&device)
        .recent()
        .into_iter()
        .next()
        .expect("latest");
    assert!(latest.is_pinned);
}

#[then(regex = r#"^syncing "([^"]+)" fails with a decryption error$"#)]
fn then_sync_fails_decryption(world: &mut PastingWorld, device: String) {
    let err = world
        .device(&device)
        .sync
        .as_ref()
        .expect("sync")
        .sync_once(50)
        .expect_err("expected decryption failure");
    assert!(
        matches!(err, DomainError::Crypto(_)),
        "expected DomainError::Crypto, got {err:?}"
    );
}

#[then("the preview pane guides the user to press Cmd+C anywhere")]
fn then_preview_empty_guidance(world: &mut PastingWorld) {
    let msg = world
        .popover
        .empty_guidance
        .as_deref()
        .expect("expected empty guidance");
    assert!(msg.contains("⌘C"));
}

#[then(regex = r#"^the history rail has (\d+) items?$"#)]
fn then_rail_count(world: &mut PastingWorld, expected: usize) {
    assert_eq!(world.popover.items.len(), expected);
}

#[then(regex = r#"^the selected history index is (\d+)$"#)]
fn then_selected_index(world: &mut PastingWorld, expected: usize) {
    assert_eq!(world.popover.selected_index, expected);
}

#[then(regex = r#"^the active preview item has kind "([^"]+)"$"#)]
fn then_active_preview_kind(world: &mut PastingWorld, expected: String) {
    let item = &world.popover.items[world.popover.selected_index];
    assert_eq!(kind_label_snake(item.kind()), expected);
}

#[then("the search query is empty")]
fn then_search_empty(world: &mut PastingWorld) {
    assert_eq!(world.popover.search_query, "");
}

#[then("the popover remains open")]
fn then_popover_open(world: &mut PastingWorld) {
    assert!(world.popover.is_open);
}

#[then("the popover is dismissed")]
fn then_popover_dismissed(world: &mut PastingWorld) {
    assert!(!world.popover.is_open);
}

#[given("a running Pasting sync server")]
async fn given_running_server(world: &mut PastingWorld) {
    let state = build_in_memory_state("bdd-test-jwt-secret-key-at-least-32-bytes");
    let router = build_router(state);
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral server port");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    world.live_server_url = Some(format!("http://{addr}"));
}

#[given(
    regex = r#"^user "([^"]+)" registers device "([^"]+)" and device "([^"]+)" sharing E2EE passphrase "([^"]+)"$"#
)]
async fn given_user_registers_two_devices(
    world: &mut PastingWorld,
    email: String,
    dev_a: String,
    dev_b: String,
    passphrase: String,
) {
    let base_url = world.live_server_url.clone().expect("live server started");
    let base_a = base_url.clone();
    let email_a = email.clone();
    let name_a = dev_a.clone();
    let name_b = dev_b.clone();
    let id_a = DeviceId::new(dev_a.to_ascii_lowercase().replace(' ', "-")).expect("id a");
    let id_b = DeviceId::new(dev_b.to_ascii_lowercase().replace(' ', "-")).expect("id b");
    let first_dev_id = id_a.clone();
    let second_dev_id = id_b.clone();

    let (reg_a, reg_b) = tokio::task::spawn_blocking(move || {
        let client = HttpSyncClient::new(&base_a).expect("http client");
        let a = client
            .register_device(&RegisterDeviceRequest {
                email: email_a.clone(),
                device_id: first_dev_id,
                device_name: name_a,
                platform: "macos".into(),
            })
            .expect("register a");
        let b = client
            .register_device(&RegisterDeviceRequest {
                email: email_a,
                device_id: second_dev_id,
                device_name: name_b,
                platform: "android".into(),
            })
            .expect("register b");
        (a, b)
    })
    .await
    .expect("spawn_blocking register");

    world.primary_device.clone_from(&dev_a);
    world.devices.insert(
        dev_a.clone(),
        DeviceNode::new_http(
            &dev_a,
            world.clock.clone(),
            base_url.clone(),
            reg_a.access_token,
            reg_a.user_id,
            id_a,
            passphrase.clone(),
        ),
    );
    world.devices.insert(
        dev_b.clone(),
        DeviceNode::new_http(
            &dev_b,
            world.clock.clone(),
            base_url,
            reg_b.access_token,
            reg_b.user_id,
            id_b,
            passphrase,
        ),
    );
}

#[given(
    regex = r#"^user "([^"]+)" registers device "([^"]+)" sharing E2EE passphrase "([^"]+)"$"#
)]
async fn given_user_registers_one_device(
    world: &mut PastingWorld,
    email: String,
    dev_name: String,
    passphrase: String,
) {
    let base_url = world.live_server_url.clone().expect("live server started");
    let dev_id = DeviceId::new(dev_name.to_ascii_lowercase().replace(' ', "-")).expect("id");
    let base_req = base_url.clone();
    let name_req = dev_name.clone();
    let id_req = dev_id.clone();

    let reg = tokio::task::spawn_blocking(move || {
        HttpSyncClient::new(&base_req)
            .expect("http client")
            .register_device(&RegisterDeviceRequest {
                email,
                device_id: id_req,
                device_name: name_req,
                platform: "macos".into(),
            })
            .expect("register")
    })
    .await
    .expect("spawn_blocking register");

    world.devices.insert(
        dev_name.clone(),
        DeviceNode::new_http(
            &dev_name,
            world.clock.clone(),
            base_url,
            reg.access_token,
            reg.user_id,
            dev_id,
            passphrase,
        ),
    );
}

#[when("an unauthenticated client attempts to pull sync deltas")]
async fn when_unauth_pull(world: &mut PastingWorld) {
    let url = format!(
        "{}/v1/sync/pull",
        world.live_server_url.as_deref().expect("live server")
    );
    let status = tokio::task::spawn_blocking(move || {
        reqwest::blocking::Client::new()
            .post(url)
            .json(&PullDeltasRequest {
                device_id: DeviceId::new("anon-device").expect("anon id"),
                since_seq: 0,
                limit: 10,
            })
            .send()
            .expect("send unauth pull")
            .status()
            .as_u16()
    })
    .await
    .expect("spawn_blocking unauth pull");
    world.last_http_status = Some(status);
}

#[when(regex = r#"^"([^"]+)" syncs over HTTP with the live server$"#)]
async fn when_device_syncs_http(world: &mut PastingWorld, device: String) {
    let dev = world.device(&device);
    let (base_url, token, user_id, device_id, passphrase) = dev
        .http_endpoint
        .clone()
        .expect("http endpoint configured");
    let store = dev.store.clone();
    tokio::task::spawn_blocking(move || {
        let client = Arc::new(
            HttpSyncClient::new(&base_url)
                .expect("http client")
                .with_token(token),
        );
        let bundle = DerivedKeyBundle::from_passphrase(
            passphrase.as_bytes(),
            b"0123456789abcdef_pasting_bdd",
        )
        .expect("derive key bundle");
        let crypto = Arc::new(XChaCha20Crypto::new("bdd-http-key-v1", bundle.payload_key));
        let sync = SyncService::new(
            &user_id,
            device_id,
            store.clone(),
            store.clone(),
            store,
            crypto,
            client,
        );
        sync.sync_once(50).expect("http sync succeeds");
    })
    .await
    .expect("spawn_blocking sync");
}

#[when(
    regex = r#"^"([^"]+)" requests a Cloudflare R2 upload ticket for a (\d+) byte encrypted blob$"#
)]
async fn when_requests_r2_ticket(world: &mut PastingWorld, device: String, size_bytes: u64) {
    let dev = world.device(&device);
    let (base_url, token, user_id, _device_id, _passphrase) = dev
        .http_endpoint
        .clone()
        .expect("http endpoint configured");
    let ticket = tokio::task::spawn_blocking(move || {
        HttpSyncClient::new(&base_url)
            .expect("http client")
            .with_token(token)
            .request_blob_ticket(&BlobTicketRequest {
                blob_id: BlobId::from_bytes(b"bdd-encrypted-r2-blob"),
                size_bytes,
                direction: BlobTransferDirection::Upload,
            })
            .expect("request r2 ticket")
    })
    .await
    .expect("spawn_blocking ticket");
    world.last_blob_ticket = Some(ticket);
    world.last_ticket_user_id = Some(user_id);
}

#[then(regex = r#"^the server responds with status (\d+)$"#)]
fn then_server_status(world: &mut PastingWorld, expected: u16) {
    assert_eq!(world.last_http_status, Some(expected));
}

#[then("the server returns a valid SigV4 presigned R2 URL scoped to that user")]
fn then_valid_sigv4_r2_url(world: &mut PastingWorld) {
    let ticket = world.last_blob_ticket.as_ref().expect("blob ticket");
    let user_id = world.last_ticket_user_id.as_deref().expect("user_id");
    assert!(ticket.presigned_url.contains("X-Amz-Algorithm=AWS4-HMAC-SHA256"));
    assert!(ticket.presigned_url.contains("X-Amz-Signature="));
    assert!(ticket.presigned_url.contains("X-Amz-Expires=300"));
    assert!(ticket.presigned_url.contains(&format!("users/{user_id}/blobs/")));
}

async fn spawn_mock_release_server(
    version: String,
    platform: String,
    payload: Vec<u8>,
    valid_checksum: bool,
) -> String {
    use std::collections::BTreeMap;

    use axum::Router;
    use axum::routing::get;
    use sha2::{Digest, Sha256};

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind release mock");
    let addr = listener.local_addr().expect("release mock addr");
    let base = format!("http://{addr}");

    let digest = if valid_checksum {
        hex::encode(Sha256::digest(&payload))
    } else {
        "0".repeat(64)
    };

    let mut artifacts = BTreeMap::new();
    artifacts.insert(
        platform,
        PlatformArtifact {
            url: format!("{base}/pasting-update.bin"),
            sha256: digest,
            installer_url: None,
        },
    );

    let manifest = ReleaseManifest {
        version,
        published_at: Utc::now(),
        notes: "BDD release test".into(),
        artifacts,
    };
    let manifest_json = serde_json::to_string(&manifest).expect("manifest json");

    let router = Router::new()
        .route("/latest.json", get(move || async move { manifest_json }))
        .route("/pasting-update.bin", get(move || async move { payload }));

    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    format!("{base}/latest.json")
}

#[given(
    regex = r#"^a release server hosting version "([^"]+)" with valid checksum for platform "([^"]+)"$"#
)]
async fn given_release_server_valid(world: &mut PastingWorld, version: String, platform: String) {
    let url = spawn_mock_release_server(
        version,
        platform,
        b"authentic-pasting-release-binary".to_vec(),
        true,
    )
    .await;
    world.release_manifest_url = Some(url);
}

#[given(
    regex = r#"^a release server hosting version "([^"]+)" with a mismatched checksum for platform "([^"]+)"$"#
)]
async fn given_release_server_tampered(
    world: &mut PastingWorld,
    version: String,
    platform: String,
) {
    let url = spawn_mock_release_server(
        version,
        platform,
        b"tampered-release-binary".to_vec(),
        false,
    )
    .await;
    world.release_manifest_url = Some(url);
}

#[when(regex = r#"^Pasting version "([^"]+)" on "([^"]+)" checks for updates$"#)]
async fn when_checks_for_updates(
    world: &mut PastingWorld,
    current_version: String,
    platform: String,
) {
    let url = world
        .release_manifest_url
        .clone()
        .expect("release server started");
    let found = tokio::task::spawn_blocking(move || {
        check_for_update(&url, &current_version, &platform).expect("check_for_update succeeds")
    })
    .await
    .expect("spawn_blocking check_for_update");
    world.offered_update = found;
}

#[then(regex = r#"^an update to version "([^"]+)" is offered$"#)]
fn then_update_offered(world: &mut PastingWorld, expected: String) {
    let info = world.offered_update.as_ref().expect("expected update");
    assert_eq!(info.version, expected);
}

#[then("no update is offered")]
fn then_no_update(world: &mut PastingWorld) {
    assert!(world.offered_update.is_none());
}

#[then("downloading the offered update succeeds with verified integrity")]
async fn then_download_verified(world: &mut PastingWorld) {
    let artifact = world
        .offered_update
        .as_ref()
        .expect("offered update")
        .artifact
        .clone();
    let dir = tempfile::tempdir().expect("temp dir");
    let dir_path = dir.path().to_path_buf();
    let saved = tokio::task::spawn_blocking(move || {
        download_and_verify_artifact(&artifact, &dir_path).expect("verified download")
    })
    .await
    .expect("spawn_blocking download");
    assert!(saved.exists());
}

#[then("downloading the offered update is rejected with a checksum error")]
async fn then_download_rejected(world: &mut PastingWorld) {
    let artifact = world
        .offered_update
        .as_ref()
        .expect("offered update")
        .artifact
        .clone();
    let dir = tempfile::tempdir().expect("temp dir");
    let dir_path = dir.path().to_path_buf();
    let err = tokio::task::spawn_blocking(move || {
        download_and_verify_artifact(&artifact, &dir_path).expect_err("checksum mismatch rejected")
    })
    .await
    .expect("spawn_blocking download");
    assert!(matches!(err, DomainError::Crypto(_)));
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let features_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/features");
    PastingWorld::cucumber()
        .fail_on_skipped()
        .run_and_exit(features_dir)
        .await;
}
