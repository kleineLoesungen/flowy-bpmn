//! HTTP(S) requests of webhooks (ADR 18).
//!
//! Webhooks may go anywhere, on the internet or inside the network, so the
//! engine brings its own client: rustls with ring and Mozilla's roots, like
//! notify. The shared `reqwest` stays without TLS.

use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};

type Client = hyper_util::client::legacy::Client<
    hyper_rustls::HttpsConnector<hyper_util::client::legacy::connect::HttpConnector>,
    Full<Bytes>,
>;

/// How long a webhook may take, and how much of its answer is read.
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

/// One request of a webhook.
pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

/// The answer: status and body.
#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub content_type: Option<String>,
    pub body: Bytes,
}

#[derive(Clone)]
pub struct Web {
    client: Client,
}

impl Default for Web {
    fn default() -> Self {
        Self::new()
    }
}

impl Web {
    /// HTTPS and plain HTTP (for targets inside the network).
    pub fn new() -> Self {
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let connector = hyper_rustls::HttpsConnectorBuilder::new()
            .with_provider_and_webpki_roots(provider)
            .expect("ring supports the default protocol versions")
            .https_or_http()
            .enable_http1()
            .enable_http2()
            .build();
        Self {
            client: hyper_util::client::legacy::Client::builder(
                hyper_util::rt::TokioExecutor::new(),
            )
            .build(connector),
        }
    }

    /// Sends the request; `Err` says in German why it did not arrive.
    pub async fn send(&self, request: Request<'_>) -> Result<Response, String> {
        let uri: hyper::Uri = request
            .url
            .parse()
            .map_err(|_| format!("Die Adresse {:?} ist ungültig.", request.url))?;
        if !matches!(uri.scheme_str(), Some("http" | "https")) || uri.host().is_none() {
            return Err(format!(
                "Die Adresse {:?} muss mit http:// oder https:// beginnen.",
                request.url
            ));
        }
        let mut builder = hyper::Request::builder()
            .method(request.method)
            .uri(uri)
            .header(
                "user-agent",
                concat!("flowy-engine/", env!("CARGO_PKG_VERSION")),
            );
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        let http_request = builder
            .body(Full::new(Bytes::from(request.body.unwrap_or_default())))
            .map_err(|error| format!("Die Anfrage ist ungültig: {error}"))?;
        let response = tokio::time::timeout(TIMEOUT, self.client.request(http_request))
            .await
            .map_err(|_| format!("Keine Antwort nach {} Sekunden.", TIMEOUT.as_secs()))?
            .map_err(|error| format!("Nicht erreichbar: {}", root_cause(&error)))?;
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get(hyper::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = tokio::time::timeout(
            TIMEOUT,
            Limited::new(response.into_body(), MAX_RESPONSE_BYTES).collect(),
        )
        .await
        .map_err(|_| "Die Antwort kam nicht vollständig an.".to_owned())?
        .map_err(|_| "Die Antwort ist zu groß oder brach ab.".to_owned())?
        .to_bytes();
        Ok(Response {
            status,
            content_type,
            body,
        })
    }
}

/// The innermost error, which usually says what went wrong (DNS, TLS, refused).
fn root_cause(error: &(dyn std::error::Error + 'static)) -> String {
    let mut cause = error;
    while let Some(source) = cause.source() {
        cause = source;
    }
    cause.to_string()
}

/// `sha256=<hex>`: HMAC-SHA256 of the body with the secret.
pub fn signature(secret: &str, body: &str) -> String {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, secret.as_bytes());
    let tag = ring::hmac::sign(&key, body.as_bytes());
    let mut hex = String::with_capacity(7 + 64);
    hex.push_str("sha256=");
    for byte in tag.as_ref() {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_like_the_rfc_4231_test_case_2() {
        assert_eq!(
            signature("Jefe", "what do ya want for nothing?"),
            "sha256=5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[tokio::test]
    async fn refuses_addresses_that_are_not_http() {
        let web = Web::new();
        for url in ["ftp://example.org/x", "nicht eine adresse", "/relativ"] {
            let error = web
                .send(Request {
                    method: "GET",
                    url,
                    headers: Vec::new(),
                    body: None,
                })
                .await
                .expect_err("refused");
            assert!(error.contains("Adresse"), "{error}");
        }
    }
}
