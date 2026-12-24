use pasting_application::SyncTransport;
use pasting_domain::{DomainError, DomainResult};
use pasting_protocol::{
    BlobTicketRequest, BlobTicketResponse, PullDeltasRequest, PullDeltasResponse,
    PushDeltasRequest, PushDeltasResponse, RegisterDeviceRequest, RegisterDeviceResponse,
};
use reqwest::blocking::Client;

/// Blocking HTTP client adapter connecting local `SyncService` to `apps/server`.
///
/// Always execute calls off the main UI thread (or via `tokio::task::spawn_blocking` inside async tests).
#[derive(Clone)]
pub struct HttpSyncClient {
    base_url: String,
    access_token: Option<String>,
    client: Client,
}

impl HttpSyncClient {
    pub fn new(base_url: impl Into<String>) -> DomainResult<Self> {
        let client = Client::builder()
            .build()
            .map_err(|err| DomainError::Sync(format!("init http sync client: {err}")))?;
        Ok(Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            access_token: None,
            client,
        })
    }

    #[must_use]
    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.access_token = Some(token.into());
        self
    }

    pub fn register_device(
        &self,
        req: &RegisterDeviceRequest,
    ) -> DomainResult<RegisterDeviceResponse> {
        let url = format!("{}/v1/auth/register", self.base_url);
        let resp = self
            .client
            .post(url)
            .json(req)
            .send()
            .map_err(|err| DomainError::Sync(format!("register request failed: {err}")))?;

        let status = resp.status();
        if !status.is_success() {
            return Err(DomainError::Sync(format!(
                "register failed with status {status}"
            )));
        }
        resp.json::<RegisterDeviceResponse>()
            .map_err(|err| DomainError::Sync(format!("decode register response: {err}")))
    }

    pub fn request_blob_ticket(&self, req: &BlobTicketRequest) -> DomainResult<BlobTicketResponse> {
        let token = self
            .access_token
            .as_deref()
            .ok_or_else(|| DomainError::Sync("missing bearer token".into()))?;
        let url = format!("{}/v1/blobs/ticket", self.base_url);
        let resp = self
            .client
            .post(url)
            .bearer_auth(token)
            .json(req)
            .send()
            .map_err(|err| DomainError::Sync(format!("blob ticket request failed: {err}")))?;

        let status = resp.status();
        if !status.is_success() {
            return Err(DomainError::Sync(format!(
                "blob ticket failed with status {status}"
            )));
        }
        resp.json::<BlobTicketResponse>()
            .map_err(|err| DomainError::Sync(format!("decode blob ticket response: {err}")))
    }
}

impl SyncTransport for HttpSyncClient {
    fn push_deltas(&self, req: PushDeltasRequest) -> DomainResult<PushDeltasResponse> {
        let token = self
            .access_token
            .as_deref()
            .ok_or_else(|| DomainError::Sync("missing bearer token".into()))?;
        let url = format!("{}/v1/sync/push", self.base_url);
        let resp = self
            .client
            .post(url)
            .bearer_auth(token)
            .json(&req)
            .send()
            .map_err(|err| DomainError::Sync(format!("push deltas failed: {err}")))?;

        let status = resp.status();
        if !status.is_success() {
            return Err(DomainError::Sync(format!(
                "push deltas failed with status {status}"
            )));
        }
        resp.json::<PushDeltasResponse>()
            .map_err(|err| DomainError::Sync(format!("decode push response: {err}")))
    }

    fn pull_deltas(&self, req: PullDeltasRequest) -> DomainResult<PullDeltasResponse> {
        let token = self
            .access_token
            .as_deref()
            .ok_or_else(|| DomainError::Sync("missing bearer token".into()))?;
        let url = format!("{}/v1/sync/pull", self.base_url);
        let resp = self
            .client
            .post(url)
            .bearer_auth(token)
            .json(&req)
            .send()
            .map_err(|err| DomainError::Sync(format!("pull deltas failed: {err}")))?;

        let status = resp.status();
        if !status.is_success() {
            return Err(DomainError::Sync(format!(
                "pull deltas failed with status {status}"
            )));
        }
        resp.json::<PullDeltasResponse>()
            .map_err(|err| DomainError::Sync(format!("decode pull response: {err}")))
    }
}
