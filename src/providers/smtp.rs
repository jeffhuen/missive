//! SMTP provider using lettre.
//!
//! # Example
//!
//! ```rust,ignore
//! use missive::providers::SmtpMailer;
//!
//! // With authentication
//! let mailer = SmtpMailer::new("smtp.example.com", 587)
//!     .credentials("username", "password")
//!     .build()?;
//!
//! // Without authentication (local relay)
//! let mailer = SmtpMailer::localhost();
//! ```
//!
//! ## Inline attachments
//!
//! If an inline attachment's filename contains whitespace, non-ASCII characters,
//! or MIME delimiters, set an explicit [`Attachment::content_id`](crate::Attachment::content_id)
//! such as `logo.png`. Use that ID in the HTML `cid:` URL.

use std::time::Duration;

use async_trait::async_trait;
use lettre::{
    transport::smtp::authentication::Credentials, AsyncSmtpTransport, AsyncTransport,
    Tokio1Executor,
};

use crate::email::PreparedEmail;
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

use super::lettre_mime::build_message;

/// Default network timeout for SMTP connections.
const DEFAULT_SMTP_TIMEOUT: Duration = Duration::from_secs(30);

/// Standard port for implicit TLS SMTP submission (RFC 8314).
const SMTP_IMPLICIT_TLS_PORT: u16 = 465;

/// SMTP email provider.
#[must_use = "SmtpMailer values should be delivered with or stored for later use"]
pub struct SmtpMailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    timeout: Option<Duration>,
}

impl SmtpMailer {
    /// Create a new SMTP mailer builder with TLS.
    ///
    /// Defaults to implicit TLS ([`TlsMode::Tls`]) on port 465 and STARTTLS
    /// ([`TlsMode::StartTls`]) on all other ports (such as 587), with a
    /// 30-second network timeout.
    #[allow(clippy::new_ret_no_self)]
    pub fn new(host: &str, port: u16) -> SmtpBuilder {
        SmtpBuilder {
            host: host.to_string(),
            port,
            credentials: None,
            tls: TlsMode::default_for_port(port),
            timeout: Some(DEFAULT_SMTP_TIMEOUT),
        }
    }

    /// Create a new SMTP mailer for localhost (no TLS, no auth, 30-second timeout).
    pub fn localhost() -> Self {
        let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous("localhost")
            .port(25)
            .timeout(Some(DEFAULT_SMTP_TIMEOUT))
            .build();

        Self {
            transport,
            timeout: Some(DEFAULT_SMTP_TIMEOUT),
        }
    }
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for SmtpMailer {
    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        let message = build_message(email).await?;

        let response = match self.timeout {
            Some(timeout) => tokio::time::timeout(timeout, self.transport.send(message))
                .await
                .map_err(|_| {
                    MailError::SendError(format!("SMTP delivery timed out after {timeout:?}"))
                })??,
            None => self.transport.send(message).await?,
        };

        // Extract message ID from SMTP response, or generate one
        let message_id = response
            .message()
            .next()
            .and_then(|m| m.lines().next())
            .map(|s| s.to_string())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

        Ok(DeliveryResult::new(message_id))
    }

    fn provider_name(&self) -> &'static str {
        "smtp"
    }
}

/// TLS mode for SMTP connection.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum TlsMode {
    /// No TLS (dangerous, only for localhost)
    None,
    /// STARTTLS - upgrade to TLS after connecting (port 587)
    StartTls,
    /// Implicit TLS - connect with TLS from start (port 465)
    Tls,
}

impl TlsMode {
    /// Select the default TLS mode for an SMTP port.
    ///
    /// Port 465 uses implicit TLS (RFC 8314); all other ports default to STARTTLS.
    pub(crate) const fn default_for_port(port: u16) -> Self {
        match port {
            SMTP_IMPLICIT_TLS_PORT => Self::Tls,
            _ => Self::StartTls,
        }
    }
}

/// Builder for SmtpMailer.
#[must_use = "SmtpBuilder configuration methods return a modified builder; chain or assign the returned value"]
pub struct SmtpBuilder {
    host: String,
    port: u16,
    credentials: Option<Credentials>,
    tls: TlsMode,
    timeout: Option<Duration>,
}

impl SmtpBuilder {
    /// Set SMTP credentials.
    pub fn credentials(mut self, username: &str, password: &str) -> Self {
        self.credentials = Some(Credentials::new(username.to_string(), password.to_string()));
        self
    }

    /// Set TLS mode.
    pub fn tls(mut self, mode: TlsMode) -> Self {
        self.tls = mode;
        self
    }

    /// Disable TLS (dangerous, only for localhost/testing).
    pub fn no_tls(mut self) -> Self {
        self.tls = TlsMode::None;
        self
    }

    /// Set the SMTP network timeout (default: 30 seconds).
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Disable the SMTP network timeout.
    pub fn no_timeout(mut self) -> Self {
        self.timeout = None;
        self
    }

    /// Build the SmtpMailer.
    ///
    /// This is fallible for TLS modes because lettre may reject TLS transport
    /// parameters while constructing the transport. Requested TLS modes are
    /// never silently downgraded; use [`SmtpBuilder::no_tls`] for explicit
    /// plaintext SMTP.
    pub fn build(self) -> Result<SmtpMailer, MailError> {
        let mut transport = match self.tls {
            TlsMode::None => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&self.host),
            TlsMode::StartTls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&self.host)?,
            TlsMode::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(&self.host)?,
        }
        .port(self.port)
        .timeout(self.timeout);

        if let Some(creds) = self.credentials {
            transport = transport.credentials(creds);
        }

        Ok(SmtpMailer {
            transport: transport.build(),
            timeout: self.timeout,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Attachment, Email};
    use std::fs;

    #[tokio::test]
    async fn build_message_loads_lazy_attachment_data() {
        let path = std::env::temp_dir().join(format!(
            "missive-smtp-lazy-attachment-{}.txt",
            std::process::id()
        ));
        fs::write(&path, b"assemble").unwrap();

        let email = Email::new()
            .from("tony.stark@example.com")
            .to("steve.rogers@example.com")
            .subject("Hello, Avengers!")
            .text_body("Hello")
            .attachment(Attachment::from_path_lazy(&path).unwrap());

        let message = build_message(&email).await.unwrap();
        fs::remove_file(&path).unwrap();

        let raw = String::from_utf8(message.formatted()).unwrap();
        assert!(raw.contains("assemble"));
    }

    #[tokio::test]
    async fn build_message_returns_error_for_missing_lazy_attachment() {
        let path = std::env::temp_dir().join(format!(
            "missive-smtp-missing-attachment-{}.txt",
            std::process::id()
        ));
        fs::write(&path, b"assemble").unwrap();

        let email = Email::new()
            .from("tony.stark@example.com")
            .to("steve.rogers@example.com")
            .subject("Hello, Avengers!")
            .text_body("Hello")
            .attachment(Attachment::from_path_lazy(&path).unwrap());
        fs::remove_file(&path).unwrap();

        let err = build_message(&email).await.unwrap_err();
        assert!(matches!(err, MailError::AttachmentFileNotFound(_)));
    }

    #[tokio::test]
    async fn build_message_includes_custom_headers() {
        let email = Email::new()
            .from("tony.stark@example.com")
            .to("steve.rogers@example.com")
            .subject("Hello, Avengers!")
            .text_body("Hello")
            .header("X-Campaign", "Avengers");

        let message = build_message(&email).await.unwrap();
        let raw = String::from_utf8(message.formatted()).unwrap();

        assert!(raw.contains("\r\nX-Campaign: Avengers\r\n"));
    }

    #[tokio::test]
    async fn build_message_invalid_attachment_content_type_uses_octet_stream() {
        let email = Email::new()
            .from("tony.stark@example.com")
            .to("steve.rogers@example.com")
            .subject("Hello, Avengers!")
            .text_body("Hello")
            .attachment(
                Attachment::from_bytes("payload.bin", vec![0, 1, 2])
                    .content_type("not a valid MIME type"),
            );

        let message = build_message(&email).await.unwrap();
        let raw = String::from_utf8(message.formatted()).unwrap();

        assert!(raw.contains("Content-Type: application/octet-stream"));
        assert!(!raw.contains("Content-Type: text/plain; name=payload.bin"));
    }

    fn message_email() -> Email {
        Email::new()
            .from("sender@example.com")
            .to("recipient@example.com")
    }

    #[tokio::test]
    async fn build_message_sends_text_or_html_without_a_multipart_wrapper() {
        for (email, content_type) in [
            (message_email().text_body("Hello"), "text/plain"),
            (message_email().html_body("<h1>Hello</h1>"), "text/html"),
        ] {
            let message = build_message(&email).await.unwrap();
            let raw = String::from_utf8(message.formatted()).unwrap();
            assert!(raw.contains(&format!("Content-Type: {content_type}")));
            assert!(!raw.contains("multipart/"));
        }
    }

    #[tokio::test]
    async fn build_message_puts_single_part_body_directly_in_mixed() {
        for (email, root_type) in [
            (message_email().text_body("Hello"), "text/plain"),
            (message_email().html_body("<h1>Hello</h1>"), "text/html"),
        ] {
            let email = email.attachment(Attachment::from_bytes("report.txt", b"Report".to_vec()));
            let message = build_message(&email).await.unwrap();
            let raw = String::from_utf8(message.formatted()).unwrap();
            let (headers, body) = raw.split_once("\r\n\r\n").unwrap();
            assert!(headers.contains("Content-Type: multipart/mixed;"));
            assert_eq!(raw.matches("multipart/mixed").count(), 1);
            let boundary = mime_boundary(headers);
            assert!(body.starts_with(&format!("--{boundary}\r\nContent-Type: {root_type};")));
            assert!(body.contains("Content-Disposition: attachment; filename=\"report.txt\""));
        }
    }

    fn mime_boundary(headers: &str) -> &str {
        headers
            .split("boundary=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
    }

    #[tokio::test]
    async fn build_message_groups_inline_attachments_with_html() {
        let mut fallback = Attachment::from_bytes("fallback.png", vec![1, 2, 3]).inline();
        fallback.content_id = None;
        let email = message_email()
            .html_body("<img src=\"cid:logo\">")
            .attachment(
                Attachment::from_bytes("logo.png", vec![1, 2, 3])
                    .inline()
                    .content_id("<logo>"),
            )
            .attachment(fallback);

        let message = build_message(&email).await.unwrap();
        let raw = String::from_utf8(message.formatted()).unwrap();
        let (headers, body) = raw.split_once("\r\n\r\n").unwrap();
        assert!(headers.contains("Content-Type: multipart/related;"));
        assert!(headers.contains("type=\"text/html\""));
        assert!(!raw.contains("multipart/mixed"));
        assert!(body.contains("Content-Type: text/html;"));
        assert!(body.contains("Content-ID: <logo>\r\n"));
        assert!(body.contains("Content-ID: <fallback.png>\r\n"));
        assert_eq!(body.matches("Content-Disposition: inline\r\n").count(), 2);
    }

    #[tokio::test]
    async fn build_message_wraps_related_and_regular_attachments_in_mixed() {
        let email = message_email()
            .text_body("Logo")
            .html_body("<img src=\"cid:logo\">")
            .attachment(Attachment::from_bytes("report.txt", b"Report".to_vec()))
            .attachment(
                Attachment::from_bytes("logo.png", vec![1, 2, 3])
                    .inline()
                    .content_id("logo"),
            );

        let message = build_message(&email).await.unwrap();
        let raw = String::from_utf8(message.formatted()).unwrap();
        let (headers, body) = raw.split_once("\r\n\r\n").unwrap();
        assert!(headers.contains("Content-Type: multipart/mixed;"));
        let related = body
            .split_once("Content-Type: multipart/related;")
            .unwrap()
            .1;
        let related_headers = related.split_once("\r\n\r\n").unwrap().0;
        assert!(related_headers.contains("type=\"multipart/alternative\""));
        let boundary = mime_boundary(related_headers);
        let (related, mixed) = related.split_once(&format!("--{boundary}--\r\n")).unwrap();
        assert!(related.contains("Content-Type: multipart/alternative;"));
        assert!(related.contains("Content-ID: <logo>\r\n"));
        assert!(!related.contains("Content-Disposition: attachment"));
        assert!(mixed.contains("Content-Disposition: attachment; filename=\"report.txt\""));
    }

    #[tokio::test]
    async fn build_message_sets_plain_text_as_related_root_type() {
        let email = message_email().text_body("Logo").attachment(
            Attachment::from_bytes("logo.png", vec![1, 2, 3])
                .inline()
                .content_id("logo@example.com"),
        );

        let message = build_message(&email).await.unwrap();
        let raw = String::from_utf8(message.formatted()).unwrap();
        let (headers, body) = raw.split_once("\r\n\r\n").unwrap();
        assert!(headers.contains("Content-Type: multipart/related;"));
        assert!(headers.contains("type=\"text/plain\""));
        let boundary = mime_boundary(headers);
        assert!(body.starts_with(&format!("--{boundary}\r\nContent-Type: text/plain;")));
        assert!(body.contains("Content-ID: <logo@example.com>\r\n"));
    }

    #[tokio::test]
    async fn build_message_rejects_invalid_inline_content_ids() {
        for cid in [
            "<<logo>>",
            "",
            "line\r\nbreak",
            "café.png",
            "logo image",
            "logo\timage",
            "logo\"image",
            "logo\\image",
        ] {
            let email = message_email().attachment(
                Attachment::from_bytes("logo.png", vec![1, 2, 3])
                    .inline()
                    .content_id(cid),
            );
            assert!(matches!(
                build_message(&email).await,
                Err(MailError::BuildError(_))
            ));
        }
    }

    #[test]
    fn no_tls_builder_is_explicit_plaintext() {
        let mailer = SmtpMailer::new("not a valid host name", 25)
            .no_tls()
            .build()
            .unwrap();

        assert_eq!(mailer.provider_name(), "smtp");
    }

    #[test]
    fn smtp_builder_defaults_to_implicit_tls_on_port_465() {
        let builder = SmtpMailer::new("smtp.example.com", 465);
        assert_eq!(builder.tls, TlsMode::Tls);

        let mailer = builder.build().unwrap();
        let transport = format!("{:?}", mailer.transport);
        assert!(transport.contains("port: 465"), "{transport}");
        assert!(transport.contains("tls: Wrapper"), "{transport}");
    }

    #[test]
    fn smtp_builder_defaults_to_starttls_on_port_587() {
        let builder = SmtpMailer::new("smtp.example.com", 587);
        assert_eq!(builder.tls, TlsMode::StartTls);

        let mailer = builder.build().unwrap();
        let transport = format!("{:?}", mailer.transport);
        assert!(transport.contains("port: 587"), "{transport}");
        assert!(transport.contains("tls: Required"), "{transport}");
    }

    #[test]
    fn smtp_builder_defaults_to_30_second_timeout() {
        for (port, mode) in [
            (587, TlsMode::StartTls),
            (465, TlsMode::Tls),
            (25, TlsMode::None),
        ] {
            let builder = SmtpMailer::new("smtp.example.com", port).tls(mode);
            assert_eq!(builder.timeout, Some(DEFAULT_SMTP_TIMEOUT));

            let mailer = builder.build().unwrap();
            assert_eq!(mailer.timeout, Some(DEFAULT_SMTP_TIMEOUT));
            let transport = format!("{:?}", mailer.transport);
            assert!(transport.contains("timeout: Some(30s)"), "{transport}");
        }
    }

    #[test]
    fn smtp_localhost_sets_default_timeout() {
        let mailer = SmtpMailer::localhost();
        assert_eq!(mailer.timeout, Some(DEFAULT_SMTP_TIMEOUT));
        let transport = format!("{:?}", mailer.transport);

        assert!(transport.contains("port: 25"), "{transport}");
        assert!(transport.contains("timeout: Some(30s)"), "{transport}");
    }

    #[test]
    fn smtp_builder_timeout_overrides_default_timeout() {
        let custom = Duration::from_secs(7);
        let builder = SmtpMailer::new("smtp.example.com", 587).timeout(custom);
        assert_eq!(builder.timeout, Some(custom));

        let mailer = builder.build().unwrap();
        assert_eq!(mailer.timeout, Some(custom));
        let transport = format!("{:?}", mailer.transport);
        assert!(transport.contains("timeout: Some(7s)"), "{transport}");
    }

    #[test]
    fn smtp_builder_no_timeout_disables_timeout() {
        let builder = SmtpMailer::new("smtp.example.com", 587).no_timeout();
        assert_eq!(builder.timeout, None);

        let mailer = builder.build().unwrap();
        assert_eq!(mailer.timeout, None);
        let transport = format!("{:?}", mailer.transport);
        assert!(transport.contains("timeout: None"), "{transport}");
    }

    #[tokio::test]
    async fn smtp_deliver_times_out_when_server_withholds_greeting() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (accepted_tx, accepted_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();

        let server = tokio::spawn(async move {
            let (_socket, _peer) = listener.accept().await.unwrap();
            let _ = accepted_tx.send(());
            let _ = release_rx.await;
        });

        let mailer = SmtpMailer::new("127.0.0.1", port)
            .no_tls()
            .timeout(Duration::from_millis(100))
            .build()
            .unwrap();
        let prepared =
            PreparedEmail::new(message_email().subject("Timeout test").text_body("Hello")).unwrap();

        let started = std::time::Instant::now();
        let err = mailer.deliver_prepared(&prepared).await.unwrap_err();
        let elapsed = started.elapsed();

        assert!(
            accepted_rx.await.is_ok(),
            "server should have accepted TCP before SMTP greeting timed out"
        );
        drop(release_tx);
        server.await.unwrap();

        assert!(
            matches!(err, MailError::SendError(_)),
            "unexpected error: {err:?}"
        );
        assert!(err.to_string().contains("timed out"), "{err}");
        assert!(
            elapsed < Duration::from_secs(2),
            "delivery should time out promptly, took {elapsed:?}"
        );
    }
}
