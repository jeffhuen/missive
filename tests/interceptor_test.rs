//! Tests for the interceptor functionality.
//!
//! These tests define the expected behavior for interceptors.

use async_trait::async_trait;
use missive::providers::LocalMailer;
use missive::{
    Address, DeliveryResult, Email, Interceptor, InterceptorExt, MailError, Mailer, PrepareContext,
    PreparedEmail,
};

/// Test that a basic interceptor can modify an email.
#[tokio::test]
async fn test_interceptor_modifies_email() {
    let local = LocalMailer::new();
    let mailer = local
        .clone()
        .with_interceptor(|email: Email| Ok(email.header("X-Modified", "true")));

    let email = Email::new()
        .from("sender@example.com")
        .to("recipient@example.com")
        .subject("Test")
        .text_body("Hello");

    mailer.deliver(&email).await.unwrap();

    let emails = local.emails();
    assert_eq!(emails.len(), 1);
    assert_eq!(emails[0].email.header_value("X-Modified"), Some("true"));
}

/// Test that an interceptor can redirect recipients.
#[tokio::test]
async fn test_interceptor_redirects_recipients() {
    let local = LocalMailer::new();
    let mailer = local.clone().with_interceptor(|email: Email| {
        Ok(email
            .put_to(vec![Address::new("test@dev.example.com")])
            .put_cc(vec![])
            .put_bcc(vec![]))
    });

    let email = Email::new()
        .from("sender@example.com")
        .to("real-user@example.com")
        .cc("another@example.com")
        .subject("Test")
        .text_body("Hello");

    mailer.deliver(&email).await.unwrap();

    let emails = local.emails();
    assert_eq!(emails.len(), 1);
    assert_eq!(emails[0].email.to_addresses().len(), 1);
    assert_eq!(
        emails[0].email.to_addresses()[0].email(),
        "test@dev.example.com"
    );
    assert!(emails[0].email.cc_addresses().is_empty());
}

/// Test that an interceptor can block an email by returning an error.
#[tokio::test]
async fn test_interceptor_blocks_email() {
    let local = LocalMailer::new();
    let mailer = local.clone().with_interceptor(|email: Email| {
        if email
            .to_addresses()
            .iter()
            .any(|a| a.email().ends_with("@blocked.com"))
        {
            return Err(MailError::SendError("Blocked domain".into()));
        }
        Ok(email)
    });

    let email = Email::new()
        .from("sender@example.com")
        .to("victim@blocked.com")
        .subject("Test")
        .text_body("Hello");

    let result = mailer.deliver(&email).await;
    assert!(result.is_err());

    // Email should not have been stored
    let emails = local.emails();
    assert!(emails.is_empty());
}

/// Test that multiple interceptors all apply their transformations.
#[tokio::test]
async fn test_interceptor_chaining() {
    let local = LocalMailer::new();
    let mailer = local
        .clone()
        .with_interceptor(|email: Email| Ok(email.header("X-First", "1")))
        .with_interceptor(|email: Email| Ok(email.header("X-Second", "2")))
        .with_interceptor(|email: Email| Ok(email.header("X-Third", "3")));

    let email = Email::new()
        .from("sender@example.com")
        .to("recipient@example.com")
        .subject("Test")
        .text_body("Hello");

    mailer.deliver(&email).await.unwrap();

    let emails = local.emails();
    assert_eq!(emails.len(), 1);
    // All interceptors should have applied their headers
    assert_eq!(emails[0].email.header_value("X-First"), Some("1"));
    assert_eq!(emails[0].email.header_value("X-Second"), Some("2"));
    assert_eq!(emails[0].email.header_value("X-Third"), Some("3"));
}

/// Test that a struct implementing Interceptor works.
#[tokio::test]
async fn test_struct_interceptor() {
    struct AddHeader {
        name: String,
        value: String,
    }

    impl Interceptor for AddHeader {
        fn intercept(&self, email: Email) -> Result<Email, MailError> {
            Ok(email.header(&self.name, &self.value))
        }
    }

    let local = LocalMailer::new();
    let mailer = local.clone().with_interceptor(AddHeader {
        name: "X-Custom".into(),
        value: "custom-value".into(),
    });

    let email = Email::new()
        .from("sender@example.com")
        .to("recipient@example.com")
        .subject("Test")
        .text_body("Hello");

    mailer.deliver(&email).await.unwrap();

    let emails = local.emails();
    assert_eq!(
        emails[0].email.header_value("X-Custom"),
        Some("custom-value")
    );
}

/// Test that interceptors work with deliver_many (batch sending).
#[tokio::test]
async fn test_interceptor_with_deliver_many() {
    let local = LocalMailer::new();
    let mailer = local
        .clone()
        .with_interceptor(|email: Email| Ok(email.header("X-Batch", "true")));

    let emails: Vec<Email> = (0..3)
        .map(|i| {
            Email::new()
                .from("sender@example.com")
                .to(format!("user{}@example.com", i))
                .subject(format!("Test {}", i))
                .text_body("Hello")
        })
        .collect();

    mailer.deliver_many(&emails).await.unwrap();

    let stored = local.emails();
    assert_eq!(stored.len(), 3);
    for email in stored {
        assert_eq!(email.email.header_value("X-Batch"), Some("true"));
    }
}

/// Test that provider_name is preserved through the interceptor wrapper.
#[tokio::test]
async fn test_interceptor_preserves_provider_name() {
    let mailer = LocalMailer::new().with_interceptor(|email: Email| Ok(email));

    assert_eq!(mailer.provider_name(), "local");
}

/// Test that if any interceptor blocks, the email is not sent.
#[tokio::test]
async fn test_blocking_interceptor_prevents_delivery() {
    let local = LocalMailer::new();
    let mailer = local
        .clone()
        .with_interceptor(|email: Email| Ok(email.header("X-Before", "1")))
        .with_interceptor(|_email: Email| Err(MailError::SendError("Blocked".into())))
        .with_interceptor(|email: Email| Ok(email.header("X-After", "1")));

    let email = Email::new()
        .from("sender@example.com")
        .to("recipient@example.com")
        .subject("Test")
        .text_body("Hello");

    let result = mailer.deliver(&email).await;
    assert!(result.is_err());

    // Email should not have been delivered
    assert!(local.emails().is_empty());
}

/// Test that validate_config delegates to inner mailer.
#[tokio::test]
async fn test_validate_config_delegates() {
    let mailer = LocalMailer::new().with_interceptor(|email: Email| Ok(email));

    // LocalMailer's validate_config always succeeds
    assert!(mailer.validate_config().is_ok());
}

/// Test that deliver_many fails fast when any email fails interception.
#[tokio::test]
async fn test_deliver_many_fails_on_interceptor_error() {
    let local = LocalMailer::new();
    let mailer = local.clone().with_interceptor(|email: Email| {
        if email.subject_line().contains("bad") {
            return Err(MailError::SendError("Blocked bad email".into()));
        }
        Ok(email)
    });

    let emails = vec![
        Email::new()
            .from("sender@example.com")
            .to("user1@example.com")
            .subject("good email"),
        Email::new()
            .from("sender@example.com")
            .to("user2@example.com")
            .subject("bad email"),
        Email::new()
            .from("sender@example.com")
            .to("user3@example.com")
            .subject("another good email"),
    ];

    let result = mailer.deliver_many(&emails).await;
    assert!(result.is_err());

    // No emails should have been sent (fail-fast behavior)
    assert!(local.emails().is_empty());
}

/// Test that an interceptor can replace an existing header case-insensitively.
#[tokio::test]
async fn test_interceptor_replace_header() {
    let local = LocalMailer::new();
    let mailer = local
        .clone()
        .with_interceptor(|email: Email| Ok(email.replace_header("X-Trace", "override")));

    let email = Email::new()
        .from("sender@example.com")
        .to("recipient@example.com")
        .subject("Test")
        .header("X-Trace", "first")
        .header("X-Keep", "yes")
        .header("x-trace", "second");

    mailer.deliver(&email).await.unwrap();

    let emails = local.emails();
    assert_eq!(emails.len(), 1);
    assert_eq!(
        emails[0].email.headers(),
        &[
            ("X-Keep".to_string(), "yes".to_string()),
            ("X-Trace".to_string(), "override".to_string()),
        ]
    );
}

/// Custom middleware forwarding `prepare_with_context` preserves interceptor state
/// across partial-stack `PreparedEmail` delivery for both single and batch paths.
#[tokio::test]
async fn custom_forwarding_middleware_preserves_applied_interceptors_in_single_and_batch_delivery()
{
    struct CustomForwarder<M> {
        inner: M,
    }

    #[cfg_attr(
        all(target_family = "wasm", target_os = "unknown"),
        async_trait(?Send)
    )]
    #[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
    impl<M: Mailer> Mailer for CustomForwarder<M> {
        fn prepare_email(
            &self,
            email: Email,
            default_from: Option<Address>,
        ) -> Result<PreparedEmail, MailError> {
            self.inner.prepare_email(email, default_from)
        }

        fn prepare_with_context(
            &self,
            context: PrepareContext,
        ) -> Result<PreparedEmail, MailError> {
            self.inner.prepare_with_context(context)
        }

        async fn deliver_prepared(
            &self,
            email: &PreparedEmail,
        ) -> Result<DeliveryResult, MailError> {
            self.inner.deliver_prepared(email).await
        }

        async fn deliver_many_prepared(
            &self,
            emails: &[PreparedEmail],
        ) -> Result<Vec<DeliveryResult>, MailError> {
            self.inner.deliver_many_prepared(emails).await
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

    let local = LocalMailer::new();
    let inner = local.clone().with_interceptor(|email: Email| {
        let subject = format!("{}I", email.subject_line());
        Ok(email.subject(subject))
    });
    let outer = CustomForwarder {
        inner: inner.clone(),
    }
    .with_interceptor(|email: Email| {
        let subject = format!("{}O", email.subject_line());
        Ok(email.subject(subject))
    });

    let prepared_single = inner
        .prepare_email(
            Email::new()
                .from("sender@example.com")
                .to("recipient@example.com")
                .subject("Hi"),
            None,
        )
        .unwrap();
    outer.deliver_prepared(&prepared_single).await.unwrap();

    let prepared_batch = vec![
        inner
            .prepare_email(
                Email::new()
                    .from("sender@example.com")
                    .to("one@example.com")
                    .subject("Hi"),
                None,
            )
            .unwrap(),
        inner
            .prepare_email(
                Email::new()
                    .from("sender@example.com")
                    .to("two@example.com")
                    .subject("Hi"),
                None,
            )
            .unwrap(),
    ];
    outer.deliver_many_prepared(&prepared_batch).await.unwrap();

    let subjects: Vec<String> = local
        .emails()
        .into_iter()
        .map(|stored| stored.email.subject_line().to_string())
        .collect();
    assert_eq!(subjects, vec!["HiIO", "HiIO", "HiIO"]);
}

/// `WithInterceptor`, `PrepareContext`, and `PreparedEmail` do not leak internal
/// interceptor IDs in `Debug` output, and callers cannot use `PrepareContext`
/// to bypass a rejecting interceptor.
#[tokio::test]
async fn prepare_context_is_unforgeable_and_debug_omits_interceptor_ids() {
    #[derive(Debug)]
    struct DebugMailer;

    #[cfg_attr(
        all(target_family = "wasm", target_os = "unknown"),
        async_trait(?Send)
    )]
    #[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
    impl Mailer for DebugMailer {
        async fn deliver_prepared(
            &self,
            email: &PreparedEmail,
        ) -> Result<DeliveryResult, MailError> {
            email.ensure_provider(self.provider_name())?;
            Ok(DeliveryResult::new("ok"))
        }

        fn provider_name(&self) -> &'static str {
            "debug_mailer"
        }
    }

    #[derive(Debug)]
    struct RejectBlocked;

    impl Interceptor for RejectBlocked {
        fn intercept(&self, email: Email) -> Result<Email, MailError> {
            if email.subject_line().contains("BLOCKED") {
                return Err(MailError::SendError("blocked by interceptor".into()));
            }
            Ok(email)
        }
    }

    let mailer = DebugMailer.with_interceptor(RejectBlocked);
    let wrapper_debug = format!("{mailer:?}");
    assert!(!wrapper_debug.contains("marker_id"), "{wrapper_debug}");
    assert!(
        !wrapper_debug.chars().any(|c| c.is_ascii_digit()),
        "Debug output must not leak numeric marker_id: {wrapper_debug}"
    );
    assert!(wrapper_debug.contains("WithInterceptor"), "{wrapper_debug}");
    assert!(wrapper_debug.contains("RejectBlocked"), "{wrapper_debug}");

    let allowed = Email::new()
        .from("sender@example.com")
        .to("recipient@example.com")
        .subject("Allowed");
    let prepared_allowed = mailer.prepare_email(allowed, None).unwrap();
    let prepared_debug = format!("{prepared_allowed:?}");
    assert!(
        !prepared_debug.contains("applied_interceptors"),
        "{prepared_debug}"
    );

    let default_from = Address::new("default@example.com");
    let blocked = Email::new().to("recipient@example.com").subject("BLOCKED");
    let ctx = PrepareContext::new(blocked.clone(), Some(default_from.clone()));
    assert_eq!(ctx.email().subject_line(), "BLOCKED");
    assert_eq!(ctx.default_from(), Some(&default_from));

    let ctx_debug = format!("{ctx:?}");
    assert!(!ctx_debug.contains("applied_interceptors"), "{ctx_debug}");

    let (email, from) = ctx.into_parts();
    let rebuilt = PrepareContext::new(email, from);
    let err = mailer.prepare_with_context(rebuilt).unwrap_err();
    assert!(matches!(err, MailError::SendError(ref msg) if msg == "blocked by interceptor"));

    let fresh_prepared = PreparedEmail::with_default_from(blocked, Some(default_from)).unwrap();
    let deliver_err = mailer.deliver_prepared(&fresh_prepared).await.unwrap_err();
    assert!(
        matches!(deliver_err, MailError::SendError(ref msg) if msg == "blocked by interceptor")
    );
}
