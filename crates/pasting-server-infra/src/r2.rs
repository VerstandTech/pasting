use chrono::{DateTime, Duration, Utc};
use hmac::{Hmac, Mac};
use pasting_server_app::{ObjectPresigner, ServerError, ServerResult};
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

const R2_REGION: &str = "auto";
const R2_SERVICE: &str = "s3";

/// Configuration for Cloudflare R2 S3-compatible object storage.
#[derive(Debug, Clone)]
pub struct CloudflareR2Config {
    pub account_id: String,
    pub bucket: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    pub endpoint_override: Option<String>,
}

impl CloudflareR2Config {
    pub fn placeholder() -> Self {
        Self {
            account_id: "demo-account".into(),
            bucket: "pasting-blobs".into(),
            access_key_id: "demo-access-key".into(),
            secret_access_key: "demo-secret-key".into(),
            endpoint_override: None,
        }
    }

    fn base_endpoint(&self) -> String {
        self.endpoint_override.clone().unwrap_or_else(|| {
            format!("https://{}.r2.cloudflarestorage.com", self.account_id)
        })
    }
}

/// Generates AWS Signature Version 4 (`SigV4`) query-string presigned PUT/GET URLs
/// for Cloudflare R2 encrypted blob objects.
pub struct CloudflareR2Presigner {
    config: CloudflareR2Config,
}

impl CloudflareR2Presigner {
    pub fn new(config: CloudflareR2Config) -> ServerResult<Self> {
        if config.bucket.trim().is_empty()
            || config.access_key_id.trim().is_empty()
            || config.secret_access_key.trim().is_empty()
        {
            return Err(ServerError::Validation(
                "Cloudflare R2 bucket, access_key_id, and secret_access_key are required".into(),
            ));
        }
        Ok(Self { config })
    }

    pub fn presign_at(
        &self,
        method: &str,
        object_key: &str,
        expires_secs: u64,
        now: DateTime<Utc>,
    ) -> ServerResult<(String, DateTime<Utc>)> {
        let expires = expires_secs.clamp(1, 604_800);
        let endpoint = self.config.base_endpoint();
        let trimmed_endpoint = endpoint.trim_end_matches('/');
        let scheme_stripped = trimmed_endpoint
            .strip_prefix("https://")
            .or_else(|| trimmed_endpoint.strip_prefix("http://"))
            .unwrap_or(trimmed_endpoint);
        let host = scheme_stripped.split('/').next().unwrap_or(scheme_stripped);

        let clean_key = object_key.trim_start_matches('/');
        let encoded_bucket = encode_rfc3986(&self.config.bucket);
        let encoded_key = clean_key
            .split('/')
            .map(encode_rfc3986)
            .collect::<Vec<_>>()
            .join("/");
        let canonical_uri = format!("/{encoded_bucket}/{encoded_key}");

        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date_stamp = now.format("%Y%m%d").to_string();
        let credential_scope = format!("{date_stamp}/{R2_REGION}/{R2_SERVICE}/aws4_request");
        let credential = format!("{}/{credential_scope}", self.config.access_key_id);

        // Must remain sorted alphabetically by parameter name for AWS SigV4 canonical query string
        let mut params = [
            ("X-Amz-Algorithm", "AWS4-HMAC-SHA256".to_string()),
            ("X-Amz-Credential", credential),
            ("X-Amz-Date", amz_date.clone()),
            ("X-Amz-Expires", expires.to_string()),
            ("X-Amz-SignedHeaders", "host".to_string()),
        ];
        params.sort_by_key(|(k, _)| *k);

        let canonical_query = params
            .iter()
            .map(|(k, v)| format!("{}={}", encode_rfc3986(k), encode_rfc3986(v)))
            .collect::<Vec<_>>()
            .join("&");

        let canonical_headers = format!("host:{host}\n");
        let canonical_request = format!(
            "{method}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\nhost\nUNSIGNED-PAYLOAD"
        );

        let req_hash = hex::encode(Sha256::digest(canonical_request.as_bytes()));
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{credential_scope}\n{req_hash}"
        );

        let signing_key = derive_signing_key(&self.config.secret_access_key, &date_stamp)?;
        let signature = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes())?);

        let url = format!(
            "{trimmed_endpoint}{canonical_uri}?{canonical_query}&X-Amz-Signature={signature}"
        );
        let expires_at = now + Duration::seconds(i64::try_from(expires).unwrap_or(300));

        Ok((url, expires_at))
    }
}

impl ObjectPresigner for CloudflareR2Presigner {
    fn presign_put(
        &self,
        object_key: &str,
        expires_secs: u64,
    ) -> ServerResult<(String, DateTime<Utc>)> {
        self.presign_at("PUT", object_key, expires_secs, Utc::now())
    }

    fn presign_get(
        &self,
        object_key: &str,
        expires_secs: u64,
    ) -> ServerResult<(String, DateTime<Utc>)> {
        self.presign_at("GET", object_key, expires_secs, Utc::now())
    }
}

fn derive_signing_key(secret: &str, date_stamp: &str) -> ServerResult<Vec<u8>> {
    let initial = format!("AWS4{secret}");
    let k_date = hmac_sha256(initial.as_bytes(), date_stamp.as_bytes())?;
    let k_region = hmac_sha256(&k_date, R2_REGION.as_bytes())?;
    let k_service = hmac_sha256(&k_region, R2_SERVICE.as_bytes())?;
    hmac_sha256(&k_service, b"aws4_request")
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> ServerResult<Vec<u8>> {
    let mut mac = HmacSha256::new_from_slice(key)
        .map_err(|err| ServerError::Crypto(format!("SigV4 HMAC init: {err}")))?;
    mac.update(data);
    Ok(mac.finalize().into_bytes().to_vec())
}

fn encode_rfc3986(input: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    #[test]
    fn generates_canonical_sigv4_presigned_url_for_cloudflare_r2() {
        let presigner = CloudflareR2Presigner::new(CloudflareR2Config {
            account_id: "acct123".into(),
            bucket: "pasting-prod".into(),
            access_key_id: "AKIAEXAMPLE".into(),
            secret_access_key: "SECRETEXAMPLE".into(),
            endpoint_override: None,
        })
        .unwrap();

        let fixed_time = Utc.with_ymd_and_hms(2026, 12, 24, 15, 0, 0).unwrap();
        let (url, expires_at) = presigner
            .presign_at("PUT", "users/u-1/blobs/abc123", 300, fixed_time)
            .unwrap();

        assert!(url.starts_with("https://acct123.r2.cloudflarestorage.com/pasting-prod/users/u-1/blobs/abc123?"));
        assert!(url.contains("X-Amz-Algorithm=AWS4-HMAC-SHA256"));
        assert!(url.contains("X-Amz-Credential=AKIAEXAMPLE%2F20261224%2Fauto%2Fs3%2Faws4_request"));
        assert!(url.contains("X-Amz-Date=20261224T150000Z"));
        assert!(url.contains("X-Amz-Expires=300"));
        assert!(url.contains("X-Amz-SignedHeaders=host"));

        let sig = url
            .split("X-Amz-Signature=")
            .nth(1)
            .expect("signature parameter");
        assert_eq!(sig.len(), 64);
        assert!(sig.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(expires_at, fixed_time + Duration::seconds(300));
    }
}
