//! Email provider implementations.
//!
//! Each provider implements the [`Mailer`](crate::Mailer) trait.
//!
//! ## Available Providers
//!
//! | Provider | Feature Flag | Description |
//! |----------|-------------|-------------|
//! | [`SmtpMailer`] | `smtp` | SMTP via lettre |
//! | [`ResendMailer`] | `resend` | Resend API |
//! | [`UnsentMailer`] | `unsent` | Unsent API |
//! | [`PostmarkMailer`] | `postmark` | Postmark API |
//! | [`SendGridMailer`] | `sendgrid` | SendGrid API |
//! | [`BrevoMailer`] | `brevo` | Brevo API (formerly Sendinblue) |
//! | [`MailgunMailer`] | `mailgun` | Mailgun API |
//! | [`AmazonSesMailer`] | `amazon_ses` | Amazon SES API |
//! | [`MailtrapMailer`] | `mailtrap` | Mailtrap API (testing/staging) |
//! | [`MailjetMailer`] | `mailjet` | Mailjet API |
//! | [`SocketLabsMailer`] | `socketlabs` | SocketLabs Injection API |
//! | [`GmailMailer`] | `gmail` | Gmail API (OAuth2) |
//! | [`ProtonBridgeMailer`] | `protonbridge` | [Proton Bridge](https://proton.me/mail/bridge) (local SMTP) |
//! | [`JmapMailer`] | `jmap` | JMAP protocol (Stalwart, Fastmail, etc.) |
//! | [`LocalMailer`] | `local` | In-memory storage for dev/testing |
//! | [`LoggerMailer`] | (none) | Logs emails without storing |

#[cfg(feature = "_http")]
const DEFAULT_HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

#[cfg(feature = "_http")]
const USER_AGENT: &str = concat!("missive/", env!("CARGO_PKG_VERSION"));

#[cfg(feature = "_http")]
pub(super) const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

#[cfg(all(
    feature = "_http",
    any(
        feature = "resend",
        feature = "unsent",
        feature = "brevo",
        feature = "mailjet",
        feature = "socketlabs",
        feature = "amazon_ses",
        feature = "gmail",
        feature = "jmap",
        test
    )
))]
const MAX_ERROR_CODE_LEN: usize = 64;

#[cfg(feature = "_http")]
#[derive(Clone)]
struct HttpClient {
    inner: reqwest::Client,
    timeout: Option<std::time::Duration>,
}

#[cfg(feature = "_http")]
impl HttpClient {
    #[cfg(any(feature = "jmap", test))]
    fn get<U: reqwest::IntoUrl>(&self, url: U) -> reqwest::RequestBuilder {
        self.with_defaults(self.inner.get(url))
    }

    fn post<U: reqwest::IntoUrl>(&self, url: U) -> reqwest::RequestBuilder {
        self.with_defaults(self.inner.post(url))
    }

    fn with_defaults(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let request = request.header(reqwest::header::USER_AGENT, USER_AGENT);
        match self.timeout {
            Some(timeout) => request.timeout(timeout),
            None => request,
        }
    }
}

#[cfg(feature = "_http")]
impl From<reqwest::Client> for HttpClient {
    fn from(inner: reqwest::Client) -> Self {
        Self {
            inner,
            timeout: None,
        }
    }
}

#[cfg(feature = "_http")]
fn default_http_client() -> HttpClient {
    HttpClient {
        inner: reqwest::Client::new(),
        timeout: Some(DEFAULT_HTTP_TIMEOUT),
    }
}

#[cfg(all(
    feature = "_http",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
fn response_content_length(response: &reqwest::Response) -> Option<u64> {
    response.content_length().or_else(|| {
        response
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
    })
}

#[cfg(all(feature = "_http", all(target_family = "wasm", target_os = "unknown")))]
fn response_content_length(response: &reqwest::Response) -> Option<u64> {
    response
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
}

#[cfg(all(
    feature = "_http",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
async fn read_response_body_bounded(
    mut response: reqwest::Response,
    provider: &'static str,
    status: u16,
    content_length: Option<u64>,
    max_bytes: usize,
) -> Result<Vec<u8>, crate::MailError> {
    // Cap initial allocation so a lying Content-Length near max_bytes cannot
    // pre-allocate a full MiB for a tiny or truncated body.
    const MAX_INITIAL_CAPACITY: usize = 64 * 1024;
    let initial_capacity = content_length
        .and_then(|len| usize::try_from(len).ok())
        .map_or(0, |len| len.min(max_bytes).min(MAX_INITIAL_CAPACITY));
    let mut bytes = Vec::with_capacity(initial_capacity);

    while let Some(chunk) = response.chunk().await? {
        let remaining = max_bytes.saturating_sub(bytes.len());
        if chunk.len() > remaining {
            return Err(crate::MailError::provider_with_status(
                provider,
                "response body exceeded size limit",
                status,
            ));
        }
        bytes.extend_from_slice(&chunk);
    }

    Ok(bytes)
}

#[cfg(all(feature = "_http", all(target_family = "wasm", target_os = "unknown")))]
async fn read_response_body_bounded(
    response: reqwest::Response,
    provider: &'static str,
    status: u16,
    _content_length: Option<u64>,
    max_bytes: usize,
) -> Result<Vec<u8>, crate::MailError> {
    let bytes = response.bytes().await?;
    if bytes.len() > max_bytes {
        return Err(crate::MailError::provider_with_status(
            provider,
            "response body exceeded size limit",
            status,
        ));
    }
    Ok(bytes.to_vec())
}

#[cfg(feature = "_http")]
async fn read_bounded_bytes_with_limit(
    response: reqwest::Response,
    provider: &'static str,
    max_bytes: usize,
) -> Result<Vec<u8>, crate::MailError> {
    let status = response.status().as_u16();
    let content_length = response_content_length(&response);
    if content_length.is_some_and(|len| len > max_bytes as u64) {
        return Err(crate::MailError::provider_with_status(
            provider,
            "response body exceeded size limit",
            status,
        ));
    }

    read_response_body_bounded(response, provider, status, content_length, max_bytes).await
}

#[cfg(feature = "_http")]
async fn read_bounded_bytes(
    response: reqwest::Response,
    provider: &'static str,
) -> Result<Vec<u8>, crate::MailError> {
    read_bounded_bytes_with_limit(response, provider, MAX_RESPONSE_BYTES).await
}

#[cfg(all(
    feature = "_http",
    any(
        feature = "resend",
        feature = "unsent",
        feature = "postmark",
        feature = "brevo",
        feature = "mailgun",
        feature = "mailtrap",
        feature = "mailjet",
        feature = "socketlabs",
        feature = "gmail",
        feature = "jmap",
        test
    )
))]
async fn read_bounded_json<T: serde::de::DeserializeOwned>(
    response: reqwest::Response,
    provider: &'static str,
) -> Result<T, crate::MailError> {
    let status = response.status().as_u16();
    let bytes = read_bounded_bytes(response, provider).await?;
    serde_json::from_slice(&bytes).map_err(|_| {
        crate::MailError::provider_with_status(
            provider,
            "invalid JSON response from provider",
            status,
        )
    })
}

#[cfg(all(
    feature = "_http",
    any(
        feature = "resend",
        feature = "unsent",
        feature = "postmark",
        feature = "sendgrid",
        feature = "brevo",
        feature = "mailgun",
        feature = "mailtrap",
        feature = "mailjet",
        feature = "socketlabs",
        feature = "gmail",
        feature = "jmap",
        test
    )
))]
fn unparseable_json_error(provider: &'static str, status_code: u16) -> crate::MailError {
    crate::MailError::provider_with_status(
        provider,
        format!("HTTP {status_code} error response (unparseable JSON body)"),
        status_code,
    )
}

#[cfg(all(
    feature = "_http",
    any(
        feature = "resend",
        feature = "unsent",
        feature = "brevo",
        feature = "mailjet",
        feature = "socketlabs",
        feature = "amazon_ses",
        feature = "gmail",
        feature = "jmap",
        test
    )
))]
fn safe_code_token(raw: Option<&str>) -> Option<&str> {
    let trimmed = raw?.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_ERROR_CODE_LEN
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return None;
    }
    Some(trimmed)
}

#[cfg(all(test, feature = "_http"))]
mod tests {
    use super::{
        default_http_client, read_bounded_bytes, read_bounded_json, safe_code_token,
        unparseable_json_error, HttpClient, DEFAULT_HTTP_TIMEOUT, MAX_RESPONSE_BYTES, USER_AGENT,
    };

    #[test]
    fn default_http_client_sets_timeout_and_user_agent() {
        let expected_user_agent = format!("missive/{}", crate::VERSION);
        assert_eq!(USER_AGENT, expected_user_agent);

        let get_request = default_http_client()
            .get("https://example.com")
            .build()
            .unwrap();
        assert_eq!(get_request.timeout(), Some(&DEFAULT_HTTP_TIMEOUT));
        assert_eq!(
            get_request
                .headers()
                .get(reqwest::header::USER_AGENT)
                .and_then(|value| value.to_str().ok()),
            Some(expected_user_agent.as_str())
        );

        let post_request = default_http_client()
            .post("https://example.com")
            .build()
            .unwrap();
        assert_eq!(post_request.timeout(), Some(&DEFAULT_HTTP_TIMEOUT));
        assert_eq!(
            post_request
                .headers()
                .get(reqwest::header::USER_AGENT)
                .and_then(|value| value.to_str().ok()),
            Some(expected_user_agent.as_str())
        );

        let custom = HttpClient::from(reqwest::Client::new());
        let custom_request = custom.get("https://example.com").build().unwrap();
        assert_eq!(custom_request.timeout(), None);
        assert_eq!(
            custom_request
                .headers()
                .get(reqwest::header::USER_AGENT)
                .and_then(|value| value.to_str().ok()),
            Some(expected_user_agent.as_str())
        );
    }

    #[test]
    fn safe_code_token_accepts_identifiers_and_rejects_pii() {
        assert_eq!(
            safe_code_token(Some("rate_limit_exceeded")),
            Some("rate_limit_exceeded")
        );
        assert_eq!(safe_code_token(Some("mj-0013")), Some("mj-0013"));
        assert_eq!(
            safe_code_token(Some("  UNAUTHENTICATED  ")),
            Some("UNAUTHENTICATED")
        );
        assert_eq!(safe_code_token(Some("")), None);
        assert_eq!(safe_code_token(Some("   ")), None);
        assert_eq!(safe_code_token(Some("secret@example.com")), None);
        assert_eq!(safe_code_token(Some("invalid user@example.com")), None);
        assert_eq!(safe_code_token(Some("a.b")), None);
        assert_eq!(safe_code_token(Some(&"a".repeat(65))), None);
    }

    #[test]
    fn unparseable_json_error_reports_status_without_unknown_error() {
        let err = unparseable_json_error("resend", 502);
        assert_eq!(err.kind(), "provider_error");
        assert_eq!(err.provider_status(), Some(502));
        assert_eq!(err.provider_code(), None);
        assert_eq!(
            err.to_string(),
            "provider error (resend): HTTP 502 error response (unparseable JSON body)"
        );
        assert!(!err.to_string().contains("Unknown error"));
    }

    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    async fn spawn_raw_http_server(raw_response: Vec<u8>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut req_buf = [0u8; 1024];
                let _ = socket.read(&mut req_buf).await;
                let _ = socket.write_all(&raw_response).await;
                let _ = socket.shutdown().await;
            }
        });

        format!("http://{addr}")
    }

    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    #[tokio::test]
    async fn read_bounded_bytes_rejects_oversized_content_length_before_reading() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let oversized_len = MAX_RESPONSE_BYTES + 1;

        // Send only headers declaring an oversized Content-Length, without sending the body.
        // If the client attempted to drain the body before checking Content-Length, it would block.
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut req_buf = [0u8; 1024];
            let _ = socket.read(&mut req_buf).await;
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {oversized_len}\r\nConnection: close\r\n\r\n"
            );
            socket.write_all(header.as_bytes()).await.unwrap();
            // Keep socket alive briefly until the client drops its response on early rejection.
            let mut eof = [0u8; 1];
            let _ = socket.read(&mut eof).await;
        });

        let response = default_http_client()
            .get(format!("http://{addr}"))
            .send()
            .await
            .unwrap();
        let err = read_bounded_bytes(response, "test_provider")
            .await
            .expect_err("oversized Content-Length must be rejected");
        server.await.unwrap();

        assert_eq!(err.kind(), "provider_error");
        assert_eq!(err.provider_status(), Some(200));
        assert!(err.to_string().contains("exceeded size limit"));
    }

    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    #[tokio::test]
    async fn read_bounded_bytes_rejects_oversized_chunked_body_without_content_length() {
        let chunk_size = 64 * 1024;
        let mut raw =
            b"HTTP/1.1 502 Bad Gateway\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
                .to_vec();
        // 16 chunks = 1 MiB, plus 1 extra byte pushes it over MAX_RESPONSE_BYTES.
        let chunk_header = format!("{chunk_size:x}\r\n");
        let chunk_data = vec![b'x'; chunk_size];
        for _ in 0..16 {
            raw.extend_from_slice(chunk_header.as_bytes());
            raw.extend_from_slice(&chunk_data);
            raw.extend_from_slice(b"\r\n");
        }
        raw.extend_from_slice(b"1\r\ny\r\n0\r\n\r\n");

        let url = spawn_raw_http_server(raw).await;
        let response = default_http_client().get(&url).send().await.unwrap();
        assert_eq!(response.content_length(), None);

        let err = read_bounded_bytes(response, "test_provider")
            .await
            .expect_err("chunked body exceeding 1 MiB must be rejected");
        assert_eq!(err.kind(), "provider_error");
        assert_eq!(err.provider_status(), Some(502));
        assert!(err.to_string().contains("exceeded size limit"));
    }

    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    #[tokio::test]
    async fn read_bounded_bytes_accepts_exact_limit_chunked_body() {
        let chunk_size = 64 * 1024;
        let mut raw =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".to_vec();
        let chunk_header = format!("{chunk_size:x}\r\n");
        let chunk_data = vec![b'a'; chunk_size];
        for _ in 0..16 {
            raw.extend_from_slice(chunk_header.as_bytes());
            raw.extend_from_slice(&chunk_data);
            raw.extend_from_slice(b"\r\n");
        }
        raw.extend_from_slice(b"0\r\n\r\n");

        let url = spawn_raw_http_server(raw).await;
        let response = default_http_client().get(&url).send().await.unwrap();
        let bytes = read_bounded_bytes(response, "test_provider")
            .await
            .expect("chunked body at exact 1 MiB limit should succeed");
        assert_eq!(bytes.len(), MAX_RESPONSE_BYTES);
    }

    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    #[tokio::test]
    async fn read_bounded_json_never_leaks_serde_json_pii() {
        #[derive(serde::Deserialize)]
        struct Expected {
            #[serde(rename = "id")]
            _id: u64,
        }

        let sensitive = "secret-recipient@example.com";
        let body = format!(r#"{{"id":"{sensitive}"}}"#);
        let raw = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let url = spawn_raw_http_server(raw.into_bytes()).await;
        let response = default_http_client().get(&url).send().await.unwrap();

        let err = read_bounded_json::<Expected>(response, "test_provider")
            .await
            .err()
            .expect("mismatched JSON type must fail");
        assert_eq!(err.kind(), "provider_error");
        assert_eq!(err.provider_status(), Some(200));
        assert_eq!(
            err.to_string(),
            "provider error (test_provider): invalid JSON response from provider"
        );
        assert!(!format!("{err}").contains(sensitive));
        assert!(!format!("{err:?}").contains(sensitive));
    }
}

#[cfg(all(
    feature = "smtp",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
mod lettre_mime;

#[cfg(all(
    feature = "smtp",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
mod smtp;
#[cfg(all(
    feature = "smtp",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
pub use smtp::{SmtpMailer, TlsMode};

#[cfg(feature = "resend")]
mod resend;
#[cfg(feature = "resend")]
pub use resend::{ResendEmailExt, ResendMailer, ResendTag};

#[cfg(feature = "unsent")]
mod unsent;
#[cfg(feature = "unsent")]
pub use unsent::UnsentMailer;

#[cfg(feature = "postmark")]
mod postmark;
#[cfg(feature = "postmark")]
pub use postmark::PostmarkMailer;

#[cfg(feature = "sendgrid")]
mod sendgrid;
#[cfg(feature = "sendgrid")]
pub use sendgrid::SendGridMailer;

#[cfg(feature = "brevo")]
mod brevo;
#[cfg(feature = "brevo")]
pub use brevo::BrevoMailer;

#[cfg(all(
    feature = "mailgun",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
mod mailgun;
#[cfg(all(
    feature = "mailgun",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
pub use mailgun::MailgunMailer;

#[cfg(feature = "amazon_ses")]
mod amazon_ses;
#[cfg(feature = "amazon_ses")]
pub use amazon_ses::AmazonSesMailer;

#[cfg(feature = "mailtrap")]
mod mailtrap;
#[cfg(feature = "mailtrap")]
pub use mailtrap::MailtrapMailer;

#[cfg(feature = "mailjet")]
mod mailjet;
#[cfg(feature = "mailjet")]
pub use mailjet::MailjetMailer;

#[cfg(feature = "socketlabs")]
mod socketlabs;
#[cfg(feature = "socketlabs")]
pub use socketlabs::SocketLabsMailer;

#[cfg(all(
    feature = "gmail",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
mod gmail;
#[cfg(all(
    feature = "gmail",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
pub use gmail::GmailMailer;

#[cfg(all(
    feature = "protonbridge",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
mod protonbridge;
#[cfg(all(
    feature = "protonbridge",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
pub use protonbridge::ProtonBridgeMailer;

#[cfg(feature = "jmap")]
mod jmap;
#[cfg(feature = "jmap")]
pub use jmap::JmapMailer;

#[cfg(feature = "local")]
mod local;
#[cfg(feature = "local")]
pub use local::LocalMailer;

mod logger;
pub use logger::LoggerMailer;
