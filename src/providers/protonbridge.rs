//! Proton Bridge provider for sending emails through a local Proton Mail Bridge.
//!
//! This is a thin wrapper around the SMTP adapter, pre-configured to connect to
//! a locally running [Proton Bridge](https://proton.me/mail/bridge) instance.
//!
//! # How It Works
//!
//! Proton Bridge is a desktop application that runs a local SMTP/IMAP server,
//! acting as a bridge between standard email clients and Proton Mail's encrypted
//! infrastructure:
//!
//! ```text
//! Your App → localhost:1025 → Proton Bridge → Proton Mail servers
//! ```
//!
//! The Bridge handles:
//! - Authentication with Proton's servers
//! - PGP encryption (Proton's end-to-end encryption)
//! - Queuing and delivery to Proton Mail
//!
//! # Prerequisites
//!
//! 1. Install [Proton Bridge](https://proton.me/mail/bridge)
//! 2. Log in to your Proton Mail account in the Bridge app
//! 3. Get the SMTP credentials from Bridge (username/password)
//! 4. Keep Bridge running while sending emails
//!
//! # Example
//!
//! ```rust
//! # fn main() -> Result<(), missive::MailError> {
//! use missive::providers::ProtonBridgeMailer;
//!
//! // Using Bridge credentials from the desktop app
//! let mailer = ProtonBridgeMailer::new("your-bridge-username", "your-bridge-password")
//!     .build()?;
//!
//! // Custom port (default is 1025)
//! let custom_mailer = ProtonBridgeMailer::new("username", "password")
//!     .port(1026)
//!     .build()?;
//! # let _ = (mailer, custom_mailer);
//! # Ok(())
//! # }
//! ```
//!
//! # Environment Variables
//!
//! ```bash
//! EMAIL_PROVIDER=protonbridge
//! PROTONBRIDGE_USERNAME=your-bridge-username
//! PROTONBRIDGE_PASSWORD=your-bridge-password
//! PROTONBRIDGE_PORT=1025  # optional, defaults to 1025
//! PROTONBRIDGE_HOST=127.0.0.1  # optional, defaults to 127.0.0.1
//! ```
//!
//! # Security Notes
//!
//! - No TLS is used for the localhost connection (the Bridge handles encryption)
//! - The Bridge credentials are separate from your Proton Mail password
//! - Keep the Bridge running for emails to be delivered

use async_trait::async_trait;

use crate::email::PreparedEmail;
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};
use crate::providers::SmtpMailer;

use super::lettre_mime::{BccHeader, validate_message};

/// Proton Bridge email provider.
///
/// A thin wrapper around [`SmtpMailer`] pre-configured for Proton Bridge's
/// local SMTP server (default: `127.0.0.1:1025`, no TLS).
///
/// See [Proton Bridge](https://proton.me/mail/bridge) for setup instructions.
#[must_use = "ProtonBridgeMailer values should be delivered with or stored for later use"]
pub struct ProtonBridgeMailer {
    inner: SmtpMailer,
}

impl std::fmt::Debug for ProtonBridgeMailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProtonBridgeMailer")
            .field("inner", &self.inner)
            .finish()
    }
}

impl ProtonBridgeMailer {
    /// Create a new Proton Bridge mailer with the given credentials.
    ///
    /// The credentials are provided by the Proton Bridge desktop app after
    /// logging in with your Proton Mail account.
    ///
    /// Uses default host `127.0.0.1` and port `1025`.
    #[expect(
        clippy::new_ret_no_self,
        reason = "ProtonBridgeMailer::new returns ProtonBridgeBuilder as part of the public builder API"
    )]
    pub fn new(username: &str, password: &str) -> ProtonBridgeBuilder {
        ProtonBridgeBuilder {
            host: "127.0.0.1".to_string(),
            port: 1025,
            username: username.to_string(),
            password: password.to_string(),
        }
    }
}

/// Builder for ProtonBridgeMailer.
#[must_use = "ProtonBridgeBuilder configuration methods return a modified builder; chain or assign the returned value"]
pub struct ProtonBridgeBuilder {
    host: String,
    port: u16,
    username: String,
    password: String,
}

impl std::fmt::Debug for ProtonBridgeBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProtonBridgeBuilder")
            .field("host", &super::REDACTED)
            .field("port", &self.port)
            .field("username", &super::REDACTED)
            .field("password", &super::REDACTED)
            .finish()
    }
}

impl ProtonBridgeBuilder {
    /// Set the Bridge host (default: `127.0.0.1`).
    ///
    /// Only change this if Bridge is running on a different machine.
    pub fn host(mut self, host: &str) -> Self {
        self.host = host.to_string();
        self
    }

    /// Set the Bridge SMTP port (default: `1025`).
    pub fn port(mut self, port: u16) -> Self {
        self.port = port;
        self
    }

    /// Build the ProtonBridgeMailer.
    pub fn build(self) -> Result<ProtonBridgeMailer, MailError> {
        let inner = SmtpMailer::new(&self.host, self.port)
            .no_tls()
            .credentials(&self.username, &self.password)
            .build()?;

        Ok(ProtonBridgeMailer { inner })
    }
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for ProtonBridgeMailer {
    fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
        PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
        for email in emails {
            validate_message(email.as_email(), BccHeader::Strip)?;
        }
        Ok(())
    }

    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        self.inner.deliver_prepared(email).await
    }

    async fn deliver_many_prepared(
        &self,
        emails: &[PreparedEmail],
    ) -> Result<Vec<DeliveryResult>, MailError> {
        self.validate_batch(emails)?;
        self.inner.deliver_many_prepared(emails).await
    }

    fn provider_name(&self) -> &'static str {
        "protonbridge"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Email;

    #[test]
    fn validate_batch_rejects_duplicate_headers() {
        let mailer = ProtonBridgeMailer::new("user", "pass").build().unwrap();
        let valid = PreparedEmail::new(
            Email::new()
                .from("sender@example.com")
                .to("recipient@example.com")
                .subject("Valid"),
        )
        .unwrap();
        let duplicate = PreparedEmail::new(
            Email::new()
                .from("sender@example.com")
                .to("recipient@example.com")
                .subject("Duplicate")
                .header("X-Tag", "one")
                .header("x-tag", "two"),
        )
        .unwrap();

        let err = mailer
            .validate_batch(&[valid, duplicate])
            .expect_err("duplicate header must fail batch validation");
        assert!(matches!(err, MailError::UnsupportedFeature(_)));
    }

    #[test]
    fn validate_batch_rejects_unrewritable_raw_recipient_duplicate_on_email_2() {
        let mailer = ProtonBridgeMailer::new("user", "pass").build().unwrap();
        let valid = PreparedEmail::new(
            Email::new()
                .from("sender@example.com")
                .to("recipient@example.com")
                .subject("Valid"),
        )
        .unwrap();
        let bad_cc = PreparedEmail::new(
            Email::new()
                .from("sender@example.com")
                .to("alice@example.com")
                .header("Cc", "alice@example.com,\u{00a0}Bob <bob@example.com>")
                .subject("Unrewritable raw Cc"),
        )
        .unwrap();

        let err = mailer.validate_batch(&[valid, bad_cc]).expect_err(
            "un-rewritable raw recipient duplicate on email 2 must fail batch preflight",
        );
        assert!(matches!(
            err,
            MailError::BuildError(ref msg) if msg == "Cannot safely deduplicate raw recipient header"
        ));
    }
}
