use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{Duration, Utc};
use hmac::{Hmac, Mac};
use pasting_domain::DeviceId;
use pasting_server_app::{AuthenticatedDevice, ServerError, ServerResult, TokenService};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

const TOKEN_TTL_DAYS: i64 = 30;
const JWT_HEADER_JSON: &[u8] = br#"{"alg":"HS256","typ":"JWT"}"#;

#[derive(Debug, Serialize, Deserialize)]
struct JwtClaims {
    sub: String,
    dev: String,
    iat: i64,
    exp: i64,
}

/// Compact HS256 JWT token service with constant-time HMAC-SHA256 verification.
pub struct HmacTokenService {
    secret: Vec<u8>,
}

impl HmacTokenService {
    pub fn new(secret: impl Into<Vec<u8>>) -> ServerResult<Self> {
        let secret = secret.into();
        if secret.len() < 16 {
            return Err(ServerError::Crypto(
                "JWT secret must be at least 16 bytes".into(),
            ));
        }
        Ok(Self { secret })
    }

    fn sign(&self, signing_input: &str) -> ServerResult<Vec<u8>> {
        let mut mac = HmacSha256::new_from_slice(&self.secret)
            .map_err(|err| ServerError::Crypto(format!("init HMAC: {err}")))?;
        mac.update(signing_input.as_bytes());
        Ok(mac.finalize().into_bytes().to_vec())
    }
}

impl TokenService for HmacTokenService {
    fn issue(&self, user_id: &str, device_id: &DeviceId) -> ServerResult<String> {
        let now = Utc::now();
        let claims = JwtClaims {
            sub: user_id.to_string(),
            dev: device_id.as_str().to_string(),
            iat: now.timestamp(),
            exp: (now + Duration::days(TOKEN_TTL_DAYS)).timestamp(),
        };

        let header_b64 = URL_SAFE_NO_PAD.encode(JWT_HEADER_JSON);
        let claims_json = serde_json::to_vec(&claims)
            .map_err(|err| ServerError::Crypto(format!("serialize JWT claims: {err}")))?;
        let claims_b64 = URL_SAFE_NO_PAD.encode(claims_json);

        let signing_input = format!("{header_b64}.{claims_b64}");
        let sig = self.sign(&signing_input)?;
        let sig_b64 = URL_SAFE_NO_PAD.encode(sig);

        Ok(format!("{signing_input}.{sig_b64}"))
    }

    fn verify(&self, token: &str) -> ServerResult<AuthenticatedDevice> {
        let mut parts = token.split('.');
        let (Some(header_b64), Some(claims_b64), Some(sig_b64), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(ServerError::Unauthorized);
        };

        let provided_sig = URL_SAFE_NO_PAD
            .decode(sig_b64)
            .map_err(|_| ServerError::Unauthorized)?;

        let signing_input = format!("{header_b64}.{claims_b64}");
        let mut mac = HmacSha256::new_from_slice(&self.secret)
            .map_err(|err| ServerError::Crypto(format!("init HMAC: {err}")))?;
        mac.update(signing_input.as_bytes());
        mac.verify_slice(&provided_sig)
            .map_err(|_| ServerError::Unauthorized)?;

        let claims_bytes = URL_SAFE_NO_PAD
            .decode(claims_b64)
            .map_err(|_| ServerError::Unauthorized)?;
        let claims: JwtClaims =
            serde_json::from_slice(&claims_bytes).map_err(|_| ServerError::Unauthorized)?;

        if Utc::now().timestamp() >= claims.exp {
            return Err(ServerError::Unauthorized);
        }

        let device_id = DeviceId::new(claims.dev).map_err(|_| ServerError::Unauthorized)?;
        Ok(AuthenticatedDevice {
            user_id: claims.sub,
            device_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issues_verifies_and_rejects_tampered_or_wrong_secret_tokens() {
        let svc = HmacTokenService::new("0123456789abcdef_secret_key").unwrap();
        let dev = DeviceId::new("macbook-pro").unwrap();

        let token = svc.issue("user-42", &dev).unwrap();
        let auth = svc.verify(&token).unwrap();
        assert_eq!(auth.user_id, "user-42");
        assert_eq!(auth.device_id, dev);

        // Tampered payload rejected
        let mut segments: Vec<&str> = token.split('.').collect();
        let tampered_claims = URL_SAFE_NO_PAD.encode(br#"{"sub":"admin","dev":"x","iat":0,"exp":9999999999}"#);
        segments[1] = &tampered_claims;
        assert!(svc.verify(&segments.join(".")).is_err());

        // Wrong secret rejected
        let other = HmacTokenService::new("fedcba9876543210_other_key").unwrap();
        assert!(other.verify(&token).is_err());

        // Short secret rejected on construction
        assert!(HmacTokenService::new("too-short").is_err());
    }
}
