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

use async_trait::async_trait;
use lettre::{
    transport::smtp::authentication::Credentials, AsyncSmtpTransport, AsyncTransport,
    Tokio1Executor,
};

use crate::email::PreparedEmail;
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

use super::lettre_mime::build_message;

/// SMTP email provider.
#[must_use = "SmtpMailer values should be delivered with or stored for later use"]
pub struct SmtpMailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
}

impl SmtpMailer {
    /// Create a new SMTP mailer builder with TLS (STARTTLS on port 587).
    #[allow(clippy::new_ret_no_self)]
    pub fn new(host: &str, port: u16) -> SmtpBuilder {
        SmtpBuilder {
            host: host.to_string(),
            port,
            credentials: None,
            tls: TlsMode::StartTls,
        }
    }

    /// Create a new SMTP mailer for localhost (no TLS, no auth).
    pub fn localhost() -> Self {
        let transport = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous("localhost")
            .port(25)
            .build();

        Self { transport }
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

        let response = self.transport.send(message).await?;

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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TlsMode {
    /// No TLS (dangerous, only for localhost)
    None,
    /// STARTTLS - upgrade to TLS after connecting (port 587)
    StartTls,
    /// Implicit TLS - connect with TLS from start (port 465)
    Tls,
}

/// Builder for SmtpMailer.
#[must_use = "SmtpBuilder configuration methods return a modified builder; chain or assign the returned value"]
pub struct SmtpBuilder {
    host: String,
    port: u16,
    credentials: Option<Credentials>,
    tls: TlsMode,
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

    /// Build the SmtpMailer.
    ///
    /// This is fallible for TLS modes because lettre may reject TLS transport
    /// parameters while constructing the transport. Requested TLS modes are
    /// never silently downgraded; use [`SmtpBuilder::no_tls`] for explicit
    /// plaintext SMTP.
    pub fn build(self) -> Result<SmtpMailer, MailError> {
        let transport = match self.tls {
            TlsMode::None => {
                let mut t = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&self.host)
                    .port(self.port);
                if let Some(creds) = self.credentials {
                    t = t.credentials(creds);
                }
                t.build()
            }
            TlsMode::StartTls => {
                let mut t = AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&self.host)?
                    .port(self.port);
                if let Some(creds) = self.credentials {
                    t = t.credentials(creds);
                }
                t.build()
            }
            TlsMode::Tls => {
                let mut t =
                    AsyncSmtpTransport::<Tokio1Executor>::relay(&self.host)?.port(self.port);
                if let Some(creds) = self.credentials {
                    t = t.credentials(creds);
                }
                t.build()
            }
        };

        Ok(SmtpMailer { transport })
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
}
