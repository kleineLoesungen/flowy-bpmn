//! Web Push: message encryption (RFC 8291, `aes128gcm` from RFC 8188), VAPID
//! (RFC 8292) and delivery to the browser's push service (RFC 8030).

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes128Gcm, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use hkdf::Hkdf;
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use p256::elliptic_curve::sec1::ToEncodedPoint as _;
use p256::{PublicKey, SecretKey};
use rand_core::{OsRng, RngCore as _};
use serde_json::json;
use sha2::Sha256;
use time::OffsetDateTime;

/// Record size announced in the header; payloads are far smaller.
const RECORD_SIZE: u32 = 4096;
/// How long a push service keeps a message for an offline device.
const TTL_SECONDS: u32 = 24 * 60 * 60;
/// How long one push service may take to answer.
const SEND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// Lifetime of a VAPID token; RFC 8292 allows at most 24 hours.
const TOKEN_SECONDS: i64 = 12 * 60 * 60;

/// Push services browsers use; anything else is refused, so nobody can make
/// flowy send requests to hosts of their choice. `NOTIFY_PUSH_HOSTS` adds more.
const DEFAULT_PUSH_HOSTS: &[&str] = &[
    "fcm.googleapis.com",
    "updates.push.services.mozilla.com",
    ".notify.windows.com",
    "web.push.apple.com",
];

/// The server's VAPID key pair (P-256).
pub struct VapidKey {
    secret: SecretKey,
}

impl VapidKey {
    pub fn generate() -> Self {
        Self {
            secret: SecretKey::random(&mut OsRng),
        }
    }

    /// The private key as `generate-vapid-key` prints it: 32 bytes, base64url.
    pub fn from_base64(text: &str) -> Result<Self, String> {
        let bytes = BASE64
            .decode(text.trim())
            .map_err(|_| "NOTIFY_VAPID_PRIVATE_KEY is not base64url".to_owned())?;
        let secret = SecretKey::from_slice(&bytes)
            .map_err(|_| "NOTIFY_VAPID_PRIVATE_KEY is not a P-256 private key".to_owned())?;
        Ok(Self { secret })
    }

    pub fn private_base64(&self) -> String {
        BASE64.encode(self.secret.to_bytes())
    }

    /// The public key (uncompressed point), base64url: the browser's
    /// `applicationServerKey`.
    pub fn public_base64(&self) -> String {
        BASE64.encode(self.secret.public_key().to_encoded_point(false).as_bytes())
    }

    /// A signed VAPID token (ES256 JWT) for the push service at `audience`.
    fn token(&self, audience: &str, subject: &str, now: OffsetDateTime) -> String {
        let header = BASE64.encode(json!({ "typ": "JWT", "alg": "ES256" }).to_string());
        let claims = BASE64.encode(
            json!({
                "aud": audience,
                "exp": now.unix_timestamp() + TOKEN_SECONDS,
                "sub": subject,
            })
            .to_string(),
        );
        let input = format!("{header}.{claims}");
        let signature: Signature = SigningKey::from(&self.secret).sign(input.as_bytes());
        format!("{input}.{}", BASE64.encode(signature.to_bytes()))
    }
}

/// A device the user switched on, as the browser's `PushSubscription` gives it.
pub struct Subscription {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
}

/// Why a subscription cannot be stored.
#[derive(Debug, PartialEq, Eq)]
pub enum InvalidSubscription {
    Endpoint,
    Keys,
}

/// Checks a subscription before it is stored: an https endpoint of a known push
/// service and keys of the right size.
pub fn validate(
    subscription: &Subscription,
    allowed_hosts: &[String],
) -> Result<(), InvalidSubscription> {
    let url =
        reqwest::Url::parse(&subscription.endpoint).map_err(|_| InvalidSubscription::Endpoint)?;
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let known = allowed_hosts
        .iter()
        .any(|allowed| match allowed.strip_prefix('.') {
            Some(suffix) => host.ends_with(&format!(".{suffix}")),
            None => host == *allowed,
        });
    if url.scheme() != "https" || url.port().is_some() || !known {
        return Err(InvalidSubscription::Endpoint);
    }
    let public = BASE64
        .decode(&subscription.p256dh)
        .map_err(|_| InvalidSubscription::Keys)?;
    let auth = BASE64
        .decode(&subscription.auth)
        .map_err(|_| InvalidSubscription::Keys)?;
    if PublicKey::from_sec1_bytes(&public).is_err() || auth.len() != 16 {
        return Err(InvalidSubscription::Keys);
    }
    Ok(())
}

/// Push hosts from `NOTIFY_PUSH_HOSTS` (comma-separated; a leading dot allows
/// subdomains) or the defaults.
pub fn allowed_hosts() -> Vec<String> {
    match std::env::var("NOTIFY_PUSH_HOSTS") {
        Ok(hosts) if !hosts.trim().is_empty() => hosts
            .split(',')
            .map(|host| host.trim().to_ascii_lowercase())
            .filter(|host| !host.is_empty())
            .collect(),
        _ => DEFAULT_PUSH_HOSTS
            .iter()
            .map(|host| (*host).to_owned())
            .collect(),
    }
}

/// Encrypts `payload` for one subscription (RFC 8291) with a fresh key and salt.
pub fn encrypt(payload: &[u8], p256dh: &str, auth: &str) -> Result<Vec<u8>, String> {
    let mut salt = [0_u8; 16];
    OsRng.fill_bytes(&mut salt);
    encrypt_with(payload, p256dh, auth, &SecretKey::random(&mut OsRng), salt)
}

fn encrypt_with(
    payload: &[u8],
    p256dh: &str,
    auth: &str,
    ephemeral: &SecretKey,
    salt: [u8; 16],
) -> Result<Vec<u8>, String> {
    let receiver_bytes = BASE64.decode(p256dh).map_err(|error| error.to_string())?;
    let receiver =
        PublicKey::from_sec1_bytes(&receiver_bytes).map_err(|error| error.to_string())?;
    let auth_secret = BASE64.decode(auth).map_err(|error| error.to_string())?;
    let sender = ephemeral.public_key().to_encoded_point(false);

    let shared = p256::ecdh::diffie_hellman(ephemeral.to_nonzero_scalar(), receiver.as_affine());
    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(&receiver_bytes);
    key_info.extend_from_slice(sender.as_bytes());
    let mut input_key = [0_u8; 32];
    Hkdf::<Sha256>::new(Some(&auth_secret), shared.raw_secret_bytes())
        .expand(&key_info, &mut input_key)
        .map_err(|error| error.to_string())?;

    let content = Hkdf::<Sha256>::new(Some(&salt), &input_key);
    let mut key = [0_u8; 16];
    let mut nonce = [0_u8; 12];
    content
        .expand(b"Content-Encoding: aes128gcm\0", &mut key)
        .and_then(|()| content.expand(b"Content-Encoding: nonce\0", &mut nonce))
        .map_err(|error| error.to_string())?;

    // One record: the payload and the delimiter of the last record.
    let mut plaintext = payload.to_vec();
    plaintext.push(2);
    let ciphertext = Aes128Gcm::new_from_slice(&key)
        .map_err(|error| error.to_string())?
        .encrypt(&Nonce::from(nonce), plaintext.as_slice())
        .map_err(|error| error.to_string())?;

    let mut body = salt.to_vec();
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(u8::try_from(sender.as_bytes().len()).map_err(|error| error.to_string())?);
    body.extend_from_slice(sender.as_bytes());
    body.extend_from_slice(&ciphertext);
    Ok(body)
}

/// What became of one delivery.
#[derive(Debug, PartialEq, Eq)]
pub enum Delivery {
    Sent,
    /// The push service no longer knows the device: forget the subscription.
    Gone,
    Failed(String),
}

type HttpsClient = hyper_util::client::legacy::Client<
    hyper_rustls::HttpsConnector<hyper_util::client::legacy::connect::HttpConnector>,
    http_body_util::Full<bytes::Bytes>,
>;

/// HTTPS only, Mozilla's root certificates and ring as crypto provider, like the
/// database driver (aws-lc, rustls' post-quantum default, needs a C toolchain).
fn https_client() -> HttpsClient {
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let connector = hyper_rustls::HttpsConnectorBuilder::new()
        .with_provider_and_webpki_roots(provider)
        .expect("ring supports the default protocol versions")
        .https_only()
        .enable_http1()
        .enable_http2()
        .build();
    hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
        .build(connector)
}

/// Sends encrypted messages to push services.
pub struct PushSender {
    key: VapidKey,
    /// `mailto:` or `https:` contact for push services (RFC 8292).
    subject: String,
    client: HttpsClient,
    pub allowed_hosts: Vec<String>,
}

impl PushSender {
    pub fn new(key: VapidKey, subject: String, allowed_hosts: Vec<String>) -> Self {
        Self {
            key,
            subject,
            client: https_client(),
            allowed_hosts,
        }
    }

    pub fn public_key(&self) -> String {
        self.key.public_base64()
    }

    pub async fn send(&self, subscription: &Subscription, payload: &[u8]) -> Delivery {
        if validate(subscription, &self.allowed_hosts).is_err() {
            return Delivery::Gone;
        }
        let Ok(url) = reqwest::Url::parse(&subscription.endpoint) else {
            return Delivery::Gone;
        };
        let body = match encrypt(payload, &subscription.p256dh, &subscription.auth) {
            Ok(body) => body,
            Err(error) => return Delivery::Failed(error),
        };
        let token = self.key.token(
            &url.origin().ascii_serialization(),
            &self.subject,
            OffsetDateTime::now_utc(),
        );
        let request = hyper::Request::post(url.as_str())
            .header("TTL", TTL_SECONDS.to_string())
            .header("Urgency", "normal")
            .header("Content-Encoding", "aes128gcm")
            .header("Content-Type", "application/octet-stream")
            .header(
                "Authorization",
                format!("vapid t={token}, k={}", self.key.public_base64()),
            )
            .body(http_body_util::Full::new(bytes::Bytes::from(body)));
        let request = match request {
            Ok(request) => request,
            Err(error) => return Delivery::Failed(error.to_string()),
        };
        let response = tokio::time::timeout(SEND_TIMEOUT, self.client.request(request)).await;
        match response {
            Ok(Ok(response)) if response.status().is_success() => Delivery::Sent,
            Ok(Ok(response)) if matches!(response.status().as_u16(), 404 | 410) => Delivery::Gone,
            Ok(Ok(response)) => {
                Delivery::Failed(format!("push service answered {}", response.status()))
            }
            Ok(Err(error)) => Delivery::Failed(error.to_string()),
            Err(_) => Delivery::Failed("push service did not answer in time".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::VerifyingKey;
    use p256::ecdsa::signature::Verifier as _;

    /// What the browser does: decrypts a message with its own keys (RFC 8291).
    fn decrypt(body: &[u8], receiver: &SecretKey, auth_secret: &[u8]) -> Vec<u8> {
        let (salt, rest) = body.split_at(16);
        let (record_size, rest) = rest.split_at(4);
        assert_eq!(
            u32::from_be_bytes(record_size.try_into().unwrap()),
            RECORD_SIZE
        );
        let (length, rest) = rest.split_at(1);
        let (sender_bytes, ciphertext) = rest.split_at(usize::from(length[0]));
        let sender = PublicKey::from_sec1_bytes(sender_bytes).unwrap();
        let receiver_bytes = receiver.public_key().to_encoded_point(false);

        let shared = p256::ecdh::diffie_hellman(receiver.to_nonzero_scalar(), sender.as_affine());
        let mut key_info = b"WebPush: info\0".to_vec();
        key_info.extend_from_slice(receiver_bytes.as_bytes());
        key_info.extend_from_slice(sender_bytes);
        let mut input_key = [0_u8; 32];
        Hkdf::<Sha256>::new(Some(auth_secret), shared.raw_secret_bytes())
            .expand(&key_info, &mut input_key)
            .unwrap();
        let content = Hkdf::<Sha256>::new(Some(salt), &input_key);
        let (mut key, mut nonce) = ([0_u8; 16], [0_u8; 12]);
        content
            .expand(b"Content-Encoding: aes128gcm\0", &mut key)
            .unwrap();
        content
            .expand(b"Content-Encoding: nonce\0", &mut nonce)
            .unwrap();
        let mut plaintext = Aes128Gcm::new_from_slice(&key)
            .unwrap()
            .decrypt(&Nonce::from(nonce), ciphertext)
            .unwrap();
        assert_eq!(plaintext.pop(), Some(2), "last record delimiter");
        plaintext
    }

    fn browser() -> (SecretKey, [u8; 16], Subscription) {
        let receiver = SecretKey::random(&mut OsRng);
        let mut auth = [0_u8; 16];
        OsRng.fill_bytes(&mut auth);
        let subscription = Subscription {
            endpoint: "https://fcm.googleapis.com/fcm/send/abc".to_owned(),
            p256dh: BASE64.encode(receiver.public_key().to_encoded_point(false).as_bytes()),
            auth: BASE64.encode(auth),
        };
        (receiver, auth, subscription)
    }

    #[test]
    fn the_browser_can_decrypt_what_flowy_encrypts() {
        let (receiver, auth, subscription) = browser();
        let payload = br#"{"title":"Neue Aufgabe","body":"Urlaubsantrag","url":"/#tasks"}"#;
        let body = encrypt(payload, &subscription.p256dh, &subscription.auth).unwrap();
        assert_eq!(decrypt(&body, &receiver, &auth), payload);
        // Fresh key and salt each time.
        let again = encrypt(payload, &subscription.p256dh, &subscription.auth).unwrap();
        assert_ne!(body[..16], again[..16]);
    }

    #[test]
    fn vapid_tokens_are_signed_by_the_published_key() {
        let key = VapidKey::from_base64(&VapidKey::generate().private_base64()).unwrap();
        let now = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
        let token = key.token(
            "https://fcm.googleapis.com",
            "mailto:admin@example.com",
            now,
        );
        let parts: Vec<&str> = token.split('.').collect();
        let claims: serde_json::Value =
            serde_json::from_slice(&BASE64.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://fcm.googleapis.com");
        assert_eq!(claims["exp"], 1_800_000_000 + TOKEN_SECONDS);
        let public =
            PublicKey::from_sec1_bytes(&BASE64.decode(key.public_base64()).unwrap()).unwrap();
        let signature = Signature::from_slice(&BASE64.decode(parts[2]).unwrap()).unwrap();
        VerifyingKey::from(&public)
            .verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &signature)
            .unwrap();
    }

    #[test]
    fn only_https_endpoints_of_known_push_services_are_accepted() {
        let hosts = allowed_hosts();
        let (_, _, mut subscription) = browser();
        assert_eq!(validate(&subscription, &hosts), Ok(()));
        subscription.endpoint = "https://db7.notify.windows.com/w/?token=x".to_owned();
        assert_eq!(validate(&subscription, &hosts), Ok(()));
        for endpoint in [
            "http://fcm.googleapis.com/fcm/send/abc",
            "https://directory:8080/internal/enrich",
            "https://fcm.googleapis.com.evil.example/x",
            "https://fcm.googleapis.com:8443/x",
            "https://169.254.169.254/latest",
        ] {
            subscription.endpoint = endpoint.to_owned();
            assert_eq!(
                validate(&subscription, &hosts),
                Err(InvalidSubscription::Endpoint),
                "{endpoint}"
            );
        }
        subscription.endpoint = "https://fcm.googleapis.com/fcm/send/abc".to_owned();
        subscription.auth = BASE64.encode([1_u8; 8]);
        assert_eq!(
            validate(&subscription, &hosts),
            Err(InvalidSubscription::Keys)
        );
    }
}
