use std::net::SocketAddr;
use std::sync::Arc;

use pasting_server::{ServerState, build_in_memory_state, build_router};
use pasting_server_app::SyncServerApp;
use pasting_server_infra::{
    BroadcastWakeupHub, CloudflareR2Config, CloudflareR2Presigner, HmacTokenService,
    PostgresServerStore,
};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "pasting_server=info,tower_http=info".into()),
        )
        .init();

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8080);

    let jwt_secret = std::env::var("JWT_SECRET")
        .unwrap_or_else(|_| "dev-only-jwt-secret-change-me-in-prod".into());

    let backend = std::env::var("STORAGE_BACKEND").unwrap_or_else(|_| "memory".into());

    let state = if backend == "postgres" {
        let database_url =
            std::env::var("DATABASE_URL").expect("DATABASE_URL is required for postgres backend");
        let r2_config = CloudflareR2Config {
            account_id: std::env::var("R2_ACCOUNT_ID").expect("R2_ACCOUNT_ID required"),
            bucket: std::env::var("R2_BUCKET").expect("R2_BUCKET required"),
            access_key_id: std::env::var("R2_ACCESS_KEY_ID").expect("R2_ACCESS_KEY_ID required"),
            secret_access_key: std::env::var("R2_SECRET_ACCESS_KEY")
                .expect("R2_SECRET_ACCESS_KEY required"),
            endpoint_override: std::env::var("R2_ENDPOINT_OVERRIDE").ok(),
        };

        let store = Arc::new(
            PostgresServerStore::connect(&database_url)
                .await
                .expect("connect PostgreSQL"),
        );
        store.run_migrations().await.expect("run migrations");

        let presigner =
            Arc::new(CloudflareR2Presigner::new(r2_config).expect("init Cloudflare R2 presigner"));
        let tokens = Arc::new(HmacTokenService::new(jwt_secret.as_bytes()).expect("init JWT"));
        let wakeup = Arc::new(BroadcastWakeupHub::new());
        let app = Arc::new(SyncServerApp::new(
            store.clone(),
            store.clone(),
            store,
            presigner,
            tokens,
            wakeup.clone(),
        ));

        ServerState { app, wakeup }
    } else {
        tracing::warn!("Running with in-memory storage (set STORAGE_BACKEND=postgres for prod)");
        build_in_memory_state(&jwt_secret)
    };

    let router = build_router(state);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    tracing::info!(%addr, "Pasting E2EE sync server listening");

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("bind TCP listener");

    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("serve axum");
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("Shutting down Pasting sync server");
}
