use std::sync::Arc;
use std::time::Duration;

use pasting_application::{CaptureClipUseCase, DeviceContext, SearchHistoryUseCase, SyncService};
use pasting_domain::ports::{HistoryFilter, SystemClock};
use pasting_domain::{BlobId, DeviceId, PrivacyPolicy, RawClipboardCapture, SourceApp};
use pasting_infra_local::{
    DerivedKeyBundle, FsBlobStore, HttpSyncClient, SqliteStore, XChaCha20Crypto,
};
use pasting_protocol::{
    BlobTicketRequest, BlobTransferDirection, HealthResponse, RegisterDeviceRequest,
    SyncWakeupEvent,
};
use pasting_server::{build_in_memory_state, build_router};
use tokio::net::TcpListener;

async fn spawn_test_server() -> (String, Arc<pasting_server_infra::BroadcastWakeupHub>) {
    let state = build_in_memory_state("test-jwt-secret-key-at-least-32-bytes");
    let wakeup = state.wakeup.clone();
    let router = build_router(state);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    (format!("http://{addr}"), wakeup)
}

#[allow(clippy::too_many_lines)]
#[tokio::test]
async fn live_http_e2ee_sync_r2_ticket_and_wakeup_event() {
    let (base_url, wakeup) = spawn_test_server().await;

    // 1. Health endpoint
    let health_url = format!("{base_url}/health");
    let health: HealthResponse = tokio::task::spawn_blocking(move || {
        reqwest::blocking::get(health_url)
            .unwrap()
            .json::<HealthResponse>()
            .unwrap()
    })
    .await
    .unwrap();
    assert_eq!(health.status, "ok");

    // 2. Register two devices for the same user
    let base_reg = base_url.clone();
    let (reg_a, reg_b) = tokio::task::spawn_blocking(move || {
        let client = HttpSyncClient::new(&base_reg).unwrap();
        let a = client
            .register_device(&RegisterDeviceRequest {
                email: "mateo@verstand.dev".into(),
                device_id: DeviceId::new("macbook-pro").unwrap(),
                device_name: "MacBook Pro".into(),
                platform: "macos".into(),
            })
            .unwrap();
        let b = client
            .register_device(&RegisterDeviceRequest {
                email: "mateo@verstand.dev".into(),
                device_id: DeviceId::new("pixel-9").unwrap(),
                device_name: "Pixel 9".into(),
                platform: "android".into(),
            })
            .unwrap();
        (a, b)
    })
    .await
    .unwrap();
    assert_eq!(reg_a.user_id, reg_b.user_id);

    // Subscribe to real-time wakeup channel before Device A pushes
    let mut rx = wakeup.subscribe(&reg_a.user_id);

    // 3. Device A captures clip, encrypts with XChaCha20-Poly1305, pushes over live HTTP
    let dir_a = tempfile::tempdir().unwrap();
    let store_a = Arc::new(SqliteStore::open_in_memory().unwrap());
    let store_b = Arc::new(SqliteStore::open_in_memory().unwrap());
    let blobs_a = Arc::new(FsBlobStore::open(dir_a.path()).unwrap());
    let clock = Arc::new(SystemClock);

    let capture_a = CaptureClipUseCase::new(
        store_a.clone(),
        blobs_a,
        store_a.clone(),
        clock,
        DeviceContext {
            device_id: reg_a.device_id.clone(),
            device_name: "MacBook Pro".into(),
        },
        PrivacyPolicy::default(),
    );
    capture_a
        .execute(RawClipboardCapture {
            plain_text: Some("https://linear.app/verstand/issue/PST-42".into()),
            rich_bytes: None,
            image_png: None,
            files: vec![],
            source_app: Some(SourceApp {
                bundle_id: "com.google.Chrome".into(),
                display_name: "Chrome".into(),
                icon_blob_id: None,
                accent_hex: Some("#3B82F6".into()),
            }),
            pasteboard_markers: vec![],
        })
        .unwrap();

    let bundle = DerivedKeyBundle::from_passphrase(
        b"mateo-sync-passphrase",
        b"0123456789abcdef_e2e_salt",
    )
    .unwrap();
    let crypto = Arc::new(XChaCha20Crypto::new("k1", bundle.payload_key));

    let base_sync = base_url.clone();
    let user_id = reg_a.user_id.clone();
    let mac_store = store_a.clone();
    let pixel_store = store_b.clone();
    let crypto_a = crypto.clone();
    let crypto_b = crypto;

    let (report_a, report_b) = tokio::task::spawn_blocking(move || {
        let http_a = Arc::new(HttpSyncClient::new(&base_sync).unwrap().with_token(reg_a.access_token));
        let http_b = Arc::new(HttpSyncClient::new(&base_sync).unwrap().with_token(reg_b.access_token));

        let sync_a = SyncService::new(
            &user_id,
            reg_a.device_id,
            mac_store.clone(),
            mac_store.clone(),
            mac_store,
            crypto_a,
            http_a,
        );
        let sync_b = SyncService::new(
            &user_id,
            reg_b.device_id,
            pixel_store.clone(),
            pixel_store.clone(),
            pixel_store,
            crypto_b,
            http_b,
        );

        let a = sync_a.sync_once(50).unwrap();
        let b = sync_b.sync_once(50).unwrap();
        (a, b)
    })
    .await
    .unwrap();

    assert_eq!(report_a.pushed, 1);
    assert_eq!(report_b.merged, 1);

    let items_b = SearchHistoryUseCase::new(store_b)
        .execute(&HistoryFilter::recent(10))
        .unwrap();
    assert_eq!(items_b.len(), 1);
    assert_eq!(items_b[0].source_app.as_ref().unwrap().display_name, "Chrome");

    // 4. Wakeup broadcast received NewDeltas event for peer devices
    let event = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .expect("wakeup timed out")
        .expect("wakeup recv");
    assert!(matches!(
        event,
        SyncWakeupEvent::NewDeltas { latest_sync_seq: 1, .. }
    ));

    // 5. Cloudflare R2 presigned upload ticket endpoint
    let base_r2 = base_url;
    let tok_r2 = tokio::task::spawn_blocking(move || {
        let client = HttpSyncClient::new(&base_r2).unwrap();
        let reg = client
            .register_device(&RegisterDeviceRequest {
                email: "sofia@verstand.dev".into(),
                device_id: DeviceId::new("sofia-air").unwrap(),
                device_name: "Sofia Air".into(),
                platform: "macos".into(),
            })
            .unwrap();
        let authed = client.with_token(reg.access_token);
        let blob_id = BlobId::from_bytes(b"encrypted-r2-blob-payload");
        let t1 = authed
            .request_blob_ticket(&BlobTicketRequest {
                blob_id: blob_id.clone(),
                size_bytes: 4096,
                direction: BlobTransferDirection::Upload,
            })
            .unwrap();
        let t2 = authed
            .request_blob_ticket(&BlobTicketRequest {
                blob_id,
                size_bytes: 4096,
                direction: BlobTransferDirection::Upload,
            })
            .unwrap();
        (reg.user_id, t1, t2)
    })
    .await
    .unwrap();

    assert!(tok_r2.1.presigned_url.contains("AWS4-HMAC-SHA256"));
    assert!(tok_r2.1.presigned_url.contains(&format!("users/{}/blobs/", tok_r2.0)));
    assert!(!tok_r2.1.already_exists);
    assert!(tok_r2.2.already_exists);
}
