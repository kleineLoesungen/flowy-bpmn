//! Web Push: message encryption (RFC 8291, `aes128gcm` from RFC 8188), VAPID
//! (RFC 8292) and delivery to the browser's push service (RFC 8030).
//!
//! The cryptography is ring's, the same library TLS and the database driver use.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use ring::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral};
use ring::hkdf::{HKDF_SHA256, KeyType, Salt};
use ring::rand::{SecureRandom as _, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair as _};
use serde_json::json;
use time::OffsetDateTime;

/// Record size announced in the header; payloads are far smaller.
const RECORD_SIZE: u32 = 4096;
/// How long a push service keeps a message for an offline device.
const TTL_SECONDS: u32 = 24 * 60 * 60;
/// How long one push service may take to answer.
const SEND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// Lifetime of a VAPID token; RFC 8292 allows at most 24 hours.
const TOKEN_SECONDS: i64 = 12 * 60 * 60;
/// An uncompressed P-256 point: 0x04, x and y.
const PUBLIC_KEY_LEN: usize = 65;

/// Push services browsers use; anything else is refused, so nobody can make
/// flowy send requests to hosts of their choice. `NOTIFY_PUSH_HOSTS` adds more.
const DEFAULT_PUSH_HOSTS: &[&str] = &[
    "fcm.googleapis.com",
    "updates.push.services.mozilla.com",
    ".notify.windows.com",
    "web.push.apple.com",
];

/// The server's VAPID key pair (P-256), kept as PKCS#8.
pub struct VapidKey {
    pkcs8: Vec<u8>,
    pair: EcdsaKeyPair,
}

impl VapidKey {
    pub fn generate() -> Self {
        let pkcs8 =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
                .expect("the system has randomness");
        Self::from_pkcs8(pkcs8.as_ref().to_vec()).expect("a generated key is valid")
    }

    /// The private key as `generate-vapid-key` prints it: PKCS#8, base64url.
    pub fn from_base64(text: &str) -> Result<Self, String> {
        let pkcs8 = BASE64
            .decode(text.trim())
            .map_err(|_| "NOTIFY_VAPID_PRIVATE_KEY is not base64url".to_owned())?;
        Self::from_pkcs8(pkcs8)
    }

    fn from_pkcs8(pkcs8: Vec<u8>) -> Result<Self, String> {
        let pair = EcdsaKeyPair::from_pkcs8(
            &ECDSA_P256_SHA256_FIXED_SIGNING,
            &pkcs8,
            &SystemRandom::new(),
        )
        .map_err(|_| {
            "NOTIFY_VAPID_PRIVATE_KEY is not a P-256 key; create one with generate-vapid-key"
                .to_owned()
        })?;
        Ok(Self { pkcs8, pair })
    }

    pub fn private_base64(&self) -> String {
        BASE64.encode(&self.pkcs8)
    }

    /// The public key (uncompressed point), base64url: the browser's
    /// `applicationServerKey`.
    pub fn public_base64(&self) -> String {
        BASE64.encode(self.pair.public_key().as_ref())
    }

    /// A signed VAPID token (ES256 JWT) for the push service at `audience`.
    fn token(&self, audience: &str, subject: &str, now: OffsetDateTime) -> Result<String, String> {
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
        let signature = self
            .pair
            .sign(&SystemRandom::new(), input.as_bytes())
            .map_err(|_| "signing the VAPID token failed".to_owned())?;
        Ok(format!("{input}.{}", BASE64.encode(signature.as_ref())))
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
    if public.len() != PUBLIC_KEY_LEN || public[0] != 4 || auth.len() != 16 {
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

/// Output length for ring's HKDF.
struct Length(usize);

impl KeyType for Length {
    fn len(&self) -> usize {
        self.0
    }
}

fn hkdf(salt: &[u8], secret: &[u8], info: &[u8], out: &mut [u8]) -> Result<(), String> {
    Salt::new(HKDF_SHA256, salt)
        .extract(secret)
        .expand(&[info], Length(out.len()))
        .and_then(|okm| okm.fill(out))
        .map_err(|_| "key derivation failed".to_owned())
}

/// Encrypts `payload` for one subscription (RFC 8291) with a fresh key and salt.
pub fn encrypt(payload: &[u8], p256dh: &str, auth: &str) -> Result<Vec<u8>, String> {
    let random = SystemRandom::new();
    let mut salt = [0_u8; 16];
    random
        .fill(&mut salt)
        .map_err(|_| "no randomness".to_owned())?;
    let ephemeral = EphemeralPrivateKey::generate(&ECDH_P256, &random)
        .map_err(|_| "no randomness".to_owned())?;
    let receiver = BASE64.decode(p256dh).map_err(|error| error.to_string())?;
    let auth_secret = BASE64.decode(auth).map_err(|error| error.to_string())?;
    let sender = ephemeral
        .compute_public_key()
        .map_err(|_| "no public key".to_owned())?
        .as_ref()
        .to_vec();

    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(&receiver);
    key_info.extend_from_slice(&sender);
    let mut input_key = [0_u8; 32];
    agree_ephemeral(
        ephemeral,
        &UnparsedPublicKey::new(&ECDH_P256, &receiver),
        |shared| hkdf(&auth_secret, shared, &key_info, &mut input_key),
    )
    .map_err(|_| "the browser's key is not a P-256 point".to_owned())??;
    seal(payload, &input_key, salt, &sender)
}

/// The `aes128gcm` body: header with salt and sender key, then one record.
fn seal(
    payload: &[u8],
    input_key: &[u8],
    salt: [u8; 16],
    sender: &[u8],
) -> Result<Vec<u8>, String> {
    let (mut key, mut nonce) = ([0_u8; 16], [0_u8; 12]);
    hkdf(&salt, input_key, b"Content-Encoding: aes128gcm\0", &mut key)?;
    hkdf(&salt, input_key, b"Content-Encoding: nonce\0", &mut nonce)?;
    // One record: the payload and the delimiter of the last record.
    let mut record = payload.to_vec();
    record.push(2);
    LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key).map_err(|_| "bad key".to_owned())?)
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::empty(),
            &mut record,
        )
        .map_err(|_| "encryption failed".to_owned())?;

    let mut body = salt.to_vec();
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(u8::try_from(sender.len()).map_err(|error| error.to_string())?);
    body.extend_from_slice(sender);
    body.extend_from_slice(&record);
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
        let token = match self.key.token(
            &url.origin().ascii_serialization(),
            &self.subject,
            OffsetDateTime::now_utc(),
        ) {
            Ok(token) => token,
            Err(error) => return Delivery::Failed(error),
        };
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
    use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey as SignatureKey};

    /// What the browser does: decrypts a message with its own keys (RFC 8291).
    fn decrypt(
        body: &[u8],
        receiver: EphemeralPrivateKey,
        receiver_public: &[u8],
        auth_secret: &[u8],
    ) -> Vec<u8> {
        let (salt, rest) = body.split_at(16);
        let (record_size, rest) = rest.split_at(4);
        assert_eq!(
            u32::from_be_bytes(record_size.try_into().unwrap()),
            RECORD_SIZE
        );
        let (length, rest) = rest.split_at(1);
        let (sender, ciphertext) = rest.split_at(usize::from(length[0]));

        let mut key_info = b"WebPush: info\0".to_vec();
        key_info.extend_from_slice(receiver_public);
        key_info.extend_from_slice(sender);
        let mut input_key = [0_u8; 32];
        agree_ephemeral(
            receiver,
            &UnparsedPublicKey::new(&ECDH_P256, sender),
            |shared| hkdf(auth_secret, shared, &key_info, &mut input_key),
        )
        .unwrap()
        .unwrap();
        let (mut key, mut nonce) = ([0_u8; 16], [0_u8; 12]);
        hkdf(salt, &input_key, b"Content-Encoding: aes128gcm\0", &mut key).unwrap();
        hkdf(salt, &input_key, b"Content-Encoding: nonce\0", &mut nonce).unwrap();
        let mut record = ciphertext.to_vec();
        let plaintext = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key).unwrap())
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::empty(),
                &mut record,
            )
            .unwrap()
            .to_vec();
        let (last, payload) = plaintext.split_last().unwrap();
        assert_eq!(*last, 2, "last record delimiter");
        payload.to_vec()
    }

    struct Browser {
        private: EphemeralPrivateKey,
        public: Vec<u8>,
        auth: [u8; 16],
        subscription: Subscription,
    }

    fn browser() -> Browser {
        let random = SystemRandom::new();
        let private = EphemeralPrivateKey::generate(&ECDH_P256, &random).unwrap();
        let public = private.compute_public_key().unwrap().as_ref().to_vec();
        let mut auth = [0_u8; 16];
        random.fill(&mut auth).unwrap();
        let subscription = Subscription {
            endpoint: "https://fcm.googleapis.com/fcm/send/abc".to_owned(),
            p256dh: BASE64.encode(&public),
            auth: BASE64.encode(auth),
        };
        Browser {
            private,
            public,
            auth,
            subscription,
        }
    }

    #[test]
    fn the_browser_can_decrypt_what_flowy_encrypts() {
        let browser = browser();
        let payload = br#"{"title":"Neue Aufgabe","body":"Urlaubsantrag","url":"/#tasks"}"#;
        let body = encrypt(
            payload,
            &browser.subscription.p256dh,
            &browser.subscription.auth,
        )
        .unwrap();
        // Fresh key and salt each time.
        let again = encrypt(
            payload,
            &browser.subscription.p256dh,
            &browser.subscription.auth,
        )
        .unwrap();
        assert_ne!(body[..16], again[..16]);
        assert_eq!(
            decrypt(&body, browser.private, &browser.public, &browser.auth),
            payload
        );
    }

    #[test]
    fn vapid_tokens_are_signed_by_the_published_key() {
        let key = VapidKey::from_base64(&VapidKey::generate().private_base64()).unwrap();
        let now = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
        let token = key
            .token(
                "https://fcm.googleapis.com",
                "mailto:admin@example.com",
                now,
            )
            .unwrap();
        let parts: Vec<&str> = token.split('.').collect();
        let claims: serde_json::Value =
            serde_json::from_slice(&BASE64.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://fcm.googleapis.com");
        assert_eq!(claims["exp"], 1_800_000_000 + TOKEN_SECONDS);
        let public = BASE64.decode(key.public_base64()).unwrap();
        assert_eq!(public.len(), PUBLIC_KEY_LEN);
        SignatureKey::new(&ECDSA_P256_SHA256_FIXED, public)
            .verify(
                format!("{}.{}", parts[0], parts[1]).as_bytes(),
                &BASE64.decode(parts[2]).unwrap(),
            )
            .unwrap();
    }

    #[test]
    fn only_https_endpoints_of_known_push_services_are_accepted() {
        let hosts = allowed_hosts();
        let mut subscription = browser().subscription;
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
