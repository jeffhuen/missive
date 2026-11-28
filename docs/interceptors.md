# Interceptors

Interceptors allow you to modify or block emails before they are sent to a provider.

## Overview

An interceptor sits between your code and the mailer, transforming every email that passes through:

```
Email → Interceptor → Mailer → Provider
```

## Use Cases

### Redirect emails in development

Prevent accidentally emailing real users during development:

```rust
use missive::{Address, Email, EmailClient, InterceptorExt};
use missive::providers::ResendMailer;

let mailer = ResendMailer::new(api_key)
    .with_interceptor(|email: Email| {
        Ok(email
            .put_to(vec![Address::new("[email protected]")])
            .put_cc(vec![])
            .put_bcc(vec![]))
    });
let client = EmailClient::new(mailer)
    .with_default_from("noreply@example.com");

// All emails now go to the test address
client.deliver(email).await?;
```

### Add tracking headers

Inject correlation IDs or debug info into every email:

```rust
let mailer = ResendMailer::new(api_key)
    .with_interceptor(|email: Email| {
        Ok(email.header("X-Request-ID", get_request_id()))
    });
```

### Block emails to certain domains

Prevent sending to competitors or restricted addresses:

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

### Multi-tenant branding

Automatically add tenant-specific footers:

```rust
struct TenantBranding {
    tenant_id: String,
    footer_html: String,
}

impl Interceptor for TenantBranding {
    fn intercept(&self, email: Email) -> Result<Email, MailError> {
        let html = email.html_body_content()
            .map(|h| format!("{}\n{}", h, self.footer_html));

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

## API Reference

### `Interceptor` trait

```rust
pub trait Interceptor: Send + Sync {
    /// Transform an email before delivery.
    ///
    /// Return `Ok(email)` to continue with the (possibly modified) email.
    /// Return `Err(...)` to block the email from being sent.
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

Any closure matching `Fn(Email) -> Result<Email, MailError>` automatically implements `Interceptor`:

```rust
mailer.with_interceptor(|email| Ok(email.header("X-Foo", "bar")))
```

## Chaining Interceptors

Multiple interceptors can be chained:

```rust
let mailer = ResendMailer::new(api_key)
    .with_interceptor(AddTrackingHeaders)
    .with_interceptor(ValidateRecipients)
    .with_interceptor(AddTenantFooter);
```

All interceptors run once per email in outer-to-inner order before delivery across `EmailClient::deliver`, `EmailClient::deliver_many`, `Mailer::deliver`, `Mailer::deliver_many`, `Mailer::deliver_prepared`, and `Mailer::deliver_many_prepared`.

When you deliver a `PreparedEmail` that was already prepared by part of a shared interceptor stack (for example, prepared with `Inner` and then delivered through `Outer(Inner)`), already-applied interceptors are not re-run. Only the missing interceptors run in outer-to-inner order, while earlier transformations stay in their original order (for example, `Inner` appends `"I"` during preparation and `Outer` appends `"O"` during delivery, producing `"HiIO"` instead of `"HiOI"`).

## Best Practices

### Keep interceptors independent

Each interceptor should do one thing and not depend on other interceptors. If you find yourself writing an interceptor that checks for a header added by another interceptor, consolidate them into one:

```rust
// Bad: coupled interceptors
.with_interceptor(|e| Ok(e.header("X-Priority", "high")))
.with_interceptor(|e| {
    // Depends on previous interceptor's header
    if e.header_value("X-Priority") == Some("high") {
        Ok(e.header("X-Route", "fast"))
    } else {
        Ok(e)
    }
})

// Good: single interceptor with related logic
.with_interceptor(|e| {
    Ok(e.header("X-Priority", "high")
       .header("X-Route", "fast"))
})
```

### Keep order-sensitive rules in one interceptor

For raw `Email` inputs and freshly constructed `PreparedEmail` values, chained interceptors run in outer-to-inner order (the last `.with_interceptor(...)` added runs first, followed by inner layers, before the underlying mailer prepares and sends the email). When a `PreparedEmail` already passed through an inner subset of the stack, only the missing outer interceptors run on top of the earlier result. Putting coupled rules in a single interceptor avoids ordering surprises in both cases:

```rust
// Bad: order-dependent logic split across interceptors
.with_interceptor(redirect_to_test)  // Must run before block check?
.with_interceptor(block_production)  // Confusing interaction

// Good: clear, self-contained logic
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

### Custom `Mailer` middleware forwarding

If you write a custom `Mailer` wrapper that delegates `prepare_email` and `deliver_prepared` to an inner mailer, also forward `Mailer::prepare_with_context(context: PrepareContext)` to the inner mailer. Forwarding `PrepareContext` preserves crate-internal interceptor tracking state when a `PreparedEmail` prepared by an inner subset of a shared stack is later delivered through an outer wrapper:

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

### One concern per interceptor

Good interceptors are focused and reusable:

- `AddRequestId` - adds X-Request-ID header
- `BlockCompetitors` - prevents sending to competitor domains  
- `DevRedirect` - redirects all emails in development
- `TenantBranding` - adds tenant-specific headers/footers

Each handles one cross-cutting concern independently.

## Interaction with Observers

Interceptors run **before** delivery. Observers run **after** delivery.

```
Email
  → Interceptor (can modify/block)
    → Mailer.deliver()
      → Observer (can only observe result)
```

If an interceptor returns `Err(...)`, the email is not sent and observers are not called.

## When NOT to use Interceptors

For simple cases, modify the email before calling `client.deliver(...)`:

```rust
// This is fine for one-off modifications
let email = email.header("X-Campaign", "welcome");
client.deliver(email).await?;
```

Use interceptors when:
- You want the behavior to apply to **all** emails through a mailer
- You're building reusable components
- You have multiple call sites and want consistent behavior
