//! Logger mailer that only logs emails.
//!
//! Useful for staging environments or when you want to see what would be sent
//! without actually sending or storing emails.

use async_trait::async_trait;

use crate::email::PreparedEmail;
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

/// Detail level emitted by [`LoggerMailer`].
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum LoggerVerbosity {
    /// Log only the message ID, recipient email addresses, and subject.
    #[default]
    Brief,
    /// Log full envelope metadata at info level and message bodies at debug level.
    Full,
}

/// Logger mailer that emits tracing events for emails.
#[derive(Debug)]
#[must_use = "LoggerMailer configuration methods return a modified mailer; chain or assign the returned value"]
pub struct LoggerMailer {
    verbosity: LoggerVerbosity,
}

impl LoggerMailer {
    /// Create a logger mailer with brief output (just recipients and subject).
    pub fn new() -> Self {
        Self {
            verbosity: LoggerVerbosity::Brief,
        }
    }

    /// Create a logger mailer with full email details.
    pub fn full() -> Self {
        Self {
            verbosity: LoggerVerbosity::Full,
        }
    }

    /// Set the logging verbosity level.
    pub fn verbosity(mut self, verbosity: LoggerVerbosity) -> Self {
        self.verbosity = verbosity;
        self
    }
}

impl Default for LoggerMailer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for LoggerMailer {
    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let message_id = uuid::Uuid::new_v4().to_string();

        match self.verbosity {
            LoggerVerbosity::Full => {
                // Log full email details
                tracing::info!(
                    message_id = %message_id,
                    from = ?email.from_address().map(|a| a.formatted()),
                    to = ?email.to_addresses().iter().map(|a| a.formatted()).collect::<Vec<_>>(),
                    cc = ?email.cc_addresses().iter().map(|a| a.formatted()).collect::<Vec<_>>(),
                    bcc = ?email.bcc_addresses().iter().map(|a| a.formatted()).collect::<Vec<_>>(),
                    subject = %email.subject_line(),
                    has_html = email.html_body_content().is_some(),
                    has_text = email.text_body_content().is_some(),
                    attachments = email.attachments().len(),
                    "Email logged (full)"
                );

                // Also log bodies at debug level
                if let Some(text) = email.text_body_content() {
                    tracing::debug!(body = %text, "Text body");
                }
                if let Some(html) = email.html_body_content() {
                    tracing::debug!(body = %html, "HTML body");
                }
            }
            LoggerVerbosity::Brief => {
                // Brief log - just recipients
                tracing::info!(
                    message_id = %message_id,
                    to = ?email.to_addresses().iter().map(|a| a.email()).collect::<Vec<_>>(),
                    subject = %email.subject_line(),
                    "Email logged"
                );
            }
        }

        Ok(DeliveryResult::new(message_id))
    }

    fn provider_name(&self) -> &'static str {
        "logger"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Address, Email};

    #[tokio::test]
    async fn test_logger_brief() {
        let mailer = LoggerMailer::new();

        let email = Email::new()
            .from(Address::new("sender@example.com"))
            .to(Address::new("recipient@example.com"))
            .subject("Test Subject")
            .text_body("Hello, World!");

        let result = mailer.deliver(&email).await;
        assert!(result.is_ok());

        let delivery = result.unwrap();
        assert!(!delivery.message_id.is_empty());
    }

    #[tokio::test]
    async fn test_logger_full() {
        let mailer = LoggerMailer::full();

        let email = Email::new()
            .from(Address::with_name("Alice", "alice@example.com"))
            .to(Address::new("bob@example.com"))
            .cc(Address::new("charlie@example.com"))
            .subject("Test Subject")
            .text_body("Plain text")
            .html_body("<p>HTML</p>");

        let result = mailer.deliver(&email).await;
        assert!(result.is_ok());

        let delivery = result.unwrap();
        assert!(!delivery.message_id.is_empty());
    }

    #[test]
    fn test_logger_builder() {
        let mailer = LoggerMailer::new().verbosity(LoggerVerbosity::Full);
        assert_eq!(mailer.verbosity, LoggerVerbosity::Full);

        let mailer = LoggerMailer::full().verbosity(LoggerVerbosity::Brief);
        assert_eq!(mailer.verbosity, LoggerVerbosity::Brief);
    }

    #[test]
    fn test_provider_name() {
        let mailer = LoggerMailer::new();
        assert_eq!(mailer.provider_name(), "logger");
    }

    #[test]
    fn test_default() {
        let mailer = LoggerMailer::default();
        assert_eq!(mailer.verbosity, LoggerVerbosity::Brief);
        assert_eq!(LoggerVerbosity::default(), LoggerVerbosity::Brief);
    }
}
