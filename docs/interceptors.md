# Interceptors

Interceptors modify or block emails before a mailer sends them.

## Overview

An interceptor wraps a mailer and runs on every email that passes through it:

```
Email -> Interceptor -> Mailer -> Provider
```

## Common patterns

### Redirect emails in development

Route every outgoing message to one development address so real users never receive test mail:

```rust
use missive::{Address, Email, EmailClient, InterceptorExt};
use missive::providers::ResendMailer;

let mailer = ResendMailer::new(api_key)
    .with_interceptor(|email: Email| {
        Ok(email
            .put_to(vec![Address::new("dev@example.com")])
            .put_cc(vec![])
            .put_bcc(vec![]))
    });
let client = EmailClient::new(mailer)
    .with_default_from("noreply@example.com");

client.deliver(email).await?;
```

### Add tracking headers

Attach a correlation ID to every outgoing email:

```rust
let mailer = ResendMailer::new(api_key)
    .with_interceptor(|email: Email| {
        Ok(email.header("X-Request-ID", get_request_id()))
    });
```

### Block restricted domains

Return an error from the interceptor to stop delivery:

```rust
use missive::MailError;

let mailer = ResendMailer::new(api_key)
    .with_interceptor(|email: Email| {
        for recipient in email.to_addresses() {
            if recipient.email().ends_with("@competitor.com") {
                return Err(MailError::SendError(
                    "Cannot send to competitor.com".into()
                ));
            }
        }
        Ok(email)
    });
```

### Add multi-tenant branding

Implement the `Interceptor` trait on a struct when you need configuration state:

```rust
use missive::{Email, Interceptor, MailError};

struct TenantBranding {
    tenant_id: String,
    footer_html: String,
}

impl Interceptor for TenantBranding {
    fn intercept(&self, email: Email) -> Result<Email, MailError> {
        let html = email.html_body_content()
            .map(|h| format!("{h}\n{}", self.footer_html));

        let email = email.header("X-Tenant-ID", &self.tenant_id);
        Ok(match html {
            Some(html) => email.html_body(html),
            None => email,
        })
    }
}

let mailer = ResendMailer::new(api_key)
    .with_interceptor(TenantBranding {
        tenant_id: "acme".into(),
        footer_html: "<p>Sent by Acme Corp</p>".into(),
    });
```

## API reference

### `Interceptor` trait

```rust
pub trait Interceptor: Send + Sync {
    /// Transform an email before delivery.
    ///
    /// Return `Ok(email)` to continue with the modified email.
    /// Return `Err(...)` to block delivery.
    fn intercept(&self, email: Email) -> Result<Email, MailError>;
}
```

### `InterceptorExt::with_interceptor`

```rust
pub trait InterceptorExt: Mailer + Sized {
    /// Wrap this mailer with an interceptor.
    fn with_interceptor<I: Interceptor>(self, interceptor: I) -> WithInterceptor<Self, I>;
}
```

### Closure support

Any closure matching `Fn(Email) -> Result<Email, MailError> + Send + Sync` implements `Interceptor`:

```rust
mailer.with_interceptor(|email| Ok(email.header("X-Foo", "bar")))
```

## Chain multiple interceptors

Chain `.with_interceptor(...)` calls to apply several transformations:

```rust
let mailer = ResendMailer::new(api_key)
    .with_interceptor(AddTrackingHeaders)
    .with_interceptor(ValidateRecipients)
    .with_interceptor(AddTenantFooter);
```

Interceptors run once per email in outer-to-inner order before delivery across `EmailClient::deliver`, `EmailClient::deliver_many`, `Mailer::deliver`, `Mailer::deliver_many`, `Mailer::deliver_prepared`, and `Mailer::deliver_many_prepared`.

If you deliver a `PreparedEmail` that was already prepared by part of a shared stack (for example, prepared with `Inner` and later delivered through `Outer(Inner)`), Missive skips the already-applied interceptors. Only the missing interceptors run in outer-to-inner order, and earlier transformations keep their original order.

## Guidelines

### Keep interceptors independent

Give each interceptor one job that does not depend on headers or mutations added by another interceptor:

```rust
// Avoid: coupled interceptors
.with_interceptor(|e| Ok(e.header("X-Priority", "high")))
.with_interceptor(|e| {
    if e.header_value("X-Priority") == Some("high") {
        Ok(e.header("X-Route", "fast"))
    } else {
        Ok(e)
    }
})

// Prefer: one interceptor holding related rules
.with_interceptor(|e| {
    Ok(e.header("X-Priority", "high")
       .header("X-Route", "fast"))
})
```

### Keep order-sensitive rules in one interceptor

For raw `Email` inputs and freshly prepared messages, chained interceptors run in outer-to-inner order: the last `.with_interceptor(...)` added runs first. When a `PreparedEmail` already passed through an inner subset of the stack, only the missing outer interceptors run on top of that prepared result. Combine order-sensitive rules in one interceptor to avoid ordering surprises in both paths:

```rust
// Avoid: order-dependent checks split across two layers
.with_interceptor(redirect_to_test)
.with_interceptor(block_production)

// Prefer: explicit order in one interceptor
.with_interceptor(|email| {
    if is_development() {
        Ok(email.put_to(vec![test_address()]))
    } else if is_blocked_domain(&email) {
        Err(MailError::SendError("Blocked".into()))
    } else {
        Ok(email)
    }
})
```

### Forward `prepare_with_context` in custom `Mailer` middleware

If you write a custom `Mailer` wrapper that delegates `prepare_email` and `deliver_prepared` to an inner mailer, forward `Mailer::prepare_with_context(context: PrepareContext)` as well. Forwarding `PrepareContext` keeps internal interceptor tracking intact when a `PreparedEmail` prepared by an inner subset of a shared stack is later delivered through an outer wrapper:

```rust
use async_trait::async_trait;
use missive::{
    Address, DeliveryResult, Email, MailError, Mailer, PrepareContext, PreparedEmail,
};

struct LoggingWrapper<M> {
    inner: M,
}

#[async_trait]
impl<M: Mailer> Mailer for LoggingWrapper<M> {
    fn prepare_email(
        &self,
        email: Email,
        default_from: Option<Address>,
    ) -> Result<PreparedEmail, MailError> {
        self.inner.prepare_email(email, default_from)
    }

    fn prepare_with_context(&self, context: PrepareContext) -> Result<PreparedEmail, MailError> {
        self.inner.prepare_with_context(context)
    }

    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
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
```

### Keep one concern per interceptor

Focused interceptors are easier to test and reuse:

- **`AddRequestId`.** Appends an `X-Request-ID` header.
- **`BlockCompetitors`.** Rejects restricted recipient domains.
- **`DevRedirect`.** Routes every email to a development inbox.
- **`TenantBranding`.** Appends tenant headers and HTML footers.

## When to skip interceptors

For one-off changes, modify the `Email` before calling `client.deliver(...)`:

```rust
let email = email.header("X-Campaign", "welcome");
client.deliver(email).await?;
```

Use an interceptor when you want one rule to apply across every call site that shares a mailer.
