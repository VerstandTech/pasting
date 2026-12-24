//! Standalone Axum E2EE sync server for Pasting (`HTTP` + `WebSocket` wakeup).

use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use pasting_protocol::{
    BlobTicketRequest, HealthResponse, PullDeltasRequest, PushDeltasRequest, RegisterDeviceRequest,
    SyncWakeupEvent,
};
use pasting_server_app::{ServerError, SyncServerApp};
use pasting_server_infra::{
    BroadcastWakeupHub, CloudflareR2Config, CloudflareR2Presigner, HmacTokenService,
    InMemoryServerStore,
};
use serde_json::json;
use tokio::sync::broadcast::error::RecvError;
use tower_http::trace::TraceLayer;

#[derive(Clone)]
pub struct ServerState {
    pub app: Arc<SyncServerApp>,
    pub wakeup: Arc<BroadcastWakeupHub>,
}

struct ApiError(ServerError);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, message) = match self.0 {
            ServerError::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized".to_string()),
            ServerError::Forbidden => (StatusCode::FORBIDDEN, "forbidden".to_string()),
            ServerError::Validation(msg) => (StatusCode::BAD_REQUEST, msg),
            ServerError::PayloadTooLarge(msg) => (StatusCode::PAYLOAD_TOO_LARGE, msg),
            ServerError::Storage(msg) | ServerError::Crypto(msg) => {
                tracing::error!("internal server error: {msg}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal server error".to_string(),
                )
            }
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

impl From<ServerError> for ApiError {
    fn from(err: ServerError) -> Self {
        Self(err)
    }
}

pub fn build_router(state: ServerState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/v1/auth/register", post(register_device))
        .route("/v1/sync/push", post(push_deltas))
        .route("/v1/sync/pull", post(pull_deltas))
        .route("/v1/blobs/ticket", post(issue_blob_ticket))
        .route("/v1/sync/ws", get(ws_wakeup))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

pub fn build_in_memory_state(jwt_secret: &str) -> ServerState {
    let store = Arc::new(InMemoryServerStore::new());
    let wakeup = Arc::new(BroadcastWakeupHub::new());
    let presigner = Arc::new(
        CloudflareR2Presigner::new(CloudflareR2Config::placeholder())
            .expect("valid placeholder R2 config"),
    );
    let tokens = Arc::new(HmacTokenService::new(jwt_secret.as_bytes()).expect("valid JWT secret"));
    let app = Arc::new(SyncServerApp::new(
        store.clone(),
        store.clone(),
        store,
        presigner,
        tokens,
        wakeup.clone(),
    ));
    ServerState { app, wakeup }
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    })
}

async fn register_device(
    State(state): State<ServerState>,
    Json(req): Json<RegisterDeviceRequest>,
) -> Result<Json<pasting_protocol::RegisterDeviceResponse>, ApiError> {
    Ok(Json(state.app.register_device(req).await?))
}

async fn push_deltas(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(req): Json<PushDeltasRequest>,
) -> Result<Json<pasting_protocol::PushDeltasResponse>, ApiError> {
    let auth_header = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    let auth = state.app.authenticate_bearer(auth_header).await?;
    Ok(Json(state.app.push_deltas(&auth, req).await?))
}

async fn pull_deltas(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(req): Json<PullDeltasRequest>,
) -> Result<Json<pasting_protocol::PullDeltasResponse>, ApiError> {
    let auth_header = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    let auth = state.app.authenticate_bearer(auth_header).await?;
    Ok(Json(state.app.pull_deltas(&auth, req).await?))
}

async fn issue_blob_ticket(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Json(req): Json<BlobTicketRequest>,
) -> Result<Json<pasting_protocol::BlobTicketResponse>, ApiError> {
    let auth_header = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    let auth = state.app.authenticate_bearer(auth_header).await?;
    Ok(Json(state.app.issue_blob_ticket(&auth, req).await?))
}

async fn ws_wakeup(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Query(params): Query<std::collections::HashMap<String, String>>,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let auth = if let Some(header_val) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        state.app.authenticate_bearer(Some(header_val)).await?
    } else if let Some(token) = params.get("token") {
        state.app.authenticate_token(token).await?
    } else {
        return Err(ApiError(ServerError::Unauthorized));
    };

    let rx = state.wakeup.subscribe(&auth.user_id);
    Ok(ws.on_upgrade(move |socket| handle_wakeup_socket(socket, rx, auth.device_id)))
}

async fn handle_wakeup_socket(
    mut socket: WebSocket,
    mut rx: tokio::sync::broadcast::Receiver<SyncWakeupEvent>,
    connected_device: pasting_domain::DeviceId,
) {
    loop {
        match rx.recv().await {
            Ok(event) => {
                // Skip echoing a device's own push notification back to itself
                if let SyncWakeupEvent::NewDeltas {
                    ref origin_device_id,
                    ..
                } = event
                    && origin_device_id == &connected_device
                {
                    continue;
                }
                let Ok(text) = serde_json::to_string(&event) else {
                    continue;
                };
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => break,
        }
    }
}
