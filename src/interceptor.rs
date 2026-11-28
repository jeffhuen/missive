//! Email interceptors for modifying or blocking emails before delivery.
//!
//! Interceptors sit between your code and the mailer, transforming every email
//! that passes through. Use them to add headers, redirect recipients, or block
//! emails based on custom logic.
//!
//! # Example
//!
//! ```rust
//! use missive::providers::LoggerMailer;
//! use missive::{Email, InterceptorExt};
//!
//! let mailer = LoggerMailer::new()
//!     .with_interceptor(|email: Email| {
//!         Ok(email.header("X-Custom", "value"))
//!     });
//! # let _ = mailer;
//! ```

use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;

use crate::address::Address;
use crate::email::{Email, PrepareContext, PreparedEmail};
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

static NEXT_INTERCEPTOR_ID: AtomicUsize = AtomicUsize::new(1);

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
#[doc(hidden)]
pub trait InterceptorThreadSafety: Send + Sync {}

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
impl<T: Send + Sync> InterceptorThreadSafety for T {}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
#[doc(hidden)]
pub trait InterceptorThreadSafety {}

#[cfg(all(target_family = "wasm", target_os = "unknown"))]
impl<T> InterceptorThreadSafety for T {}

/// A trait for intercepting and transforming emails before delivery.
///
/// Interceptors can modify the email or block it entirely by returning an error.
///
/// # Implementing Interceptor
///
/// For simple cases, use a closure:
///
/// ```rust
/// use missive::providers::LoggerMailer;
/// use missive::{Email, InterceptorExt};
///
/// let mailer = LoggerMailer::new()
///     .with_interceptor(|email: Email| Ok(email.header("X-Foo", "bar")));
/// # let _ = mailer;
/// ```
///
/// For complex logic, implement the trait on a struct:
///
/// ```rust
/// use missive::{Email, Interceptor, MailError};
///
/// struct TenantBranding {
///     tenant_id: String,
/// }
///
/// impl Interceptor for TenantBranding {
///     fn intercept(&self, email: Email) -> Result<Email, MailError> {
///         Ok(email.header("X-Tenant-ID", &self.tenant_id))
///     }
/// }
/// ```
pub trait Interceptor: InterceptorThreadSafety {
    /// Transform an email before delivery.
    ///
    /// Return `Ok(email)` to continue with the (possibly modified) email.
    /// Return `Err(...)` to block the email from being sent.
    fn intercept(&self, email: Email) -> Result<Email, MailError>;
}

/// Blanket implementation for closures.
impl<F> Interceptor for F
where
    F: Fn(Email) -> Result<Email, MailError> + InterceptorThreadSafety,
{
    fn intercept(&self, email: Email) -> Result<Email, MailError> {
        (self)(email)
    }
}

/// A mailer wrapper that applies an interceptor before delivery.
///
/// Created by [`InterceptorExt::with_interceptor`].
pub struct WithInterceptor<M, I> {
    inner: M,
    interceptor: I,
    marker_id: usize,
}

impl<M: fmt::Debug, I: fmt::Debug> fmt::Debug for WithInterceptor<M, I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WithInterceptor")
            .field("inner", &self.inner)
            .field("interceptor", &self.interceptor)
            .finish_non_exhaustive()
    }
}

impl<M: Clone, I: Clone> Clone for WithInterceptor<M, I> {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            interceptor: self.interceptor.clone(),
            marker_id: self.marker_id,
        }
    }
}

impl<M, I> WithInterceptor<M, I> {
    /// Create a new interceptor wrapper.
    pub(crate) fn new(inner: M, interceptor: I) -> Self {
        Self {
            inner,
            interceptor,
            marker_id: NEXT_INTERCEPTOR_ID.fetch_add(1, Ordering::Relaxed),
        }
    }

    fn marker_id(&self) -> usize {
        self.marker_id
    }
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl<M, I> Mailer for WithInterceptor<M, I>
where
    M: Mailer,
    I: Interceptor,
{
    fn prepare_email(
        &self,
        email: Email,
        default_from: Option<Address>,
    ) -> Result<PreparedEmail, MailError> {
        self.prepare_with_context(PrepareContext::new(email, default_from))
    }

    fn prepare_with_context(&self, context: PrepareContext) -> Result<PreparedEmail, MailError> {
        let marker_id = self.marker_id();
        if context.interceptor_applied(marker_id) {
            return self.inner.prepare_with_context(context);
        }

        let context = context
            .map_email_and_mark_applied(marker_id, |email| self.interceptor.intercept(email))?;
        self.inner.prepare_with_context(context)
    }

    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.inner.provider_name())?;

        if email.interceptor_applied(self.marker_id()) {
            return self.inner.deliver_prepared(email).await;
        }

        let prepared = self.prepare_with_context(PrepareContext::from_prepared(email))?;
        self.inner.deliver_prepared(&prepared).await
    }

    async fn deliver_many_prepared(
        &self,
        emails: &[PreparedEmail],
    ) -> Result<Vec<DeliveryResult>, MailError> {
        PreparedEmail::ensure_all_for_provider(emails, self.inner.provider_name())?;

        let marker_id = self.marker_id();
        if emails
            .iter()
            .all(|email| email.interceptor_applied(marker_id))
        {
            return self.inner.deliver_many_prepared(emails).await;
        }

        let emails = emails
            .iter()
            .map(|email| {
                if email.interceptor_applied(marker_id) {
                    return Ok(email.clone());
                }

                self.prepare_with_context(PrepareContext::from_prepared(email))
            })
            .collect::<Result<Vec<_>, MailError>>()?;

        self.inner.deliver_many_prepared(&emails).await
    }

    fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
        self.inner.validate_batch(emails)
    }

    fn provider_name(&self) -> &'static str {
        self.inner.provider_name()
    }

    fn validate_config(&self) -> Result<(), MailError> {
        self.inner.validate_config()
    }
}

/// Extension trait for adding interceptors to any mailer.
pub trait InterceptorExt: Mailer + Sized {
    /// Wrap this mailer with an interceptor.
    ///
    /// The interceptor will be called for every email before it is sent.
    /// Interceptors can modify the email or block it by returning an error.
    ///
    /// # Example
    ///
    /// ```rust
    /// use missive::interceptor::InterceptorExt;
    /// use missive::providers::LoggerMailer;
    /// use missive::Email;
    ///
    /// let mailer = LoggerMailer::new()
    ///     .with_interceptor(|email: Email| {
    ///         Ok(email.header("X-Debug", "true"))
    ///     });
    /// # let _ = mailer;
    /// ```
    ///
    /// # Chaining
    ///
    /// Multiple interceptors can be chained:
    ///
    /// ```rust
    /// use missive::providers::LoggerMailer;
    /// use missive::{Email, InterceptorExt, MailError};
    ///
    /// fn add_tracking(email: Email) -> Result<Email, MailError> {
    ///     Ok(email.header("X-Tracking", "1"))
    /// }
    ///
    /// fn add_branding(email: Email) -> Result<Email, MailError> {
    ///     Ok(email.header("X-Brand", "Acme"))
    /// }
    ///
    /// let mailer = LoggerMailer::new()
    ///     .with_interceptor(add_tracking)
    ///     .with_interceptor(add_branding);
    /// # let _ = mailer;
    /// ```
    #[must_use = "with_interceptor returns a wrapped mailer; chain or assign the returned value"]
    fn with_interceptor<I>(self, interceptor: I) -> WithInterceptor<Self, I>
    where
        I: Interceptor,
    {
        WithInterceptor::new(self, interceptor)
    }
}

// Blanket implementation for all Mailers
impl<M: Mailer + Sized> InterceptorExt for M {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::EmailClient;
    use std::sync::{Arc, Mutex};

    struct AddHeader {
        name: &'static str,
        value: &'static str,
    }

    impl Interceptor for AddHeader {
        fn intercept(&self, email: Email) -> Result<Email, MailError> {
            Ok(email.header(self.name, self.value))
        }
    }

    #[test]
    fn test_closure_interceptor_compiles() {
        fn assert_interceptor<I: Interceptor>(_: I) {}

        let closure = |email: Email| -> Result<Email, MailError> { Ok(email) };
        assert_interceptor(closure);
    }

    #[test]
    fn test_struct_interceptor_compiles() {
        fn assert_interceptor<I: Interceptor>(_: I) {}

        let interceptor = AddHeader {
            name: "X-Test",
            value: "test",
        };
        assert_interceptor(interceptor);
    }

    #[derive(Clone, Default)]
    struct RecordingMailer {
        subjects: Arc<Mutex<Vec<String>>>,
    }

    impl RecordingMailer {
        fn subjects(&self) -> Vec<String> {
            self.subjects
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        }
    }

    #[cfg_attr(
        all(target_family = "wasm", target_os = "unknown"),
        async_trait(?Send)
    )]
    #[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
    impl Mailer for RecordingMailer {
        async fn deliver_prepared(
            &self,
            email: &PreparedEmail,
        ) -> Result<DeliveryResult, MailError> {
            email.ensure_provider(self.provider_name())?;
            self.subjects
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(email.as_email().subject_line().to_string());
            Ok(DeliveryResult::new("recorded"))
        }
    }

    #[tokio::test]
    async fn email_client_applies_interceptor_once() {
        let recorder = RecordingMailer::default();
        let mailer = recorder.clone().with_interceptor(|email: Email| {
            let subject = format!("{}!", email.subject_line());
            Ok(email.subject(subject))
        });
        let email = Email::new()
            .from("sender@example.com")
            .to("recipient@example.com")
            .subject("Hi");

        EmailClient::new(mailer).deliver(email).await.unwrap();

        assert_eq!(recorder.subjects(), vec!["Hi!"]);
    }

    #[tokio::test]
    async fn email_client_deliver_many_applies_interceptor_once_per_email() {
        let recorder = RecordingMailer::default();
        let mailer = recorder.clone().with_interceptor(|email: Email| {
            let subject = format!("{}!", email.subject_line());
            Ok(email.subject(subject))
        });
        let emails = [
            Email::new()
                .from("sender@example.com")
                .to("one@example.com")
                .subject("One"),
            Email::new()
                .from("sender@example.com")
                .to("two@example.com")
                .subject("Two"),
        ];

        EmailClient::new(mailer).deliver_many(emails).await.unwrap();

        assert_eq!(recorder.subjects(), vec!["One!", "Two!"]);
    }

    #[tokio::test]
    async fn email_client_stacked_interceptors_apply_once_each_in_order() {
        let recorder = RecordingMailer::default();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let inner_calls = Arc::clone(&calls);
        let outer_calls = Arc::clone(&calls);
        let mailer = recorder
            .clone()
            .with_interceptor(move |email: Email| {
                inner_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push("inner");
                let subject = format!("{}I", email.subject_line());
                Ok(email.subject(subject))
            })
            .with_interceptor(move |email: Email| {
                outer_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push("outer");
                let subject = format!("{}O", email.subject_line());
                Ok(email.subject(subject))
            });
        let email = Email::new()
            .from("sender@example.com")
            .to("recipient@example.com")
            .subject("Hi");

        EmailClient::new(mailer).deliver(email).await.unwrap();

        assert_eq!(recorder.subjects(), vec!["HiOI"]);
        let calls = calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        assert_eq!(calls, vec!["outer", "inner"]);
    }

    #[tokio::test]
    async fn direct_deliver_prepared_applies_interceptor_once() {
        let recorder = RecordingMailer::default();
        let mailer = recorder.clone().with_interceptor(|email: Email| {
            let subject = format!("{}!", email.subject_line());
            Ok(email.subject(subject))
        });
        let prepared = PreparedEmail::new(
            Email::new()
                .from("sender@example.com")
                .to("recipient@example.com")
                .subject("Hi"),
        )
        .unwrap();

        mailer.deliver_prepared(&prepared).await.unwrap();

        assert_eq!(recorder.subjects(), vec!["Hi!"]);
    }

    #[tokio::test]
    async fn direct_deliver_many_prepared_applies_interceptor_once_per_email() {
        let recorder = RecordingMailer::default();
        let mailer = recorder.clone().with_interceptor(|email: Email| {
            let subject = format!("{}!", email.subject_line());
            Ok(email.subject(subject))
        });
        let emails = [
            PreparedEmail::new(
                Email::new()
                    .from("sender@example.com")
                    .to("one@example.com")
                    .subject("One"),
            )
            .unwrap(),
            PreparedEmail::new(
                Email::new()
                    .from("sender@example.com")
                    .to("two@example.com")
                    .subject("Two"),
            )
            .unwrap(),
        ];

        mailer.deliver_many_prepared(&emails).await.unwrap();

        assert_eq!(recorder.subjects(), vec!["One!", "Two!"]);
    }

    #[tokio::test]
    async fn prepared_email_from_different_interceptor_stack_is_intercepted() {
        let recorder = RecordingMailer::default();
        let prepare_mailer = RecordingMailer::default().with_interceptor(|email: Email| {
            let subject = format!("{}A", email.subject_line());
            Ok(email.subject(subject))
        });
        let deliver_mailer = recorder.clone().with_interceptor(|email: Email| {
            let subject = format!("{}B", email.subject_line());
            Ok(email.subject(subject))
        });
        let email = Email::new()
            .from("sender@example.com")
            .to("recipient@example.com")
            .subject("Hi");
        let prepared = prepare_mailer.prepare_email(email, None).unwrap();

        deliver_mailer.deliver_prepared(&prepared).await.unwrap();

        assert_eq!(recorder.subjects(), vec!["HiAB"]);
    }

    #[tokio::test]
    async fn direct_deliver_and_deliver_many_apply_stacked_interceptors_outer_to_inner_once() {
        let recorder = RecordingMailer::default();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let inner_calls = Arc::clone(&calls);
        let outer_calls = Arc::clone(&calls);
        let mailer = recorder
            .clone()
            .with_interceptor(move |email: Email| {
                inner_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push("inner");
                let subject = format!("{}I", email.subject_line());
                Ok(email.subject(subject))
            })
            .with_interceptor(move |email: Email| {
                outer_calls
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push("outer");
                let subject = format!("{}O", email.subject_line());
                Ok(email.subject(subject))
            });

        let one = Email::new()
            .from("sender@example.com")
            .to("one@example.com")
            .subject("A");
        mailer.deliver(&one).await.unwrap();

        let batch = [
            Email::new()
                .from("sender@example.com")
                .to("two@example.com")
                .subject("B"),
            Email::new()
                .from("sender@example.com")
                .to("three@example.com")
                .subject("C"),
        ];
        mailer.deliver_many(&batch).await.unwrap();

        assert_eq!(recorder.subjects(), vec!["AOI", "BOI", "COI"]);
        assert_eq!(
            *calls
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            vec!["outer", "inner", "outer", "inner", "outer", "inner"]
        );
    }

    #[tokio::test]
    async fn deliver_prepared_with_inner_prepared_email_runs_outer_without_rerunning_inner() {
        let recorder = RecordingMailer::default();
        let inner_mailer = recorder.clone().with_interceptor(|email: Email| {
            let subject = format!("{}I", email.subject_line());
            Ok(email.subject(subject))
        });
        let outer_mailer = inner_mailer.clone().with_interceptor(|email: Email| {
            let subject = format!("{}O", email.subject_line());
            Ok(email.subject(subject))
        });

        let email = Email::new()
            .from("sender@example.com")
            .to("recipient@example.com")
            .subject("Hi");
        let inner_prepared = inner_mailer.prepare_email(email, None).unwrap();

        outer_mailer
            .deliver_prepared(&inner_prepared)
            .await
            .unwrap();

        assert_eq!(recorder.subjects(), vec!["HiIO"]);
    }

    #[tokio::test]
    async fn deliver_many_prepared_handles_mixed_outer_inner_and_external_emails() {
        let recorder = RecordingMailer::default();
        let inner_mailer = recorder.clone().with_interceptor(|email: Email| {
            let subject = format!("{}I", email.subject_line());
            Ok(email.subject(subject))
        });
        let outer_mailer = inner_mailer.clone().with_interceptor(|email: Email| {
            let subject = format!("{}O", email.subject_line());
            Ok(email.subject(subject))
        });

        let make_email = |subject: &str| {
            Email::new()
                .from("sender@example.com")
                .to("recipient@example.com")
                .subject(subject)
        };

        let outer_prepared = outer_mailer.prepare_email(make_email("A"), None).unwrap();
        let inner_prepared = inner_mailer.prepare_email(make_email("B"), None).unwrap();
        let external_prepared = PreparedEmail::new(make_email("C")).unwrap();

        outer_mailer
            .deliver_many_prepared(&[outer_prepared, inner_prepared, external_prepared])
            .await
            .unwrap();

        assert_eq!(recorder.subjects(), vec!["AOI", "BIO", "COI"]);
    }

    #[tokio::test]
    async fn stacked_deliver_prepared_with_external_email_runs_outer_to_inner_once() {
        let recorder = RecordingMailer::default();
        let mailer = recorder
            .clone()
            .with_interceptor(|email: Email| {
                let subject = format!("{}I", email.subject_line());
                Ok(email.subject(subject))
            })
            .with_interceptor(|email: Email| {
                let subject = format!("{}O", email.subject_line());
                Ok(email.subject(subject))
            });
        let external = PreparedEmail::new(
            Email::new()
                .from("sender@example.com")
                .to("recipient@example.com")
                .subject("Hi"),
        )
        .unwrap();

        mailer.deliver_prepared(&external).await.unwrap();

        assert_eq!(recorder.subjects(), vec!["HiOI"]);
    }

    #[tokio::test]
    async fn with_interceptor_forwards_all_mailer_methods() {
        #[derive(Clone, Default)]
        struct SpyMailer {
            events: Arc<Mutex<Vec<&'static str>>>,
            fail_validate_batch: bool,
            fail_validate_config: bool,
        }

        impl SpyMailer {
            fn record(&self, event: &'static str) {
                self.events
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(event);
            }

            fn events(&self) -> Vec<&'static str> {
                self.events
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone()
            }
        }

        #[cfg_attr(
            all(target_family = "wasm", target_os = "unknown"),
            async_trait(?Send)
        )]
        #[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
        impl Mailer for SpyMailer {
            fn prepare_email(
                &self,
                email: Email,
                default_from: Option<Address>,
            ) -> Result<PreparedEmail, MailError> {
                self.record("prepare_email");
                PreparedEmail::with_default_from(email, default_from)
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
                if self.fail_validate_batch {
                    Err(MailError::UnsupportedFeature("batch rejected".into()))
                } else {
                    Ok(())
                }
            }

            async fn deliver_many_prepared(
                &self,
                emails: &[PreparedEmail],
            ) -> Result<Vec<DeliveryResult>, MailError> {
                PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
                self.validate_batch(emails)?;
                self.record("deliver_many_prepared");
                Ok(emails
                    .iter()
                    .map(|email| DeliveryResult::new(email.subject_line()))
                    .collect())
            }

            fn provider_name(&self) -> &'static str {
                "spy"
            }

            fn validate_config(&self) -> Result<(), MailError> {
                self.record("validate_config");
                if self.fail_validate_config {
                    Err(MailError::Configuration("bad spy config".into()))
                } else {
                    Ok(())
                }
            }
        }

        let spy = SpyMailer::default();
        let wrapped = spy.clone().with_interceptor(|email: Email| {
            let subject = format!("{}+i", email.subject_line());
            Ok(email.subject(subject))
        });

        assert_eq!(wrapped.provider_name(), "spy");
        assert!(wrapped.validate_config().is_ok());

        let raw = Email::new()
            .from("sender@example.com")
            .to("recipient@example.com")
            .subject("Msg");

        let prepared = wrapped.prepare_email(raw.clone(), None).unwrap();
        assert_eq!(prepared.subject_line(), "Msg+i");
        assert!(
            wrapped
                .validate_batch(std::slice::from_ref(&prepared))
                .is_ok()
        );

        let delivered = wrapped.deliver(&raw).await.unwrap();
        assert_eq!(delivered.message_id, "Msg+i");

        let delivered_prepared = wrapped.deliver_prepared(&prepared).await.unwrap();
        assert_eq!(delivered_prepared.message_id, "Msg+i");

        let delivered_many = wrapped
            .deliver_many(std::slice::from_ref(&raw))
            .await
            .unwrap();
        assert_eq!(delivered_many.len(), 1);
        assert_eq!(delivered_many[0].message_id, "Msg+i");

        let delivered_many_prepared = wrapped
            .deliver_many_prepared(std::slice::from_ref(&prepared))
            .await
            .unwrap();
        assert_eq!(delivered_many_prepared.len(), 1);
        assert_eq!(delivered_many_prepared[0].message_id, "Msg+i");

        assert_eq!(
            spy.events(),
            vec![
                "validate_config",
                "prepare_email",
                "validate_batch",
                "prepare_email",
                "deliver_prepared",
                "deliver_prepared",
                "prepare_email",
                "validate_batch",
                "deliver_many_prepared",
                "validate_batch",
                "deliver_many_prepared",
            ]
        );

        let failing = SpyMailer {
            events: Arc::new(Mutex::new(Vec::new())),
            fail_validate_batch: true,
            fail_validate_config: true,
        }
        .with_interceptor(Ok);

        assert!(matches!(
            failing.validate_config(),
            Err(MailError::Configuration(_))
        ));
        assert!(matches!(
            failing.validate_batch(std::slice::from_ref(&prepared)),
            Err(MailError::UnsupportedFeature(_))
        ));
    }

    #[tokio::test]
    async fn nested_prepare_inside_reprepare_does_not_leak_applied_interceptors() {
        let recorder = RecordingMailer::default();
        let inner = recorder.clone().with_interceptor(|email: Email| {
            if email.subject_line().contains("BLOCK") {
                return Err(MailError::SendError("blocked by inner".into()));
            }
            let subject = format!("{}I", email.subject_line());
            Ok(email.subject(subject))
        });

        let prepared_b_slot: Arc<Mutex<Option<PreparedEmail>>> = Arc::new(Mutex::new(None));
        let blocked_b_err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));

        let inner_for_middle = inner.clone();
        let prepared_b_writer = Arc::clone(&prepared_b_slot);
        let blocked_b_writer = Arc::clone(&blocked_b_err);
        let middle = inner.clone().with_interceptor(move |email: Email| {
            let b = Email::new()
                .from("sender@example.com")
                .to("b@example.com")
                .subject("B");
            let prepared_b = inner_for_middle.prepare_email(b, None)?;
            *prepared_b_writer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(prepared_b);

            let blocked_b = Email::new()
                .from("sender@example.com")
                .to("blocked@example.com")
                .subject("BLOCK");
            let err = inner_for_middle.prepare_email(blocked_b, None).unwrap_err();
            *blocked_b_writer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(err.to_string());

            let subject = format!("{}M", email.subject_line());
            Ok(email.subject(subject))
        });

        let outer = middle.with_interceptor(|email: Email| {
            let subject = format!("{}O", email.subject_line());
            Ok(email.subject(subject))
        });

        // Prepare A with Inner only, then deliver A through Outer(Middle(Inner)).
        let make_a = || {
            inner
                .prepare_email(
                    Email::new()
                        .from("sender@example.com")
                        .to("a@example.com")
                        .subject("A"),
                    None,
                )
                .unwrap()
        };

        async fn deliver_prepared_via<M: Mailer>(
            mailer: M,
            prepared: &PreparedEmail,
        ) -> DeliveryResult {
            mailer.deliver_prepared(prepared).await.unwrap()
        }

        // Direct stack
        deliver_prepared_via(&outer, &make_a()).await;
        let prepared_b = prepared_b_slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .unwrap();
        deliver_prepared_via(&inner, &prepared_b).await;
        assert!(
            blocked_b_err
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
                .unwrap()
                .contains("blocked by inner")
        );

        // Direct owned/borrowed call on concrete WithInterceptor
        outer.deliver_prepared(&make_a()).await.unwrap();
        let prepared_b_direct = prepared_b_slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .unwrap();
        inner.deliver_prepared(&prepared_b_direct).await.unwrap();

        // Through Arc<T> and Arc<dyn Mailer> wrappers
        let outer_arc_concrete = Arc::new(outer);
        deliver_prepared_via(Arc::clone(&outer_arc_concrete), &make_a()).await;
        let prepared_b_arc = prepared_b_slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .unwrap();
        let inner_arc_concrete = Arc::new(inner.clone());
        deliver_prepared_via(Arc::clone(&inner_arc_concrete), &prepared_b_arc).await;

        let outer_dyn: Arc<dyn Mailer> = outer_arc_concrete;
        deliver_prepared_via(outer_dyn, &make_a()).await;
        let prepared_b_dyn = prepared_b_slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
            .unwrap();
        let inner_dyn: Arc<dyn Mailer> = inner_arc_concrete;
        deliver_prepared_via(inner_dyn, &prepared_b_dyn).await;

        // A ran Inner once (during prepare), then Outer, then Middle -> "AIOM".
        // B ran Inner once (during Middle's nested prepare) -> "BI".
        assert_eq!(
            recorder.subjects(),
            vec!["AIOM", "BI", "AIOM", "BI", "AIOM", "BI", "AIOM", "BI"]
        );
    }

    #[tokio::test]
    async fn applied_interceptors_flow_through_arc_dyn_mailer_in_middle_of_stack() {
        let recorder = RecordingMailer::default();
        let inner = recorder.clone().with_interceptor(|email: Email| {
            let subject = format!("{}I", email.subject_line());
            Ok(email.subject(subject))
        });
        let inner_dyn: Arc<dyn Mailer> = Arc::new(inner.clone());
        let outer = inner_dyn.with_interceptor(|email: Email| {
            let subject = format!("{}O", email.subject_line());
            Ok(email.subject(subject))
        });

        let prepared = inner
            .prepare_email(
                Email::new()
                    .from("sender@example.com")
                    .to("a@example.com")
                    .subject("Hi"),
                None,
            )
            .unwrap();
        outer.deliver_prepared(&prepared).await.unwrap();

        assert_eq!(recorder.subjects(), vec!["HiIO"]);
    }
}
