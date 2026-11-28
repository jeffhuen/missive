//! SMTP provider using lettre.
//!
//! # Example
//!
//! ```rust,no_run
//! # fn main() -> Result<(), missive::MailError> {
//! use missive::providers::SmtpMailer;
//!
//! // With authentication
//! let mailer = SmtpMailer::new("smtp.example.com", 587)
//!     .credentials("username", "password")
//!     .build()?;
//!
//! // Without authentication (local relay)
//! let local_mailer = SmtpMailer::localhost();
//! # let _ = (mailer, local_mailer);
//! # Ok(())
//! # }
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
    address::Envelope,
    transport::smtp::{
        authentication::{Credentials, DEFAULT_MECHANISMS},
        client::{AsyncSmtpConnection, Tls, TlsParameters},
        extension::ClientId,
        response::Response,
    },
};

use crate::email::PreparedEmail;
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

use super::lettre_mime::{BccHeader, build_message, validate_message};

/// Default network timeout for SMTP delivery (connect, TLS, auth, and DATA).
pub(crate) const DEFAULT_SMTP_TIMEOUT: Duration = Duration::from_secs(30);

/// Best-effort timeout for sending QUIT after the server accepts DATA with 250.
const SMTP_QUIT_TIMEOUT: Duration = Duration::from_secs(2);

/// Standard port for implicit TLS SMTP submission (RFC 8314).
const SMTP_IMPLICIT_TLS_PORT: u16 = 465;

/// SMTP email provider.
#[must_use = "SmtpMailer values should be delivered with or stored for later use"]
pub struct SmtpMailer {
    host: String,
    port: u16,
    hello_name: ClientId,
    credentials: Option<Credentials>,
    tls: Tls,
    timeout: Option<Duration>,
}

impl std::fmt::Debug for SmtpMailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let tls = match &self.tls {
            Tls::None => "none",
            Tls::Required(_) => "starttls",
            Tls::Wrapper(_) => "tls",
            _ => "other",
        };
        f.debug_struct("SmtpMailer")
            .field("host", &super::REDACTED)
            .field("port", &self.port)
            .field("credentials", &super::RedactedOptional(&self.credentials))
            .field("tls", &tls)
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl SmtpMailer {
    /// Create a new SMTP mailer builder with TLS.
    ///
    /// Defaults to implicit TLS ([`TlsMode::Tls`]) on port 465 and STARTTLS
    /// ([`TlsMode::StartTls`]) on all other ports (such as 587), with a
    /// 30-second network timeout.
    #[expect(
        clippy::new_ret_no_self,
        reason = "SmtpMailer::new returns SmtpBuilder as part of the public builder API"
    )]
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
        Self {
            host: "localhost".to_string(),
            port: 25,
            hello_name: ClientId::default(),
            credentials: None,
            tls: Tls::None,
            timeout: Some(DEFAULT_SMTP_TIMEOUT),
        }
    }

    async fn send_before_quit(
        &self,
        envelope: &Envelope,
        formatted: &[u8],
    ) -> Result<(AsyncSmtpConnection, Response), MailError> {
        let implicit_tls = match &self.tls {
            Tls::Wrapper(tls_parameters) => Some(tls_parameters.clone()),
            _ => None,
        };
        let mut conn = AsyncSmtpConnection::connect_tokio1(
            (self.host.as_str(), self.port),
            self.timeout,
            &self.hello_name,
            implicit_tls,
            None,
        )
        .await?;

        if let Tls::Required(tls_parameters) = &self.tls {
            conn.starttls(tls_parameters.clone(), &self.hello_name)
                .await?;
        }

        if let Some(credentials) = &self.credentials {
            conn.auth(DEFAULT_MECHANISMS, credentials).await?;
        }

        let response = conn.send(envelope, formatted).await?;
        Ok((conn, response))
    }
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for SmtpMailer {
    fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
        PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
        for email in emails {
            validate_message(email.as_email(), BccHeader::Strip)?;
        }
        Ok(())
    }

    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let message = build_message(email.as_email(), BccHeader::Strip).await?;
        let envelope = message.envelope();
        let formatted = message.formatted();

        let send_future = self.send_before_quit(envelope, &formatted);
        let (mut conn, response) = match self.timeout {
            Some(timeout) => tokio::time::timeout(timeout, send_future)
                .await
                .map_err(|_| {
                    MailError::SendError(format!("SMTP delivery timed out after {timeout:?}"))
                })??,
            None => send_future.await?,
        };

        // DATA has already been accepted with 250; bound QUIT cleanup separately
        // and ignore QUIT timeouts or errors so accepted mail is not reported failed.
        let quit_timeout = self
            .timeout
            .map_or(SMTP_QUIT_TIMEOUT, |timeout| timeout.min(SMTP_QUIT_TIMEOUT));
        let _ = tokio::time::timeout(quit_timeout, conn.abort()).await;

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

impl std::fmt::Debug for SmtpBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmtpBuilder")
            .field("host", &super::REDACTED)
            .field("port", &self.port)
            .field("credentials", &super::RedactedOptional(&self.credentials))
            .field("tls", &self.tls)
            .field("timeout", &self.timeout)
            .finish()
    }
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
        let tls = match self.tls {
            TlsMode::None => Tls::None,
            TlsMode::StartTls => Tls::Required(TlsParameters::new(self.host.clone())?),
            TlsMode::Tls => Tls::Wrapper(TlsParameters::new(self.host.clone())?),
        };

        Ok(SmtpMailer {
            host: self.host,
            port: self.port,
            hello_name: ClientId::default(),
            credentials: self.credentials,
            tls,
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

        let message = build_message(&email, BccHeader::Strip).await.unwrap();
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

        let err = build_message(&email, BccHeader::Strip).await.unwrap_err();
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

        let message = build_message(&email, BccHeader::Strip).await.unwrap();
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

        let message = build_message(&email, BccHeader::Strip).await.unwrap();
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
            let message = build_message(&email, BccHeader::Strip).await.unwrap();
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
            let message = build_message(&email, BccHeader::Strip).await.unwrap();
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

        let message = build_message(&email, BccHeader::Strip).await.unwrap();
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

        let message = build_message(&email, BccHeader::Strip).await.unwrap();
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

        let message = build_message(&email, BccHeader::Strip).await.unwrap();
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
                build_message(&email, BccHeader::Strip).await,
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
        assert_eq!(mailer.port, 465);
        assert!(matches!(mailer.tls, Tls::Wrapper(_)));
    }

    #[test]
    fn smtp_builder_defaults_to_starttls_on_port_587() {
        let builder = SmtpMailer::new("smtp.example.com", 587);
        assert_eq!(builder.tls, TlsMode::StartTls);

        let mailer = builder.build().unwrap();
        assert_eq!(mailer.port, 587);
        assert!(matches!(mailer.tls, Tls::Required(_)));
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
            assert_eq!(mailer.port, port);
            assert_eq!(mailer.timeout, Some(DEFAULT_SMTP_TIMEOUT));
            match mode {
                TlsMode::None => assert!(matches!(mailer.tls, Tls::None)),
                TlsMode::StartTls => assert!(matches!(mailer.tls, Tls::Required(_))),
                TlsMode::Tls => assert!(matches!(mailer.tls, Tls::Wrapper(_))),
            }
        }
    }

    #[test]
    fn smtp_localhost_sets_default_timeout() {
        let mailer = SmtpMailer::localhost();
        assert_eq!(mailer.host, "localhost");
        assert_eq!(mailer.port, 25);
        assert!(matches!(mailer.tls, Tls::None));
        assert_eq!(mailer.timeout, Some(DEFAULT_SMTP_TIMEOUT));
    }

    #[test]
    fn smtp_builder_timeout_overrides_default_timeout() {
        let custom = Duration::from_secs(7);
        let builder = SmtpMailer::new("smtp.example.com", 587).timeout(custom);
        assert_eq!(builder.timeout, Some(custom));

        let mailer = builder.build().unwrap();
        assert_eq!(mailer.timeout, Some(custom));
    }

    #[test]
    fn smtp_builder_no_timeout_disables_timeout() {
        let builder = SmtpMailer::new("smtp.example.com", 587).no_timeout();
        assert_eq!(builder.timeout, None);

        let mailer = builder.build().unwrap();
        assert_eq!(mailer.timeout, None);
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
        let err = tokio::time::timeout(Duration::from_secs(2), mailer.deliver_prepared(&prepared))
            .await
            .expect("deliver_prepared should time out instead of hanging")
            .unwrap_err();
        let elapsed = started.elapsed();

        let accepted = tokio::time::timeout(Duration::from_secs(2), accepted_rx)
            .await
            .expect("server accept signal should not hang");
        assert!(
            accepted.is_ok(),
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

    #[tokio::test]
    async fn smtp_deliver_succeeds_when_server_withholds_quit_reply_after_data_250() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (quit_seen_tx, quit_seen_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();

        let server = tokio::spawn(async move {
            let (socket, _peer) = listener.accept().await.unwrap();
            let (reader, mut writer) = socket.into_split();
            let mut reader = BufReader::new(reader);
            let mut line = String::new();

            writer
                .write_all(b"220 localhost ESMTP test\r\n")
                .await
                .unwrap();
            writer.flush().await.unwrap();

            // EHLO
            line.clear();
            reader.read_line(&mut line).await.unwrap();
            assert!(line.to_ascii_uppercase().starts_with("EHLO"), "{line}");
            writer.write_all(b"250 localhost\r\n").await.unwrap();
            writer.flush().await.unwrap();

            // MAIL FROM
            line.clear();
            reader.read_line(&mut line).await.unwrap();
            assert!(
                line.to_ascii_uppercase().starts_with("MAIL FROM:"),
                "{line}"
            );
            writer.write_all(b"250 OK\r\n").await.unwrap();
            writer.flush().await.unwrap();

            // RCPT TO
            line.clear();
            reader.read_line(&mut line).await.unwrap();
            assert!(line.to_ascii_uppercase().starts_with("RCPT TO:"), "{line}");
            writer.write_all(b"250 OK\r\n").await.unwrap();
            writer.flush().await.unwrap();

            // DATA
            line.clear();
            reader.read_line(&mut line).await.unwrap();
            assert_eq!(line.to_ascii_uppercase(), "DATA\r\n");
            writer
                .write_all(b"354 End data with <CR><LF>.<CR><LF>\r\n")
                .await
                .unwrap();
            writer.flush().await.unwrap();

            // Read message body until CRLF.CRLF
            loop {
                line.clear();
                let read = reader.read_line(&mut line).await.unwrap();
                assert!(read > 0, "unexpected EOF while reading DATA");
                if line == ".\r\n" {
                    break;
                }
            }
            writer
                .write_all(b"250 2.0.0 Ok: queued as msg-123\r\n")
                .await
                .unwrap();
            writer.flush().await.unwrap();

            // Read QUIT and intentionally withhold any reply until released.
            line.clear();
            reader.read_line(&mut line).await.unwrap();
            assert_eq!(line.to_ascii_uppercase(), "QUIT\r\n");
            let _ = quit_seen_tx.send(());
            let _ = release_rx.await;
        });

        let mailer = SmtpMailer::new("127.0.0.1", port)
            .no_tls()
            .timeout(Duration::from_millis(100))
            .build()
            .unwrap();
        let prepared = PreparedEmail::new(
            message_email()
                .subject("Stalled QUIT test")
                .text_body("Hello"),
        )
        .unwrap();

        let started = std::time::Instant::now();
        let result =
            tokio::time::timeout(Duration::from_secs(2), mailer.deliver_prepared(&prepared))
                .await
                .expect("deliver_prepared should not hang on stalled QUIT")
                .expect("accepted DATA 250 should succeed even if QUIT stalls");
        let elapsed = started.elapsed();

        let quit_seen = tokio::time::timeout(Duration::from_secs(2), quit_seen_rx)
            .await
            .expect("server should have observed QUIT");
        assert!(quit_seen.is_ok());
        drop(release_tx);
        server.await.unwrap();

        assert_eq!(result.message_id, "2.0.0 Ok: queued as msg-123");
        assert!(
            elapsed < Duration::from_secs(2),
            "delivery should return promptly after stalled QUIT, took {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn smtp_deliver_many_rejects_duplicate_headers_on_email_2_before_connecting() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (accepted_tx, mut accepted_rx) = tokio::sync::oneshot::channel();

        let server = tokio::spawn(async move {
            if let Ok((_socket, _peer)) = listener.accept().await {
                let _ = accepted_tx.send(());
            }
        });

        let mailer = SmtpMailer::new("127.0.0.1", port)
            .no_tls()
            .timeout(Duration::from_millis(200))
            .build()
            .unwrap();

        let valid = message_email().subject("Valid 1").text_body("Hi");
        let exact_dup = message_email()
            .subject("Dup 2")
            .text_body("Hi")
            .header("X-Tag", "one")
            .header("X-Tag", "two");
        let case_dup = message_email()
            .subject("Case Dup 2")
            .text_body("Hi")
            .header("X-Tag", "one")
            .header("x-tag", "two");

        for bad in [&exact_dup, &case_dup] {
            let err = mailer
                .deliver_many(&[valid.clone(), bad.clone()])
                .await
                .expect_err("duplicate header on email 2 must fail before connecting");
            assert!(
                matches!(err, MailError::UnsupportedFeature(ref msg) if msg.contains("duplicate header")),
                "unexpected error: {err:?}"
            );

            let prepared = vec![
                PreparedEmail::new(valid.clone()).unwrap(),
                PreparedEmail::new(bad.clone()).unwrap(),
            ];
            let err_prepared = mailer
                .deliver_many_prepared(&prepared)
                .await
                .expect_err("deliver_many_prepared must preflight duplicate headers on email 2");
            assert!(matches!(err_prepared, MailError::UnsupportedFeature(_)));
        }

        assert!(
            accepted_rx.try_recv().is_err(),
            "SMTP must not open a TCP connection when batch preflight rejects duplicate headers"
        );
        server.abort();
    }

    #[tokio::test]
    async fn smtp_deliver_many_rejects_unrewritable_raw_recipient_duplicate_on_email_2_before_connecting()
     {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (accepted_tx, mut accepted_rx) = tokio::sync::oneshot::channel();

        let server = tokio::spawn(async move {
            if let Ok((_socket, _peer)) = listener.accept().await {
                let _ = accepted_tx.send(());
            }
        });

        let mailer = SmtpMailer::new("127.0.0.1", port)
            .no_tls()
            .timeout(Duration::from_millis(200))
            .build()
            .unwrap();

        let valid = message_email().subject("Valid 1").text_body("Hi");
        let unrewritable_cc = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .header("Cc", "alice@example.com,\u{00a0}Bob <bob@example.com>")
            .subject("Bad raw Cc 2")
            .text_body("Hi");
        let invalid_cid = message_email()
            .subject("Bad cid 2")
            .text_body("Hi")
            .attachment(
                Attachment::from_bytes("logo.png", vec![1, 2, 3])
                    .inline()
                    .content_id("bad cid"),
            );

        for bad in [&unrewritable_cc, &invalid_cid] {
            let err = mailer
                .deliver_many(&[valid.clone(), bad.clone()])
                .await
                .expect_err("invalid email 2 must fail batch preflight before connecting");
            assert!(
                matches!(err, MailError::BuildError(_)),
                "unexpected error: {err:?}"
            );

            let prepared = vec![
                PreparedEmail::new(valid.clone()).unwrap(),
                PreparedEmail::new(bad.clone()).unwrap(),
            ];
            let err_prepared = mailer
                .deliver_many_prepared(&prepared)
                .await
                .expect_err("deliver_many_prepared must preflight email 2 before connecting");
            assert!(
                matches!(err_prepared, MailError::BuildError(_)),
                "unexpected error: {err_prepared:?}"
            );
        }

        assert!(
            accepted_rx.try_recv().is_err(),
            "SMTP must not open a TCP connection when batch preflight rejects email 2"
        );
        server.abort();
    }
}
