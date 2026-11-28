//! # Missive
//!
//! Compose, deliver, and test emails in Rust. Plug and play.
#![warn(clippy::return_self_not_must_use)]
//!
//! ## Quick Start
//!
//! Create a client and pass it through your application state:
//! ```rust,ignore
//! use missive::{Email, EmailClient};
//! use missive::providers::ResendMailer;
//!
//! let mailer = ResendMailer::new(std::env::var("RESEND_API_KEY")?);
//! let client = EmailClient::new(mailer)
//!     .with_default_from("noreply@example.com");
//!
//! let email = Email::new()
//!     .to("user@example.com")
//!     .subject("Welcome!")
//!     .text_body("Hello");
//!
//! client.deliver(email).await?;
//! ```
//!
//! The legacy `deliver(&email)` global facade remains available for small apps
//! and compatibility, but `EmailClient` is the primary API.
//! For explicit environment loading, use `EmailClient::from_env()`.
//!
//! ## Multiple Clients
//!
//! ```rust,ignore
//! use missive::{Email, EmailClient};
//! use missive::providers::ResendMailer;
//!
//! let transactional = EmailClient::new(ResendMailer::new("transactional_key"))
//!     .with_default_from("receipts@example.com");
//! let marketing = EmailClient::new(ResendMailer::new("marketing_key"))
//!     .with_default_from("news@example.com");
//!
//! transactional.deliver(receipt_email).await?;
//! marketing.deliver(newsletter_email).await?;
//! ```
//!
//! ## Environment Variables
//!
//! | Variable | Description |
//! |----------|-------------|
//! | `EMAIL_PROVIDER` | `smtp`, `resend`, `unsent`, `postmark`, `sendgrid`, `brevo`, `mailgun`, `amazon_ses`, `mailtrap`, `mailjet`, `socketlabs`, `gmail`, `protonbridge`, `jmap`, `logger`, `logger_full` |
//! | `EMAIL_FROM` | Default sender email |
//! | `EMAIL_FROM_NAME` | Default sender name |
//! | `SMTP_HOST` | SMTP server host |
//! | `SMTP_PORT` | SMTP server port (default: 587) |
//! | `SMTP_USERNAME` | SMTP username |
//! | `SMTP_PASSWORD` | SMTP password |
//! | `SMTP_TLS` | SMTP TLS mode: `starttls` (default), `tls`, or `none` |
//! | `RESEND_API_KEY` | Resend API key |
//! | `UNSENT_API_KEY` | Unsent API key |
//! | `POSTMARK_API_KEY` | Postmark API key |
//! | `SENDGRID_API_KEY` | SendGrid API key |
//! | `BREVO_API_KEY` | Brevo API key |
//! | `MAILGUN_API_KEY` | Mailgun API key |
//! | `MAILGUN_DOMAIN` | Mailgun sending domain |
//! | `AWS_REGION` | AWS region for SES |
//! | `AWS_ACCESS_KEY_ID` | AWS access key |
//! | `AWS_SECRET_ACCESS_KEY` | AWS secret key |
//! | `MAILTRAP_API_KEY` | Mailtrap API key |
//! | `MAILTRAP_SANDBOX_INBOX_ID` | Mailtrap sandbox inbox ID (optional) |
//! | `MAILJET_API_KEY` | Mailjet API key |
//! | `MAILJET_SECRET_KEY` | Mailjet secret key |
//! | `SOCKETLABS_SERVER_ID` | SocketLabs server ID |
//! | `SOCKETLABS_API_KEY` | SocketLabs API key |
//! | `GMAIL_ACCESS_TOKEN` | Gmail OAuth2 access token |
//! | `PROTONBRIDGE_USERNAME` | Proton Bridge SMTP username |
//! | `PROTONBRIDGE_PASSWORD` | Proton Bridge SMTP password |
//! | `PROTONBRIDGE_HOST` | Proton Bridge host (default: 127.0.0.1) |
//! | `PROTONBRIDGE_PORT` | Proton Bridge port (default: 1025) |
//! | `JMAP_URL` | JMAP server URL |
//! | `JMAP_USERNAME` | JMAP username (for basic auth) |
//! | `JMAP_PASSWORD` | JMAP password (for basic auth) |
//! | `JMAP_BEARER_TOKEN` | JMAP bearer token (for OAuth2) |
//!
//! ## Feature Flags
//!
//! - `smtp` - SMTP provider via lettre
//! - `resend` - Resend API provider
//! - `unsent` - Unsent API provider
//! - `postmark` - Postmark API provider
//! - `sendgrid` - SendGrid API provider
//! - `brevo` - Brevo API provider (formerly Sendinblue)
//! - `mailgun` - Mailgun API provider
//! - `amazon_ses` - Amazon SES API provider
//! - `mailtrap` - Mailtrap API provider (testing/staging)
//! - `mailjet` - Mailjet API provider
//! - `socketlabs` - SocketLabs Injection API provider
//! - `gmail` - Gmail API provider (OAuth2)
//! - `protonbridge` - Proton Bridge provider (local SMTP)
//! - `jmap` - JMAP protocol provider (Stalwart, Fastmail, etc.)
//! - `local` - LocalMailer for development and testing
//! - `preview` - Mailbox preview web UI
//! - `metrics` - Prometheus-style metrics (counters/histograms)
//! - `dev` - Enables local and preview
//!
//! ## Metrics
//!
//! Enable `features = ["metrics"]` to emit Prometheus-style metrics:
//!
//! | Metric | Type | Labels | Description |
//! |--------|------|--------|-------------|
//! | `missive_emails_total` | Counter | provider, status | Total emails sent |
//! | `missive_delivery_duration_seconds` | Histogram | provider | Delivery duration |
//! | `missive_batch_total` | Counter | provider, status | Total batch operations |
//! | `missive_batch_size` | Histogram | provider | Emails per batch |
//!
//! Install a recorder (e.g., `metrics-exporter-prometheus`) in your app to collect them.

#[cfg(all(
    target_family = "wasm",
    target_os = "unknown",
    any(
        feature = "smtp",
        feature = "gmail",
        feature = "protonbridge",
        feature = "mailgun",
        feature = "preview"
    )
))]
compile_error!(
    "missive features smtp, gmail, protonbridge, mailgun, and preview are native-only on wasm32-unknown-unknown. Use HTTP JSON providers such as resend, postmark, sendgrid, brevo, amazon_ses, mailtrap, mailjet, socketlabs, or jmap."
);

/// The version of the missive crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

mod address;
mod attachment;
mod client;
mod config;
mod email;
mod error;
pub mod interceptor;
mod mailer;

pub mod providers;

#[cfg(feature = "local")]
mod storage;

#[cfg(feature = "local")]
pub mod testing;

#[cfg(all(
    feature = "preview",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
pub mod preview;

#[cfg(feature = "templates")]
mod template;
#[cfg(feature = "templates")]
pub use template::{EmailTemplate, EmailTemplateExt};

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
use std::cell::RefCell;
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
use std::env;
use std::sync::Arc;

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
use parking_lot::RwLock;

// Re-exports
pub use address::{Address, ToAddress};
pub use attachment::{Attachment, AttachmentType};
pub use client::EmailClient;
#[cfg(feature = "amazon_ses")]
pub use config::AmazonSesConfig;
#[cfg(all(
    feature = "mailgun",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
pub use config::MailgunConfig;
#[cfg(feature = "mailjet")]
pub use config::MailjetConfig;
#[cfg(feature = "mailtrap")]
pub use config::MailtrapConfig;
#[cfg(all(
    feature = "protonbridge",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
pub use config::ProtonBridgeConfig;
#[cfg(feature = "resend")]
pub use config::ResendConfig;
#[cfg(all(
    feature = "smtp",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
pub use config::SmtpConfig;
#[cfg(feature = "socketlabs")]
pub use config::SocketLabsConfig;
pub use config::{ApiKeyConfig, MailerConfig};
#[cfg(feature = "jmap")]
pub use config::{JmapAuthKind, JmapConfig};
pub use email::{Email, PrepareContext, PreparedEmail};
pub use error::MailError;
pub use interceptor::{Interceptor, InterceptorExt, WithInterceptor};
pub use mailer::{DeliveryResult, Mailer};
pub use providers::LoggerVerbosity;

#[cfg(feature = "local")]
pub use storage::{MemoryStorage, Storage, StoredEmail};

// ============================================================================
// Global Mailer Configuration
// ============================================================================

/// Global mailer - swappable for testing.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
static MAILER: RwLock<Option<Arc<dyn Mailer>>> = RwLock::new(None);

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
thread_local! {
    static MAILER: RefCell<Option<Arc<dyn Mailer>>> = RefCell::new(None);
}

/// Get the default from address from environment.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
pub fn default_from() -> Option<Address> {
    let mut get = |key: &str| env::var(key).ok();
    config::default_from_with(&mut get)
}

/// Get the default from address from environment.
///
/// `wasm32-unknown-unknown` has no process environment. Use
/// [`EmailClient::with_default_from`] or [`EmailClient::from_env_with`] to pass
/// values from JavaScript or worker bindings explicitly.
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
pub fn default_from() -> Option<Address> {
    None
}

/// Create mailer from explicit environment configuration.
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn create_mailer_from_env() -> Result<Arc<dyn Mailer>, MailError> {
    MailerConfig::from_env()?.into_mailer()
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
fn create_mailer_from_env() -> Result<Arc<dyn Mailer>, MailError> {
    Err(MailError::UnsupportedFeature(
        "global environment auto-configuration is not supported on wasm32-unknown-unknown; use EmailClient::new, EmailClient::from_env_with, or configure_arc".into(),
    ))
}

/// Get or initialize the global mailer.
fn get_mailer() -> Result<Arc<dyn Mailer>, MailError> {
    if let Some(mailer) = configured_mailer() {
        return Ok(mailer);
    }

    let mailer = create_mailer_from_env()?;
    Ok(configure_if_missing(mailer))
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn configured_mailer() -> Option<Arc<dyn Mailer>> {
    let guard = MAILER.read();
    guard.as_ref().cloned()
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
fn configured_mailer() -> Option<Arc<dyn Mailer>> {
    MAILER.with(|slot| slot.borrow().as_ref().cloned())
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn configure_if_missing(mailer: Arc<dyn Mailer>) -> Arc<dyn Mailer> {
    let mut guard = MAILER.write();
    if guard.is_none() {
        *guard = Some(Arc::clone(&mailer));
    }

    guard.as_ref().map_or(mailer, Arc::clone)
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
fn configure_if_missing(mailer: Arc<dyn Mailer>) -> Arc<dyn Mailer> {
    MAILER.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Some(Arc::clone(&mailer));
        }
        slot.as_ref().map_or(mailer, Arc::clone)
    })
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn replace_configured_mailer(mailer: Arc<dyn Mailer>) -> Option<Arc<dyn Mailer>> {
    let mut guard = MAILER.write();
    guard.replace(mailer)
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
fn replace_configured_mailer(mailer: Arc<dyn Mailer>) -> Option<Arc<dyn Mailer>> {
    MAILER.with(|slot| slot.borrow_mut().replace(mailer))
}

fn set_configured_mailer(mailer: Arc<dyn Mailer>) {
    let replacement = mailer.provider_name();
    if let Some(previous) = replace_configured_mailer(mailer) {
        tracing::warn!(
            previous = previous.provider_name(),
            replacement = replacement,
            "replacing already-configured global mailer"
        );
    }
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn try_install_configured_mailer(mailer: Arc<dyn Mailer>) -> Result<(), Arc<dyn Mailer>> {
    let mut guard = MAILER.write();
    if let Some(existing) = guard.as_ref() {
        return Err(Arc::clone(existing));
    }
    *guard = Some(mailer);
    Ok(())
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
fn try_install_configured_mailer(mailer: Arc<dyn Mailer>) -> Result<(), Arc<dyn Mailer>> {
    MAILER.with(|slot| {
        let mut slot = slot.borrow_mut();
        if let Some(existing) = slot.as_ref() {
            return Err(Arc::clone(existing));
        }
        *slot = Some(mailer);
        Ok(())
    })
}

fn try_set_configured_mailer(mailer: Arc<dyn Mailer>) -> Result<(), MailError> {
    if let Err(existing) = try_install_configured_mailer(mailer) {
        return Err(MailError::Configuration(format!(
            "global mailer is already configured (provider: '{}'); call reset() first or use EmailClient for independent instances",
            existing.provider_name()
        )));
    }
    Ok(())
}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
fn clear_configured_mailer() {
    let mut guard = MAILER.write();
    *guard = None;
}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
fn clear_configured_mailer() {
    MAILER.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

/// Check if email is configured (env vars are set and feature is enabled).
///
/// Returns `true` only if both:
/// 1. The required environment variables for the provider are set
/// 2. The corresponding feature flag is enabled
///
/// Supports auto-detection: if `EMAIL_PROVIDER` is not set, checks for
/// available API keys and enabled features.
///
/// Logs a warning if the provider is specified but the feature flag is not enabled.
pub fn is_configured() -> bool {
    MailerConfig::from_env().is_ok()
}

/// Initialize the mailer from environment variables.
///
/// Call this at startup if you need early initialization (e.g., for preview UI).
/// Returns Ok if successful, Err if configuration is invalid.
///
/// ```rust,ignore
/// // In main.rs
/// missive::init().ok(); // Ignore error if email not configured
/// ```
pub fn init() -> Result<(), MailError> {
    if !is_configured() {
        return Err(MailError::NotConfigured);
    }
    let _ = get_mailer()?;
    Ok(())
}

/// Deliver an email using the global mailer.
///
/// Auto-configures from environment variables on first call.
/// Validates required fields (`from`, `to`) before sending.
/// Adds default `from` address from `EMAIL_FROM` if not set on email.
///
/// ```rust,ignore
/// use missive::{Email, deliver};
///
/// let email = Email::new()
///     .to("user@example.com")
///     .subject("Hello!")
///     .text_body("Hi there");
///
/// deliver(&email).await?;
/// ```
pub async fn deliver(email: &Email) -> Result<DeliveryResult, MailError> {
    let mailer = get_mailer()?;
    EmailClient::new(mailer)
        .with_optional_default_from(default_from())
        .deliver(email.clone())
        .await
}

/// Deliver an email using a specific mailer (per-call override).
///
/// Useful for testing or sending via a different provider.
///
/// ```rust,ignore
/// use missive::{Email, deliver_with};
/// use missive::providers::ResendMailer;
///
/// let mailer = ResendMailer::new("different_api_key");
/// let email = Email::new()
///     .to("user@example.com")
///     .subject("Hello!");
///
/// deliver_with(&email, &mailer).await?;
/// ```
pub async fn deliver_with<M: Mailer>(
    email: &Email,
    mailer: &M,
) -> Result<DeliveryResult, MailError> {
    EmailClient::new(mailer)
        .with_optional_default_from(default_from())
        .deliver(email.clone())
        .await
}

/// Deliver multiple emails using the global mailer.
pub async fn deliver_many(emails: &[Email]) -> Result<Vec<DeliveryResult>, MailError> {
    let mailer = get_mailer()?;
    EmailClient::new(mailer)
        .with_optional_default_from(default_from())
        .deliver_many(emails.to_vec())
        .await
}

// ============================================================================
// Manual Configuration (for testing or custom setups)
// ============================================================================

/// Manually configure the global mailer.
///
/// Sets a single global mailer used by `deliver()`.
/// Replacing an already-configured global mailer emits a `tracing::warn!`
/// event naming both the previous and replacement providers. Prefer
/// [`try_configure`] to fail instead of overwriting, or [`EmailClient`] for
/// independent mailer instances.
///
/// ```rust,ignore
/// use missive::{configure, providers::LocalMailer};
///
/// configure(LocalMailer::new());
/// ```
pub fn configure<M: Mailer + 'static>(mailer: M) {
    set_configured_mailer(Arc::new(mailer));
}

/// Configure with an Arc'd mailer.
///
/// Replacing an already-configured global mailer emits a `tracing::warn!`
/// event naming both the previous and replacement providers. Prefer
/// [`try_configure_arc`] to fail instead of overwriting.
pub fn configure_arc(mailer: Arc<dyn Mailer>) {
    set_configured_mailer(mailer);
}

/// Configure the global mailer only if none is currently configured.
///
/// Returns [`MailError::Configuration`] without modifying the existing global
/// mailer if one is already set. Call [`reset`] first to intentionally replace
/// it, or use [`EmailClient`] for independent instances.
pub fn try_configure<M: Mailer + 'static>(mailer: M) -> Result<(), MailError> {
    try_configure_arc(Arc::new(mailer))
}

/// Configure the global mailer with an `Arc<dyn Mailer>` only if none is currently configured.
///
/// Returns [`MailError::Configuration`] without modifying the existing global
/// mailer if one is already set.
pub fn try_configure_arc(mailer: Arc<dyn Mailer>) -> Result<(), MailError> {
    try_set_configured_mailer(mailer)
}

/// Reset the global mailer (useful for tests).
///
/// After calling this, the next `deliver()` will re-initialize from env vars.
pub fn reset() {
    clear_configured_mailer();
}

/// Get a reference to the configured mailer (if initialized).
pub fn mailer() -> Option<Arc<dyn Mailer>> {
    configured_mailer()
}

/// Prelude module for convenient imports.
pub mod prelude {
    pub use crate::Address;
    pub use crate::Attachment;
    pub use crate::DeliveryResult;
    pub use crate::Email;
    pub use crate::EmailClient;
    pub use crate::MailError;
    pub use crate::Mailer;
    pub use crate::PreparedEmail;
    pub use crate::ToAddress;
    pub use crate::{default_from, deliver, deliver_many, deliver_with, is_configured};

    #[cfg(feature = "local")]
    pub use crate::Storage;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_from_with_ignores_empty_values() {
        let empty_from = config::default_from_with(&mut |key| match key {
            "EMAIL_FROM" => Some(String::new()),
            "EMAIL_FROM_NAME" => Some("Sender".to_string()),
            _ => None,
        });
        assert_eq!(empty_from, None);

        let empty_name = config::default_from_with(&mut |key| match key {
            "EMAIL_FROM" => Some("noreply@example.com".to_string()),
            "EMAIL_FROM_NAME" => Some(String::new()),
            _ => None,
        });
        assert_eq!(empty_name, Some(Address::new("noreply@example.com")));

        let both = config::default_from_with(&mut |key| match key {
            "EMAIL_FROM" => Some("noreply@example.com".to_string()),
            "EMAIL_FROM_NAME" => Some("Missive".to_string()),
            _ => None,
        });
        assert_eq!(
            both,
            Some(Address::with_name("Missive", "noreply@example.com"))
        );
    }

    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    #[test]
    fn default_from_ignores_empty_env_vars() {
        use std::sync::Mutex;

        static ENV_LOCK: Mutex<()> = Mutex::new(());
        let _lock = ENV_LOCK.lock().unwrap();

        struct EnvRestore {
            from: Option<String>,
            name: Option<String>,
        }

        impl Drop for EnvRestore {
            fn drop(&mut self) {
                match &self.from {
                    Some(v) => env::set_var("EMAIL_FROM", v),
                    None => env::remove_var("EMAIL_FROM"),
                }
                match &self.name {
                    Some(v) => env::set_var("EMAIL_FROM_NAME", v),
                    None => env::remove_var("EMAIL_FROM_NAME"),
                }
            }
        }

        let _restore = EnvRestore {
            from: env::var("EMAIL_FROM").ok(),
            name: env::var("EMAIL_FROM_NAME").ok(),
        };

        env::set_var("EMAIL_FROM", "");
        env::set_var("EMAIL_FROM_NAME", "Ignored");
        assert_eq!(default_from(), None);

        env::set_var("EMAIL_FROM", "noreply@example.com");
        env::set_var("EMAIL_FROM_NAME", "");
        assert_eq!(default_from(), Some(Address::new("noreply@example.com")));

        env::set_var("EMAIL_FROM_NAME", "Missive");
        assert_eq!(
            default_from(),
            Some(Address::with_name("Missive", "noreply@example.com"))
        );
    }

    #[test]
    fn try_configure_and_configure_manage_global_mailer_lifecycle() {
        use std::sync::Mutex;

        use async_trait::async_trait;

        static GLOBAL_LOCK: Mutex<()> = Mutex::new(());
        let _lock = GLOBAL_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        struct NamedMailer(&'static str);

        #[cfg_attr(
            all(target_family = "wasm", target_os = "unknown"),
            async_trait(?Send)
        )]
        #[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
        impl Mailer for NamedMailer {
            async fn deliver_prepared(
                &self,
                email: &PreparedEmail,
            ) -> Result<DeliveryResult, MailError> {
                email.ensure_provider(self.provider_name())?;
                Ok(DeliveryResult::new(self.0))
            }

            fn provider_name(&self) -> &'static str {
                self.0
            }
        }

        struct ResetGuard;
        impl Drop for ResetGuard {
            fn drop(&mut self) {
                reset();
            }
        }

        reset();
        let _guard = ResetGuard;

        assert!(mailer().is_none());

        // Succeeds when unset
        try_configure(NamedMailer("first")).unwrap();
        assert_eq!(mailer().unwrap().provider_name(), "first");

        // Fails when already set and leaves the existing mailer untouched
        let err = try_configure(NamedMailer("second")).unwrap_err();
        assert!(matches!(err, MailError::Configuration(ref msg) if msg.contains("first")));
        assert_eq!(mailer().unwrap().provider_name(), "first");

        let arc_err = try_configure_arc(Arc::new(NamedMailer("third"))).unwrap_err();
        assert!(matches!(arc_err, MailError::Configuration(ref msg) if msg.contains("first")));
        assert_eq!(mailer().unwrap().provider_name(), "first");

        // configure replaces cleanly
        configure(NamedMailer("replaced"));
        assert_eq!(mailer().unwrap().provider_name(), "replaced");

        configure_arc(Arc::new(NamedMailer("replaced_arc")));
        assert_eq!(mailer().unwrap().provider_name(), "replaced_arc");

        // After reset(), try_configure succeeds again
        reset();
        assert!(mailer().is_none());
        try_configure_arc(Arc::new(NamedMailer("after_reset"))).unwrap();
        assert_eq!(mailer().unwrap().provider_name(), "after_reset");

        // A custom Mailer whose provider_name() calls missive::mailer() must
        // neither deadlock on native nor panic on wasm when try_configure
        // rejects or configure overwrites it.
        struct ReentrantProviderNameMailer(&'static str);

        #[cfg_attr(
            all(target_family = "wasm", target_os = "unknown"),
            async_trait(?Send)
        )]
        #[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
        impl Mailer for ReentrantProviderNameMailer {
            async fn deliver_prepared(
                &self,
                email: &PreparedEmail,
            ) -> Result<DeliveryResult, MailError> {
                email.ensure_provider(self.provider_name())?;
                Ok(DeliveryResult::new(self.0))
            }

            fn provider_name(&self) -> &'static str {
                let _ = mailer();
                self.0
            }
        }

        reset();
        try_configure(ReentrantProviderNameMailer("reentrant_first")).unwrap();
        let reentrant_err =
            try_configure(ReentrantProviderNameMailer("reentrant_second")).unwrap_err();
        assert!(
            matches!(reentrant_err, MailError::Configuration(ref msg) if msg.contains("reentrant_first"))
        );
        configure(ReentrantProviderNameMailer("reentrant_replaced"));
        assert_eq!(mailer().unwrap().provider_name(), "reentrant_replaced");
    }

    #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
    #[test]
    fn public_types_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}

        assert_send_sync::<Address>();
        assert_send_sync::<Attachment>();
        assert_send_sync::<AttachmentType>();
        assert_send_sync::<Email>();
        assert_send_sync::<PrepareContext>();
        assert_send_sync::<PreparedEmail>();
        assert_send_sync::<MailError>();
        assert_send_sync::<DeliveryResult>();
        assert_send_sync::<MailerConfig>();
        assert_send_sync::<ApiKeyConfig>();
        assert_send_sync::<providers::LoggerMailer>();
        assert_send_sync::<LoggerVerbosity>();
        assert_send_sync::<EmailClient<providers::LoggerMailer>>();
        assert_send_sync::<EmailClient<Arc<dyn Mailer>>>();
        assert_send_sync::<
            WithInterceptor<providers::LoggerMailer, fn(Email) -> Result<Email, MailError>>,
        >();

        #[cfg(feature = "smtp")]
        {
            assert_send_sync::<providers::SmtpMailer>();
            assert_send_sync::<providers::TlsMode>();
            assert_send_sync::<SmtpConfig>();
        }
        #[cfg(feature = "resend")]
        {
            assert_send_sync::<providers::ResendMailer>();
            assert_send_sync::<ResendConfig>();
        }
        #[cfg(feature = "unsent")]
        assert_send_sync::<providers::UnsentMailer>();
        #[cfg(feature = "postmark")]
        assert_send_sync::<providers::PostmarkMailer>();
        #[cfg(feature = "sendgrid")]
        {
            assert_send_sync::<providers::SendGridMailer>();
            assert_send_sync::<providers::SendGridCompression>();
        }
        #[cfg(feature = "brevo")]
        assert_send_sync::<providers::BrevoMailer>();
        #[cfg(feature = "mailgun")]
        {
            assert_send_sync::<providers::MailgunMailer>();
            assert_send_sync::<MailgunConfig>();
        }
        #[cfg(feature = "amazon_ses")]
        {
            assert_send_sync::<providers::AmazonSesMailer>();
            assert_send_sync::<AmazonSesConfig>();
        }
        #[cfg(feature = "mailtrap")]
        {
            assert_send_sync::<providers::MailtrapMailer>();
            assert_send_sync::<MailtrapConfig>();
        }
        #[cfg(feature = "mailjet")]
        {
            assert_send_sync::<providers::MailjetMailer>();
            assert_send_sync::<MailjetConfig>();
        }
        #[cfg(feature = "socketlabs")]
        {
            assert_send_sync::<providers::SocketLabsMailer>();
            assert_send_sync::<SocketLabsConfig>();
        }
        #[cfg(feature = "gmail")]
        assert_send_sync::<providers::GmailMailer>();
        #[cfg(feature = "protonbridge")]
        {
            assert_send_sync::<providers::ProtonBridgeMailer>();
            assert_send_sync::<ProtonBridgeConfig>();
        }
        #[cfg(feature = "jmap")]
        {
            assert_send_sync::<providers::JmapMailer>();
            assert_send_sync::<JmapConfig>();
            assert_send_sync::<JmapAuthKind>();
        }
        #[cfg(feature = "local")]
        {
            assert_send_sync::<providers::LocalMailer>();
            assert_send_sync::<MemoryStorage>();
            assert_send_sync::<StoredEmail>();
        }
    }
}
