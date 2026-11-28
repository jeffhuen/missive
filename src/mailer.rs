//! Mailer trait and delivery result types.
//!
//! # Architecture: Why `async_trait`?
//!
//! This module uses `#[async_trait]` instead of native async traits (Rust 1.75+)
//! because the library requires dynamic dispatch via `Arc<dyn Mailer>`.
//!
//! ## The tradeoff
//!
//! Native async traits are not object-safe - you can't use `dyn Trait` with them.
//! The `async_trait` macro boxes futures, enabling dynamic dispatch at the cost
//! of one heap allocation per method call.
//!
//! ## Why this cost is acceptable
//!
//! Email sending is I/O-bound. Network latency (50-500ms) completely dominates
//! the ~10ns heap allocation. The boxing overhead is unmeasurable in practice.
//!
//! ## What dynamic dispatch enables
//!
//! - **Runtime provider selection**: Choose providers from environment variables
//!   without recompilation. Deploy the same binary to staging (LocalMailer) and
//!   production (ResendMailer).
//!
//! - **Global mailer pattern**: The `deliver(&email)` API stores an `Arc<dyn Mailer>`
//!   internally, auto-configured from environment variables.
//!
//! - **Custom providers**: Users can implement `Mailer` for their own types and
//!   use them with the global `configure()` function.
//!
//! ## Zero-cost alternative
//!
//! Users who want to avoid boxing can call methods directly on concrete types:
//!
//! ```rust,no_run
//! # #[cfg(feature = "resend")]
//! # async fn example(email: missive::Email) -> Result<(), missive::MailError> {
//! use missive::Mailer;
//! use missive::providers::ResendMailer;
//!
//! let mailer = ResendMailer::new("re_xxxxx");
//! mailer.deliver(&email).await?; // No dynamic dispatch
//! # Ok(())
//! # }
//! ```
//!
//! The boxing only occurs when using `Arc<dyn Mailer>` (global mailer, runtime
//! provider selection).

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::address::Address;
use crate::email::{Email, PrepareContext, PreparedEmail};
use crate::error::MailError;

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
#[doc(hidden)]
pub trait MailerThreadSafety: Send + Sync {}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
impl<T: Send + Sync> MailerThreadSafety for T {}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
#[doc(hidden)]
pub trait MailerThreadSafety {}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
impl<T> MailerThreadSafety for T {}

/// Result of a successful email delivery.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeliveryResult {
    /// Message ID assigned by the provider
    pub message_id: String,
    /// Optional provider-specific response data
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_response: Option<serde_json::Value>,
}

impl DeliveryResult {
    /// Create a new delivery result with just a message ID.
    pub fn new(message_id: impl Into<String>) -> Self {
        Self {
            message_id: message_id.into(),
            provider_response: None,
        }
    }

    /// Create a delivery result with provider response.
    pub fn with_response(message_id: impl Into<String>, response: serde_json::Value) -> Self {
        Self {
            message_id: message_id.into(),
            provider_response: Some(response),
        }
    }
}

/// Trait for email delivery providers.
///
/// All email providers (SMTP, Resend, SendGrid, etc.) implement this trait.
///
/// # Example
///
/// ```rust,no_run
/// # #[cfg(feature = "smtp")]
/// # async fn example() -> Result<(), missive::MailError> {
/// use missive::{Email, Mailer};
/// use missive::providers::SmtpMailer;
///
/// let mailer = SmtpMailer::new("smtp.example.com", 587)
///     .credentials("user", "pass")
///     .build()?;
///
/// let email = Email::new()
///     .from("sender@example.com")
///     .to("recipient@example.com")
///     .subject("Hello")
///     .text_body("World");
///
/// let result = mailer.deliver(&email).await?;
/// println!("Sent with ID: {}", result.message_id);
/// # Ok(())
/// # }
/// ```
#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
pub trait Mailer: MailerThreadSafety {
    /// Apply provider-specific validation and convert an email into a prepared
    /// message.
    ///
    /// Providers with alternate recipient models can override this while still
    /// ensuring their adapter receives `PreparedEmail` rather than raw `Email`.
    fn prepare_email(
        &self,
        email: Email,
        default_from: Option<Address>,
    ) -> Result<PreparedEmail, MailError> {
        PreparedEmail::with_default_from(email, default_from)
    }

    /// Prepare an email using an opaque [`PrepareContext`].
    ///
    /// Leaf providers normally implement [`prepare_email`](Self::prepare_email)
    /// and [`deliver_prepared`](Self::deliver_prepared) and rely on the default
    /// implementation here, which delegates to `prepare_email` and preserves
    /// crate-internal interceptor tracking state carried by `context`.
    ///
    /// Custom `Mailer` middleware that wraps an inner mailer and forwards
    /// `prepare_email` and `deliver_prepared` should also forward
    /// `prepare_with_context(context)` to the inner mailer so already-applied
    /// interceptor state is preserved when a [`PreparedEmail`] prepared by part
    /// of a shared interceptor stack is later delivered through an outer wrapper.
    fn prepare_with_context(&self, context: PrepareContext) -> Result<PreparedEmail, MailError> {
        let (email, default_from, applied) = context.into_inner();
        let mut prepared = self.prepare_email(email, default_from)?;
        prepared.extend_applied_interceptors(&applied);
        Ok(prepared)
    }

    /// Validate and send a single email.
    ///
    /// Provider implementations should normally implement
    /// [`deliver_prepared`](Self::deliver_prepared), not override this method,
    /// so every direct mailer call goes through Missive's shared validation
    /// path before provider-specific serialization.
    async fn deliver(&self, email: &Email) -> Result<DeliveryResult, MailError> {
        let email = self.prepare_email(email.clone(), None)?;
        self.deliver_prepared(&email).await
    }

    /// Send an email that has passed Missive's shared or provider-specific validation.
    ///
    /// Because callers may construct a provider-scoped [`PreparedEmail`] via
    /// another adapter's [`prepare_email`](Self::prepare_email) and invoke
    /// `deliver_prepared` directly, custom `Mailer` implementations MUST call
    /// `email.ensure_provider(self.provider_name())?` before reading or sending
    /// the message.
    ///
    /// Returns the message ID on success.
    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError>;

    /// Validate emails before batch sending.
    ///
    /// Override this in providers that have batch limitations.
    /// Called by `deliver_many()` before sending.
    ///
    /// # Example
    ///
    /// ```rust
    /// use async_trait::async_trait;
    /// use missive::{DeliveryResult, MailError, Mailer, PreparedEmail};
    ///
    /// struct NoAttachmentBatchMailer;
    ///
    /// #[async_trait]
    /// impl Mailer for NoAttachmentBatchMailer {
    ///     async fn deliver_prepared(
    ///         &self,
    ///         email: &PreparedEmail,
    ///     ) -> Result<DeliveryResult, MailError> {
    ///         email.ensure_provider(self.provider_name())?;
    ///         Ok(DeliveryResult::new("msg-1"))
    ///     }
    ///
    ///     fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
    ///         PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
    ///         for email in emails {
    ///             if !email.attachments().is_empty() {
    ///                 return Err(MailError::UnsupportedFeature(
    ///                     "attachments not supported in batch sends".into(),
    ///                 ));
    ///             }
    ///         }
    ///         Ok(())
    ///     }
    /// }
    /// ```
    fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
        for email in emails {
            email.ensure_provider(self.provider_name())?;
        }
        Ok(())
    }

    /// Validate and send multiple emails.
    ///
    /// Default implementation prepares all messages first, calls
    /// `validate_batch()`, then sends each prepared email. Providers with batch
    /// APIs should override [`deliver_many_prepared`](Self::deliver_many_prepared).
    async fn deliver_many(&self, emails: &[Email]) -> Result<Vec<DeliveryResult>, MailError> {
        let emails = emails
            .iter()
            .cloned()
            .map(|email| self.prepare_email(email, None))
            .collect::<Result<Vec<_>, _>>()?;

        self.deliver_many_prepared(&emails).await
    }

    /// Send multiple already-prepared emails.
    ///
    /// Default implementation enforces [`PreparedEmail::ensure_all_for_provider`]
    /// first (independently of any overridden `validate_batch`), then calls
    /// `validate_batch()` and `deliver_prepared()` for each email.
    /// Providers overriding `deliver_many_prepared` MUST call
    /// `PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?`
    /// directly before performing any delivery I/O (do not rely on
    /// `validate_batch`, which may be overridden).
    async fn deliver_many_prepared(
        &self,
        emails: &[PreparedEmail],
    ) -> Result<Vec<DeliveryResult>, MailError> {
        PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
        self.validate_batch(emails)?;

        let mut results = Vec::with_capacity(emails.len());
        for email in emails {
            results.push(self.deliver_prepared(email).await?);
        }
        Ok(results)
    }

    /// Get the provider name (for logging/debugging).
    fn provider_name(&self) -> &'static str {
        "unknown"
    }

    /// Validate configuration.
    ///
    /// Called at startup to verify required configuration is present.
    /// Override in providers that require specific config (API keys, etc.).
    fn validate_config(&self) -> Result<(), MailError> {
        Ok(())
    }
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl<T: Mailer + ?Sized> Mailer for &T {
    fn prepare_email(
        &self,
        email: Email,
        default_from: Option<Address>,
    ) -> Result<PreparedEmail, MailError> {
        (**self).prepare_email(email, default_from)
    }

    fn prepare_with_context(&self, context: PrepareContext) -> Result<PreparedEmail, MailError> {
        (**self).prepare_with_context(context)
    }

    async fn deliver(&self, email: &Email) -> Result<DeliveryResult, MailError> {
        (**self).deliver(email).await
    }

    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        (**self).deliver_prepared(email).await
    }

    fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
        (**self).validate_batch(emails)
    }

    async fn deliver_many(&self, emails: &[Email]) -> Result<Vec<DeliveryResult>, MailError> {
        (**self).deliver_many(emails).await
    }

    async fn deliver_many_prepared(
        &self,
        emails: &[PreparedEmail],
    ) -> Result<Vec<DeliveryResult>, MailError> {
        (**self).deliver_many_prepared(emails).await
    }

    fn provider_name(&self) -> &'static str {
        (**self).provider_name()
    }

    fn validate_config(&self) -> Result<(), MailError> {
        (**self).validate_config()
    }
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl<T: Mailer + ?Sized> Mailer for Arc<T> {
    fn prepare_email(
        &self,
        email: Email,
        default_from: Option<Address>,
    ) -> Result<PreparedEmail, MailError> {
        (**self).prepare_email(email, default_from)
    }

    fn prepare_with_context(&self, context: PrepareContext) -> Result<PreparedEmail, MailError> {
        (**self).prepare_with_context(context)
    }

    async fn deliver(&self, email: &Email) -> Result<DeliveryResult, MailError> {
        (**self).deliver(email).await
    }

    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        (**self).deliver_prepared(email).await
    }

    fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
        (**self).validate_batch(emails)
    }

    async fn deliver_many(&self, emails: &[Email]) -> Result<Vec<DeliveryResult>, MailError> {
        (**self).deliver_many(emails).await
    }

    async fn deliver_many_prepared(
        &self,
        emails: &[PreparedEmail],
    ) -> Result<Vec<DeliveryResult>, MailError> {
        (**self).deliver_many_prepared(emails).await
    }

    fn provider_name(&self) -> &'static str {
        (**self).provider_name()
    }

    fn validate_config(&self) -> Result<(), MailError> {
        (**self).validate_config()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;

    use super::{DeliveryResult, Mailer};
    use crate::address::Address;
    use crate::email::{Email, PrepareContext, PreparedEmail};
    use crate::error::MailError;

    #[derive(Clone, Default)]
    struct ForwardingSpy {
        calls: Arc<Mutex<Vec<&'static str>>>,
    }

    impl ForwardingSpy {
        fn record(&self, call: &'static str) {
            self.calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(call);
        }

        fn take_calls(&self) -> Vec<&'static str> {
            std::mem::take(
                &mut *self
                    .calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            )
        }
    }

    #[cfg_attr(
        all(target_family = "wasm", target_os = "unknown"),
        async_trait(?Send)
    )]
    #[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
    impl Mailer for ForwardingSpy {
        fn prepare_email(
            &self,
            email: Email,
            default_from: Option<Address>,
        ) -> Result<PreparedEmail, MailError> {
            self.record("prepare_email");
            PreparedEmail::with_default_from(email, default_from)
        }

        fn prepare_with_context(
            &self,
            context: PrepareContext,
        ) -> Result<PreparedEmail, MailError> {
            self.record("prepare_with_context");
            let (email, default_from, applied) = context.into_inner();
            let mut prepared = PreparedEmail::with_default_from(email, default_from)?;
            prepared.extend_applied_interceptors(&applied);
            Ok(prepared)
        }

        async fn deliver(&self, email: &Email) -> Result<DeliveryResult, MailError> {
            self.record("deliver");
            let prepared = PreparedEmail::new(email.clone())?;
            Ok(DeliveryResult::new(prepared.subject_line()))
        }

        async fn deliver_prepared(
            &self,
            email: &PreparedEmail,
        ) -> Result<DeliveryResult, MailError> {
            email.ensure_provider(self.provider_name())?;
            self.record("deliver_prepared");
            Ok(DeliveryResult::new(email.subject_line()))
        }

        fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
            PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
            self.record("validate_batch");
            Ok(())
        }

        async fn deliver_many(&self, emails: &[Email]) -> Result<Vec<DeliveryResult>, MailError> {
            self.record("deliver_many");
            emails
                .iter()
                .map(|email| {
                    let prepared = PreparedEmail::new(email.clone())?;
                    Ok(DeliveryResult::new(prepared.subject_line()))
                })
                .collect()
        }

        async fn deliver_many_prepared(
            &self,
            emails: &[PreparedEmail],
        ) -> Result<Vec<DeliveryResult>, MailError> {
            PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
            self.record("deliver_many_prepared");
            Ok(emails
                .iter()
                .map(|email| DeliveryResult::new(email.subject_line()))
                .collect())
        }

        fn provider_name(&self) -> &'static str {
            self.record("provider_name");
            "forwarding_spy"
        }

        fn validate_config(&self) -> Result<(), MailError> {
            self.record("validate_config");
            Ok(())
        }
    }

    async fn exercise_wrapper<M: Mailer>(wrapper: M, spy: &ForwardingSpy) {
        let raw = Email::new()
            .from("sender@example.com")
            .to("recipient@example.com")
            .subject("Forward");

        let prepared = wrapper.prepare_email(raw.clone(), None).unwrap();
        let prepared_with_context = wrapper
            .prepare_with_context(PrepareContext::new(raw.clone(), None))
            .unwrap();
        assert_eq!(prepared_with_context.subject_line(), "Forward");
        assert_eq!(wrapper.deliver(&raw).await.unwrap().message_id, "Forward");
        assert_eq!(
            wrapper
                .deliver_prepared(&prepared)
                .await
                .unwrap()
                .message_id,
            "Forward"
        );
        wrapper
            .validate_batch(std::slice::from_ref(&prepared))
            .unwrap();
        assert_eq!(
            wrapper
                .deliver_many(std::slice::from_ref(&raw))
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            wrapper
                .deliver_many_prepared(std::slice::from_ref(&prepared))
                .await
                .unwrap()
                .len(),
            1
        );
        assert_eq!(wrapper.provider_name(), "forwarding_spy");
        wrapper.validate_config().unwrap();

        assert_eq!(
            spy.take_calls(),
            vec![
                "prepare_email",
                "prepare_with_context",
                "deliver",
                "provider_name",
                "deliver_prepared",
                "provider_name",
                "validate_batch",
                "deliver_many",
                "provider_name",
                "deliver_many_prepared",
                "provider_name",
                "validate_config",
            ]
        );
    }

    #[tokio::test]
    async fn reference_and_arc_wrappers_forward_all_mailer_methods() {
        let spy = ForwardingSpy::default();
        let spy_ref: &ForwardingSpy = &spy;
        exercise_wrapper(spy_ref, &spy).await;

        let arc_concrete: Arc<ForwardingSpy> = Arc::new(spy.clone());
        exercise_wrapper(arc_concrete, &spy).await;

        let arc_dyn: Arc<dyn Mailer> = Arc::new(spy.clone());
        exercise_wrapper(arc_dyn, &spy).await;
    }
}
