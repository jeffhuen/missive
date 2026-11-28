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

#[cfg(any(feature = "_http", feature = "smtp"))]
pub(super) const REDACTED: &str = "[REDACTED]";

#[cfg(any(feature = "smtp", feature = "amazon_ses", feature = "mailtrap"))]
pub(super) struct RedactedOptional<'a, T>(pub(super) &'a Option<T>);

#[cfg(any(feature = "smtp", feature = "amazon_ses", feature = "mailtrap"))]
impl<T> std::fmt::Debug for RedactedOptional<'_, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            Some(_) => f.debug_tuple("Some").field(&REDACTED).finish(),
            None => f.write_str("None"),
        }
    }
}

#[cfg(feature = "_http")]
const DEFAULT_HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

#[cfg(feature = "_http")]
const USER_AGENT: &str = concat!("missive/", env!("CARGO_PKG_VERSION"));

#[cfg(feature = "_http")]
pub(super) const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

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

#[cfg(feature = "_http")]
fn initial_response_capacity(content_length: Option<u64>, max_bytes: usize) -> usize {
    // Cap initial allocation so a lying Content-Length near max_bytes cannot
    // pre-allocate a full MiB for a tiny or truncated body.
    const MAX_INITIAL_CAPACITY: usize = 64 * 1024;
    content_length
        .and_then(|len| usize::try_from(len).ok())
        .map_or(0, |len| len.min(max_bytes).min(MAX_INITIAL_CAPACITY))
}

#[cfg(feature = "_http")]
fn map_body_read_error(
    provider: &'static str,
    status: u16,
    err: &reqwest::Error,
) -> crate::MailError {
    let message = if err.is_timeout() {
        "response body read timed out"
    } else {
        "failed to read response body"
    };
    crate::MailError::provider_with_status(provider, message, status)
}

#[cfg(all(
    feature = "_http",
    any(all(target_family = "wasm", target_os = "unknown"), test)
))]
async fn read_bounded_stream<S, C, E>(
    stream: S,
    provider: &'static str,
    status: u16,
    content_length: Option<u64>,
    max_bytes: usize,
    map_err: impl FnOnce(E) -> crate::MailError,
) -> Result<Vec<u8>, crate::MailError>
where
    S: futures_core::Stream<Item = Result<C, E>>,
    C: AsRef<[u8]>,
{
    let mut stream = std::pin::pin!(stream);
    let mut bytes = Vec::with_capacity(initial_response_capacity(content_length, max_bytes));

    while let Some(next) = std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        let chunk = match next {
            Ok(chunk) => chunk,
            Err(err) => return Err(map_err(err)),
        };
        let chunk = chunk.as_ref();
        let remaining = max_bytes.saturating_sub(bytes.len());
        if chunk.len() > remaining {
            return Err(crate::MailError::provider_with_status(
                provider,
                "response body exceeded size limit",
                status,
            ));
        }
        bytes.extend_from_slice(chunk);
    }

    Ok(bytes)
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
    let mut bytes = Vec::with_capacity(initial_response_capacity(content_length, max_bytes));

    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| map_body_read_error(provider, status, &err))?
    {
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
    content_length: Option<u64>,
    max_bytes: usize,
) -> Result<Vec<u8>, crate::MailError> {
    read_bounded_stream(
        response.bytes_stream(),
        provider,
        status,
        content_length,
        max_bytes,
        |err| map_body_read_error(provider, status, &err),
    )
    .await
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

#[cfg(any(
    feature = "amazon_ses",
    feature = "brevo",
    all(
        feature = "mailgun",
        not(all(target_family = "wasm", target_os = "unknown"))
    ),
    feature = "mailjet",
    feature = "mailtrap",
    feature = "postmark",
    feature = "resend",
    feature = "sendgrid",
    feature = "socketlabs",
    test
))]
fn invalid_provider_option(key: &str, expected: &str) -> crate::MailError {
    crate::MailError::BuildError(format!(
        "invalid provider option `{key}`: expected {expected}"
    ))
}

#[cfg(any(
    feature = "amazon_ses",
    feature = "brevo",
    all(
        feature = "mailgun",
        not(all(target_family = "wasm", target_os = "unknown"))
    ),
    feature = "mailjet",
    feature = "mailtrap",
    feature = "postmark",
    feature = "resend",
    feature = "sendgrid",
    feature = "socketlabs",
    test
))]
fn option_str<'a>(email: &'a crate::Email, key: &str) -> Result<Option<&'a str>, crate::MailError> {
    match email.provider_options.get(key) {
        None => Ok(None),
        Some(serde_json::Value::String(value)) => Ok(Some(value.as_str())),
        Some(_) => Err(invalid_provider_option(key, "string")),
    }
}

#[cfg(any(feature = "mailjet", feature = "postmark", test))]
fn option_bool(email: &crate::Email, key: &str) -> Result<Option<bool>, crate::MailError> {
    match email.provider_options.get(key) {
        None => Ok(None),
        Some(serde_json::Value::Bool(value)) => Ok(Some(*value)),
        Some(_) => Err(invalid_provider_option(key, "boolean")),
    }
}

#[cfg(any(
    feature = "brevo",
    feature = "mailjet",
    feature = "postmark",
    feature = "sendgrid",
    test
))]
fn option_i64(email: &crate::Email, key: &str) -> Result<Option<i64>, crate::MailError> {
    match email.provider_options.get(key) {
        None => Ok(None),
        Some(value) => value
            .as_i64()
            .map(Some)
            .ok_or_else(|| invalid_provider_option(key, "integer")),
    }
}

#[cfg(any(
    feature = "brevo",
    all(
        feature = "mailgun",
        not(all(target_family = "wasm", target_os = "unknown"))
    ),
    feature = "mailjet",
    feature = "mailtrap",
    feature = "postmark",
    feature = "resend",
    feature = "sendgrid",
    feature = "socketlabs",
    test
))]
fn option_object<'a>(
    email: &'a crate::Email,
    key: &str,
) -> Result<Option<&'a serde_json::Map<String, serde_json::Value>>, crate::MailError> {
    match email.provider_options.get(key) {
        None => Ok(None),
        Some(serde_json::Value::Object(map)) => Ok(Some(map)),
        Some(_) => Err(invalid_provider_option(key, "JSON object")),
    }
}

#[cfg(any(
    feature = "brevo",
    all(
        feature = "mailgun",
        not(all(target_family = "wasm", target_os = "unknown"))
    ),
    feature = "sendgrid",
    test
))]
fn option_string_list(
    email: &crate::Email,
    key: &str,
) -> Result<Option<Vec<String>>, crate::MailError> {
    match email.provider_options.get(key) {
        None => Ok(None),
        Some(serde_json::Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                let serde_json::Value::String(value) = item else {
                    return Err(invalid_provider_option(key, "array of strings"));
                };
                values.push(value.clone());
            }
            Ok(Some(values))
        }
        Some(_) => Err(invalid_provider_option(key, "array of strings")),
    }
}

#[cfg(any(feature = "amazon_ses", feature = "resend", test))]
fn option_name_value_list(
    email: &crate::Email,
    key: &str,
) -> Result<Option<Vec<(String, String)>>, crate::MailError> {
    const EXPECTED: &str = "array of {name, value} objects";
    match email.provider_options.get(key) {
        None => Ok(None),
        Some(serde_json::Value::Array(items)) => {
            let mut pairs = Vec::with_capacity(items.len());
            for item in items {
                let serde_json::Value::Object(map) = item else {
                    return Err(invalid_provider_option(key, EXPECTED));
                };
                if map.len() != 2 {
                    return Err(invalid_provider_option(key, EXPECTED));
                }
                let (Some(serde_json::Value::String(name)), Some(serde_json::Value::String(value))) =
                    (map.get("name"), map.get("value"))
                else {
                    return Err(invalid_provider_option(key, EXPECTED));
                };
                pairs.push((name.clone(), value.clone()));
            }
            Ok(Some(pairs))
        }
        Some(_) => Err(invalid_provider_option(key, EXPECTED)),
    }
}

#[cfg(any(
    all(
        feature = "mailgun",
        not(all(target_family = "wasm", target_os = "unknown"))
    ),
    feature = "mailtrap",
    test
))]
fn encode_url_path_segment(segment: &str, label: &str) -> Result<String, crate::MailError> {
    const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

    if segment.is_empty()
        || segment == "."
        || segment == ".."
        || segment
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || matches!(ch, '/' | '\\' | '?' | '#'))
    {
        return Err(crate::MailError::Configuration(format!(
            "{label} must be a valid URL path segment"
        )));
    }

    let mut encoded = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push(HEX_UPPER[(byte >> 4) as usize] as char);
            encoded.push(HEX_UPPER[(byte & 0x0F) as usize] as char);
        }
    }

    Ok(encoded)
}

#[cfg(any(
    feature = "brevo",
    feature = "mailjet",
    feature = "mailtrap",
    feature = "resend",
    feature = "sendgrid",
    all(
        feature = "smtp",
        not(all(target_family = "wasm", target_os = "unknown"))
    ),
    test
))]
fn ensure_unique_header_names(
    headers: &[(String, String)],
    provider: &str,
) -> Result<(), crate::MailError> {
    if headers.len() <= 1 {
        return Ok(());
    }

    let mut seen = std::collections::HashSet::with_capacity(headers.len());
    for (name, _) in headers {
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(crate::MailError::UnsupportedFeature(format!(
                "{provider} does not support duplicate header names"
            )));
        }
    }
    Ok(())
}

#[cfg(any(
    feature = "brevo",
    feature = "mailjet",
    feature = "mailtrap",
    feature = "resend",
    feature = "sendgrid",
    test
))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct OrderedHeaders(Vec<(String, String)>);

#[cfg(any(
    feature = "brevo",
    feature = "mailjet",
    feature = "mailtrap",
    feature = "resend",
    feature = "sendgrid",
    test
))]
impl OrderedHeaders {
    fn from_unique_headers(
        headers: &[(String, String)],
        provider: &str,
    ) -> Result<Option<Self>, crate::MailError> {
        ensure_unique_header_names(headers, provider)?;
        if headers.is_empty() {
            Ok(None)
        } else {
            Ok(Some(Self(headers.to_vec())))
        }
    }

    #[cfg(feature = "sendgrid")]
    fn from_unique_pairs(
        headers: Vec<(String, String)>,
        provider: &str,
    ) -> Result<Self, crate::MailError> {
        ensure_unique_header_names(&headers, provider)?;
        Ok(Self(headers))
    }
}

#[cfg(any(
    feature = "brevo",
    feature = "mailjet",
    feature = "mailtrap",
    feature = "resend",
    feature = "sendgrid",
    test
))]
impl serde::Serialize for OrderedHeaders {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeMap;

        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (name, value) in &self.0 {
            map.serialize_entry(name, value)?;
        }
        map.end()
    }
}

#[cfg(any(
    feature = "amazon_ses",
    all(
        feature = "mailgun",
        not(all(target_family = "wasm", target_os = "unknown"))
    ),
    feature = "postmark",
    test
))]
fn format_rfc5322_address_list(addrs: &[&crate::Address]) -> Result<String, crate::MailError> {
    Ok(addrs
        .iter()
        .map(|addr| addr.formatted_rfc5322_ascii())
        .collect::<Result<Vec<_>, _>>()?
        .join(", "))
}

#[cfg(any(
    feature = "amazon_ses",
    all(
        feature = "mailgun",
        not(all(target_family = "wasm", target_os = "unknown"))
    ),
    feature = "postmark",
    test
))]
fn format_optional_rfc5322_address_list(
    addrs: &[&crate::Address],
) -> Result<Option<String>, crate::MailError> {
    if addrs.is_empty() {
        Ok(None)
    } else {
        format_rfc5322_address_list(addrs).map(Some)
    }
}

#[cfg(any(feature = "resend", feature = "unsent", test))]
fn format_rfc5322_addresses(addrs: &[&crate::Address]) -> Result<Vec<String>, crate::MailError> {
    addrs
        .iter()
        .map(|addr| addr.formatted_rfc5322_ascii())
        .collect()
}

#[cfg(any(feature = "resend", feature = "unsent", test))]
fn format_optional_rfc5322_addresses(
    addrs: &[&crate::Address],
) -> Result<Option<Vec<String>>, crate::MailError> {
    map_optional_addresses(addrs, crate::Address::formatted_rfc5322_ascii)
}

#[cfg(any(
    feature = "brevo",
    feature = "jmap",
    feature = "mailjet",
    feature = "mailtrap",
    feature = "resend",
    feature = "sendgrid",
    feature = "socketlabs",
    feature = "unsent",
    test
))]
fn map_optional_addresses<T>(
    addrs: &[&crate::Address],
    f: impl FnMut(&crate::Address) -> Result<T, crate::MailError>,
) -> Result<Option<Vec<T>>, crate::MailError> {
    if addrs.is_empty() {
        Ok(None)
    } else {
        addrs
            .iter()
            .copied()
            .map(f)
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
    }
}

#[cfg(test)]
#[cfg(feature = "_http")]
mod tests {
    use super::{
        DEFAULT_HTTP_TIMEOUT, HttpClient, MAX_RESPONSE_BYTES, USER_AGENT, default_http_client,
        read_bounded_stream, unparseable_json_error,
    };
    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    use super::{read_bounded_bytes, read_bounded_json};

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

    #[tokio::test]
    async fn read_bounded_stream_aborts_immediately_on_overflow_without_polling_further() {
        use std::pin::Pin;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::task::{Context, Poll};

        struct InfiniteChunkStream {
            polls: Arc<AtomicUsize>,
            chunk_size: usize,
        }

        impl futures_core::Stream for InfiniteChunkStream {
            type Item = Result<Vec<u8>, &'static str>;

            fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
                self.polls.fetch_add(1, Ordering::SeqCst);
                Poll::Ready(Some(Ok(vec![b'x'; self.chunk_size])))
            }
        }

        let polls = Arc::new(AtomicUsize::new(0));
        let stream = InfiniteChunkStream {
            polls: Arc::clone(&polls),
            chunk_size: 64 * 1024,
        };

        // 1 MiB / 64 KiB = 16 full chunks fit; the 17th chunk overflows and must abort immediately.
        let err = read_bounded_stream(
            stream,
            "test_provider",
            502,
            None,
            MAX_RESPONSE_BYTES,
            |_| {
                crate::MailError::provider_with_status(
                    "test_provider",
                    "failed to read response body",
                    502,
                )
            },
        )
        .await
        .expect_err("infinite lengthless stream exceeding 1 MiB must fail");

        assert_eq!(polls.load(Ordering::SeqCst), 17);
        assert_eq!(err.kind(), "provider_error");
        assert_eq!(err.provider_status(), Some(502));
        assert!(err.to_string().contains("exceeded size limit"));
    }

    #[tokio::test]
    async fn read_bounded_stream_preserves_status_on_stream_read_error() {
        use std::pin::Pin;
        use std::task::{Context, Poll};

        struct FailingAfterOneChunk {
            sent_first: bool,
        }

        impl futures_core::Stream for FailingAfterOneChunk {
            type Item = Result<Vec<u8>, &'static str>;

            fn poll_next(
                mut self: Pin<&mut Self>,
                _cx: &mut Context<'_>,
            ) -> Poll<Option<Self::Item>> {
                if !self.sent_first {
                    self.sent_first = true;
                    Poll::Ready(Some(Ok(b"{\"partial\":".to_vec())))
                } else {
                    Poll::Ready(Some(Err("connection reset")))
                }
            }
        }

        let err = read_bounded_stream(
            FailingAfterOneChunk { sent_first: false },
            "test_provider",
            429,
            Some(100),
            MAX_RESPONSE_BYTES,
            |_| {
                crate::MailError::provider_with_status(
                    "test_provider",
                    "failed to read response body",
                    429,
                )
            },
        )
        .await
        .expect_err("stream error after headers must preserve status");

        assert_eq!(err.kind(), "provider_error");
        assert_eq!(err.provider_status(), Some(429));
        assert_eq!(
            err.to_string(),
            "provider error (test_provider): failed to read response body"
        );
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

#[cfg(test)]
mod option_and_path_tests {
    use serde_json::json;

    use super::{
        OrderedHeaders, encode_url_path_segment, ensure_unique_header_names, option_bool,
        option_i64, option_name_value_list, option_object, option_str, option_string_list,
    };
    use crate::{Email, MailError};

    #[test]
    fn option_helpers_extract_valid_values_and_return_none_when_absent() {
        let empty = Email::new();
        assert_eq!(option_str(&empty, "k").unwrap(), None);
        assert_eq!(option_bool(&empty, "k").unwrap(), None);
        assert_eq!(option_i64(&empty, "k").unwrap(), None);
        assert_eq!(option_object(&empty, "k").unwrap(), None);
        assert_eq!(option_string_list(&empty, "k").unwrap(), None);
        assert_eq!(option_name_value_list(&empty, "k").unwrap(), None);

        let email = Email::new()
            .provider_option("str", "hello")
            .provider_option("bool", true)
            .provider_option("int", -42)
            .provider_option("obj", json!({"a": 1}))
            .provider_option("list", json!(["one", "two"]))
            .provider_option("tags", json!([{"name": "env", "value": "prod"}]));

        assert_eq!(option_str(&email, "str").unwrap(), Some("hello"));
        assert_eq!(option_bool(&email, "bool").unwrap(), Some(true));
        assert_eq!(option_i64(&email, "int").unwrap(), Some(-42));
        assert_eq!(
            option_object(&email, "obj")
                .unwrap()
                .and_then(|map| map.get("a")),
            Some(&json!(1))
        );
        assert_eq!(
            option_string_list(&email, "list").unwrap(),
            Some(vec!["one".to_string(), "two".to_string()])
        );
        assert_eq!(
            option_name_value_list(&email, "tags").unwrap(),
            Some(vec![("env".to_string(), "prod".to_string())])
        );
    }

    #[test]
    fn option_helpers_reject_wrong_types_and_null_without_echoing_values() {
        let sensitive = "secret-pii-value@example.com";

        for bad in [json!(null), json!(123), json!(true), json!([sensitive])] {
            let email = Email::new().provider_option("opt", bad);
            let err = option_str(&email, "opt").unwrap_err();
            assert!(matches!(err, MailError::BuildError(_)));
            assert!(err.to_string().contains("`opt`"));
            assert!(!err.to_string().contains(sensitive));
        }

        for bad in [json!(null), json!(sensitive), json!(1), json!({})] {
            let email = Email::new().provider_option("flag", bad);
            let err = option_bool(&email, "flag").unwrap_err();
            assert!(matches!(err, MailError::BuildError(_)));
            assert!(err.to_string().contains("`flag`"));
            assert!(!err.to_string().contains(sensitive));
        }

        for bad in [
            json!(null),
            json!(sensitive),
            json!(1.5),
            json!(true),
            json!(u64::MAX),
        ] {
            let email = Email::new().provider_option("num", bad);
            let err = option_i64(&email, "num").unwrap_err();
            assert!(matches!(err, MailError::BuildError(_)));
            assert!(err.to_string().contains("`num`"));
            assert!(!err.to_string().contains(sensitive));
        }

        for bad in [json!(null), json!(sensitive), json!(42), json!([sensitive])] {
            let email = Email::new().provider_option("map", bad);
            let err = option_object(&email, "map").unwrap_err();
            assert!(matches!(err, MailError::BuildError(_)));
            assert!(err.to_string().contains("`map`"));
            assert!(!err.to_string().contains(sensitive));
        }

        for bad in [
            json!(null),
            json!(sensitive),
            json!({"a": sensitive}),
            json!(["ok", 42]),
            json!([sensitive, null]),
        ] {
            let email = Email::new().provider_option("tags", bad);
            let err = option_string_list(&email, "tags").unwrap_err();
            assert!(matches!(err, MailError::BuildError(_)));
            assert!(err.to_string().contains("`tags`"));
            assert!(!err.to_string().contains(sensitive));
        }

        for bad in [
            json!(null),
            json!(sensitive),
            json!([[sensitive, "prod"]]),
            json!([{"name": sensitive}]),
            json!([{"name": sensitive, "value": 123}]),
            json!([{"name": sensitive, "value": "prod", "extra": true}]),
        ] {
            let email = Email::new().provider_option("structured", bad);
            let err = option_name_value_list(&email, "structured").unwrap_err();
            assert!(matches!(err, MailError::BuildError(_)));
            assert!(err.to_string().contains("`structured`"));
            assert!(!err.to_string().contains(sensitive));
            assert!(!format!("{err:?}").contains(sensitive));
        }
    }

    #[test]
    fn encode_url_path_segment_encodes_non_unreserved_and_rejects_unsafe_segments() {
        assert_eq!(
            encode_url_path_segment("mg.sub-domain_1~test.example.com", "domain").unwrap(),
            "mg.sub-domain_1~test.example.com"
        );
        assert_eq!(
            encode_url_path_segment("inbox+1@test:2%2f", "inbox").unwrap(),
            "inbox%2B1%40test%3A2%252f"
        );
        assert_eq!(
            encode_url_path_segment("café", "domain").unwrap(),
            "caf%C3%A9"
        );

        let sensitive_bad = "../secret-tenant?token=abc#frag";
        for invalid in [
            "",
            "   ",
            ".",
            "..",
            "../evil",
            "a/b",
            "a\\b",
            "a?x=1",
            "a#frag",
            "a b",
            "a\tb",
            "a\nb",
            "a\r\nb",
            "a\x00b",
            "a\x7fb",
            sensitive_bad,
        ] {
            let err = encode_url_path_segment(invalid, "test segment").unwrap_err();
            assert!(
                matches!(err, MailError::Configuration(_)),
                "expected Configuration error for {invalid:?}, got {err:?}"
            );
            assert!(err.to_string().contains("test segment"));
            assert!(!err.to_string().contains("secret-tenant"));
            assert!(!err.to_string().contains("token=abc"));
        }
    }

    #[test]
    fn ordered_headers_serializes_in_insertion_order_and_rejects_case_insensitive_duplicates() {
        let headers = vec![
            ("X-Z-First".to_string(), "1".to_string()),
            ("X-A-Second".to_string(), "2".to_string()),
            ("X-M-Third".to_string(), "3".to_string()),
        ];

        assert!(ensure_unique_header_names(&[], "TestProvider").is_ok());
        assert!(ensure_unique_header_names(&headers[..1], "TestProvider").is_ok());
        assert!(
            OrderedHeaders::from_unique_headers(&[], "TestProvider")
                .unwrap()
                .is_none()
        );

        let ordered = OrderedHeaders::from_unique_headers(&headers, "TestProvider")
            .unwrap()
            .expect("non-empty headers must produce Some");
        assert_eq!(
            serde_json::to_string(&ordered).unwrap(),
            r#"{"X-Z-First":"1","X-A-Second":"2","X-M-Third":"3"}"#
        );

        let exact_dup = vec![
            ("X-Secret-Header".to_string(), "secret-val-1".to_string()),
            ("X-Secret-Header".to_string(), "secret-val-2".to_string()),
        ];
        let err = ensure_unique_header_names(&exact_dup, "TestProvider").unwrap_err();
        assert!(matches!(err, MailError::UnsupportedFeature(_)));
        assert_eq!(
            err.to_string(),
            "unsupported feature: TestProvider does not support duplicate header names"
        );
        assert!(!err.to_string().contains("X-Secret-Header"));
        assert!(!err.to_string().contains("secret-val"));

        let case_dup = vec![
            ("X-Tag".to_string(), "first".to_string()),
            ("X-Other".to_string(), "mid".to_string()),
            ("x-tag".to_string(), "second".to_string()),
        ];
        let case_err = OrderedHeaders::from_unique_headers(&case_dup, "TestProvider").unwrap_err();
        assert!(matches!(case_err, MailError::UnsupportedFeature(_)));
    }

    #[test]
    fn address_wire_helpers_format_and_preserve_empty_option_semantics() {
        use super::{
            format_optional_rfc5322_address_list, format_optional_rfc5322_addresses,
            format_rfc5322_address_list, format_rfc5322_addresses, map_optional_addresses,
        };
        use crate::Address;

        let alice = Address::with_name("Alice", "alice@example.com");
        let idn = Address::new("user@例え.jp");
        let both = [&alice, &idn];

        assert_eq!(format_rfc5322_address_list(&[]).unwrap(), "");
        assert_eq!(
            format_rfc5322_address_list(&both).unwrap(),
            "\"Alice\" <alice@example.com>, user@xn--r8jz45g.jp"
        );
        assert_eq!(format_optional_rfc5322_address_list(&[]).unwrap(), None);
        assert_eq!(
            format_optional_rfc5322_address_list(&both).unwrap(),
            Some("\"Alice\" <alice@example.com>, user@xn--r8jz45g.jp".to_string())
        );

        assert_eq!(
            format_rfc5322_addresses(&both).unwrap(),
            vec![
                "\"Alice\" <alice@example.com>".to_string(),
                "user@xn--r8jz45g.jp".to_string(),
            ]
        );
        assert_eq!(format_optional_rfc5322_addresses(&[]).unwrap(), None);
        assert_eq!(
            format_optional_rfc5322_addresses(&both).unwrap(),
            Some(vec![
                "\"Alice\" <alice@example.com>".to_string(),
                "user@xn--r8jz45g.jp".to_string(),
            ])
        );

        assert_eq!(
            map_optional_addresses(&[], Address::to_ascii).unwrap(),
            None
        );
        assert_eq!(
            map_optional_addresses(&both, Address::to_ascii).unwrap(),
            Some(vec![
                "alice@example.com".to_string(),
                "user@xn--r8jz45g.jp".to_string(),
            ])
        );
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
pub(crate) use smtp::DEFAULT_SMTP_TIMEOUT;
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
pub use sendgrid::{SendGridCompression, SendGridMailer};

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
pub use logger::{LoggerMailer, LoggerVerbosity};
