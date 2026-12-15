//! A small client for targets on the internet: HTTPS with ring and Mozilla's
//! roots, like notify. reqwest stays without TLS (see Cargo.toml).

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{Method, Request, StatusCode};

type Client = hyper_util::client::legacy::Client<
    hyper_rustls::HttpsConnector<hyper_util::client::legacy::connect::HttpConnector>,
    Full<Bytes>,
>;

/// An answer: status, the `Retry-After` seconds if given, and the body.
pub struct Answer {
    pub status: StatusCode,
    pub retry_after: Option<u64>,
    pub body: Bytes,
}

#[derive(Clone)]
pub struct Https {
    client: Client,
}

impl Https {
    /// HTTPS only, unless `allow_http` (a test server named in the settings).
    pub fn new(allow_http: bool) -> Self {
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let builder = hyper_rustls::HttpsConnectorBuilder::new()
            .with_provider_and_webpki_roots(provider)
            .expect("ring supports the default protocol versions");
        let builder = if allow_http {
            builder.https_or_http()
        } else {
            builder.https_only()
        };
        let connector = builder.enable_http1().enable_http2().build();
        Self {
            client: hyper_util::client::legacy::Client::builder(
                hyper_util::rt::TokioExecutor::new(),
            )
            .build(connector),
        }
    }

    /// Sends one request; at most a minute, so a stuck target cannot stall a round.
    pub async fn send(
        &self,
        method: Method,
        url: &str,
        headers: &[(&str, &str)],
        body: Bytes,
    ) -> Result<Answer, String> {
        let mut request = Request::builder().method(method).uri(url);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request
            .body(Full::new(body))
            .map_err(|error| error.to_string())?;
        let response = tokio::time::timeout(
            std::time::Duration::from_mins(1),
            self.client.request(request),
        )
        .await
        .map_err(|_| format!("{url} did not answer within a minute"))?
        .map_err(|error| format!("{url} cannot be reached: {error}"))?;
        let status = response.status();
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse().ok());
        let body = response
            .into_body()
            .collect()
            .await
            .map_err(|error| error.to_string())?
            .to_bytes();
        Ok(Answer {
            status,
            retry_after,
            body,
        })
    }
}

/// A `multipart/form-data` body with one file, and its content type.
pub fn multipart_file(
    field: &str,
    filename: &str,
    content_type: &str,
    content: &[u8],
) -> (String, Bytes) {
    let boundary = format!("flowy-{}", uuid::Uuid::new_v4().simple());
    let mut body = Vec::with_capacity(content.len() + 256);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"{filename}\"\r\nContent-Type: {content_type}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(content);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (
        format!("multipart/form-data; boundary={boundary}"),
        Bytes::from(body),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_multipart_body_carries_one_file() {
        let (content_type, body) =
            multipart_file("file", "diagramm.svg", "image/svg+xml", b"<svg/>");
        let boundary = content_type
            .strip_prefix("multipart/form-data; boundary=")
            .unwrap();
        let text = String::from_utf8(body.to_vec()).unwrap();
        assert!(text.starts_with(&format!("--{boundary}\r\n")));
        assert!(text.contains("name=\"file\"; filename=\"diagramm.svg\"\r\nContent-Type: image/svg+xml\r\n\r\n<svg/>\r\n"));
        assert!(text.ends_with(&format!("--{boundary}--\r\n")));
    }
}
