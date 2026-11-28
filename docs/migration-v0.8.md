# Migrate from v0.7 to v0.8

Follow this guide to upgrade an application or custom `Mailer` from `missive` `0.7.x` to `0.8.0`.

## Summary of breaking changes

| Area | Change in v0.8.0 | Required action |
| --- | --- | --- |
| Toolchain | Edition `2024` and MSRV `1.96` | Upgrade `rustc` to `1.96` or newer |
| `Address` | Removed `From<&str>` and `From<String>` | Use `Address::parse`, `FromStr`, `TryFrom`, or `Address::new` |
| `PreparedEmail` | Removed `Deref<Target = Email>`, added provider scopes, and tightened serde | Call direct accessors or `as_email()`, call `ensure_provider()`, forward `prepare_with_context()`, and persist raw `Email` |
| Custom headers | `Email::headers()` and JSON `headers` changed to `Vec<(String, String)>` | Update header lookups, convert stored JSON `"headers"` objects to arrays, and remove duplicates for single-value providers |
| Provider validation | `Unsent`, `Brevo` batch, and `provider_options` fail fast on invalid input | Remove unsupported fields, align Brevo batch fields, and fix mistyped JSON options |
| Duplicate recipients | Adapters deduplicate top-level recipients by RFC 5321 rules | Use `unique_recipients()` when inspecting effective delivery targets |
| `MailError` | Added `#[non_exhaustive]` to struct variants and `BatchFailure`, and mapped `wasm32` HTTP transport errors to `SendError` | Add `..` to struct variant matches, use constructor helpers in custom mailers, read `provider_code()`, and match `SendError` for `wasm32` HTTP failures |
| Provider configs | Private fields, `ApiKeyConfig::new(key)`, `SendGridCompression`, `LoggerVerbosity`, `JmapAuthKind` | Use validated constructors, builders, and accessors |
| Timestamps | Replaced `chrono` with `jiff::Timestamp` | Switch `sent_at` and `resend_scheduled_at` callers to `jiff` |
| Templates | Upgraded `askama` to `0.16` | Update `askama` dependency to `0.16` without default features |
| Preview | Removed `preview-axum`, `preview-actix`, `Router`, `reexports`, `local_storage()`; `spawn()` returns `PreviewServerHandle` | Use standalone `preview`, wire `missive::preview::core`, import Axum directly, and handle the `spawn()` return value |
| JMAP | `JmapBuilder::build()` returns `Result` | Propagate or handle `MailError` from `build()` |
| SMTP | Port `465` defaults to implicit TLS and delivery times out after 30s | Adjust explicit TLS or timeout calls where needed |
| Global mailer | `configure` warns on overwrite and `try_configure` fails on conflict | Switch startup guards to `try_configure` or move to `EmailClient` |

## Upgrade Rust to 1.96

`missive` `0.8.0` uses Rust Edition `2024` and declares `rust-version = "1.96"`. Update your local toolchain and CI runners before bumping the dependency:

```toml
[dependencies]
missive = { version = "0.8.0", features = ["resend"] }
```

Your crate does not need to switch to Edition `2024`, but your compiler must be `1.96` or newer.

## Replace infallible `Address` string conversions

`0.8.0` removes `From<&str>` and `From<String>` on `Address` so callers choose explicitly between strict validation and lenient construction.

Before (`0.7.x`):

```rust
use missive::Address;

let addr: Address = "alice@example.com".into();
let owned: Address = String::from("bob@example.com").into();
```

After (`0.8.0`):

```rust
use missive::Address;

// Strict RFC 5321 and RFC 5322 validation:
let addr = Address::parse("alice@example.com")?;
let parsed: Address = "bob@example.com".parse()?;
let checked = Address::try_from("carol@example.com")?;

// Lenient construction when you intentionally defer validation to delivery:
let deferred = Address::new("dave@example.com");
```

Builder methods such as `Email::from("sender@example.com")` and `Email::to("user@example.com")` still accept strings through `ToAddress`, and `PreparedEmail` validates every address before delivery.

## Update `PreparedEmail` reads and custom `Mailer` wrappers

`PreparedEmail` no longer implements `Deref<Target = Email>`. Read fields through its direct accessors or borrow the inner email with `as_email()`.

Before (`0.7.x`):

```rust
use async_trait::async_trait;
use missive::{DeliveryResult, MailError, Mailer, PreparedEmail};

struct CustomMailer;

#[async_trait]
impl Mailer for CustomMailer {
    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        let subject = email.subject_line(); // worked via Deref
        let raw_email: &missive::Email = &*email;
        let _ = (subject, raw_email);
        Ok(DeliveryResult::new("msg-1"))
    }
}
```

After (`0.8.0`):

```rust
use async_trait::async_trait;
use missive::{DeliveryResult, MailError, Mailer, PreparedEmail};

struct CustomMailer;

#[async_trait]
impl Mailer for CustomMailer {
    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let subject = email.subject_line();
        let raw_email = email.as_email();
        let _ = (subject, raw_email);
        Ok(DeliveryResult::new("msg-1"))
    }

    async fn deliver_many_prepared(
        &self,
        emails: &[PreparedEmail],
    ) -> Result<Vec<DeliveryResult>, MailError> {
        PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
        let mut results = Vec::with_capacity(emails.len());
        for email in emails {
            results.push(self.deliver_prepared(email).await?);
        }
        Ok(results)
    }

    fn provider_name(&self) -> &'static str {
        "custom"
    }
}
```

Call `email.ensure_provider(self.provider_name())?` at the start of `deliver_prepared` and `PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?` at the start of any overridden `deliver_many_prepared`. That check blocks messages prepared with another provider's relaxed rules, such as SendGrid custom personalizations or Brevo template senders.

If you maintain custom `Mailer` middleware that wraps an inner `Mailer`, forward `prepare_with_context` so interceptor tracking state stays intact across partial stacks:

```rust
use async_trait::async_trait;
use missive::{
    Address, DeliveryResult, Email, MailError, Mailer, PrepareContext, PreparedEmail,
};

struct LoggingMiddleware<M> {
    inner: M,
}

#[async_trait]
impl<M: Mailer> Mailer for LoggingMiddleware<M> {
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

## Update custom header lookups and duplicate handling

`Email::headers()` now returns `&[(String, String)]` in deterministic insertion order instead of `&HashMap<String, String>`. `EmailListItem.headers` and `AttachmentInfo.headers` in `missive::preview::core` also changed from `HashMap` to `Vec<(String, String)>`.

`Email::header()` appends values instead of overwriting earlier entries with the same name. To replace an existing header, call `Email::replace_header()`.

Before (`0.7.x`):

```rust
use missive::Email;

let email = Email::new()
    .header("X-Trace", "old")
    .header("X-Trace", "new");

let trace = email.headers().get("X-Trace").map(String::as_str);
assert_eq!(trace, Some("new"));
```

After (`0.8.0`):

```rust
use missive::Email;

// Preserve repeated headers in order:
let repeated = Email::new()
    .header("X-Tag", "first")
    .header("X-Tag", "second");
let tags: Vec<&str> = repeated.header_values("x-tag").collect();
assert_eq!(tags, vec!["first", "second"]);

// Replace an existing header (ASCII case-insensitive):
let replaced = Email::new()
    .header("X-Trace", "old")
    .replace_header("X-Trace", "new");
assert_eq!(replaced.header_value("x-trace"), Some("new"));
```

Check your header usage against your provider's wire rules:

- **Multi-value providers** (Postmark, SocketLabs, Mailgun, Amazon SES for repeatable headers, and JMAP via `header:<name>:all`) emit repeated headers in order. Amazon SES rejects duplicate AWS-restricted single-occurrence headers, and JMAP rejects top-level `Content-*` headers, collisions with emitted structured fields, and duplicate RFC 5322 or RFC 8621 singleton headers with `MailError::UnsupportedFeature`.
- **Single-value providers** (Resend, SendGrid, Brevo, Mailjet, Mailtrap, SMTP, Proton Bridge, and Gmail) emit unique headers in insertion order and reject ASCII case-insensitive duplicate header names with `MailError::UnsupportedFeature` before delivery.

### Convert stored JSON payloads and `PreparedEmail` serialization

`0.7.0` serialized `Email.headers` (and the nested `email.headers` field inside `PreparedEmail`) as a JSON object (`{}` or `{"X-Key": "val"}`). `0.8.0` deserializes `Vec<(String, String)>` (`[]` or `[["X-Key", "val"]]`), so existing JSON queues, fixtures, or database rows containing `"headers": {}` or `"headers": {"X-Key": "val"}` fail to load until converted.

Before (`0.7.0` JSON):

```json
{
  "headers": {
    "X-Request-ID": "req-123"
  }
}
```

After (`0.8.0` JSON):

```json
{
  "headers": [
    ["X-Request-ID", "req-123"]
  ]
}
```

Convert empty `"headers": {}` objects to `"headers": []` as well.

`PreparedEmail` also enforces validation on `Deserialize` and rejects `Serialize` when the message is provider-scoped (such as SendGrid custom `personalizations` without top-level `to`, or Brevo `"TEMPLATE"` senders). If you persist outgoing messages in a database or job queue, serialize raw `Email` values and call `mailer.prepare_email(email, default_from)` after loading them.

## Fix rejected provider options and unsupported features

`0.8.0` replaces silent drops with explicit errors before network I/O across providers:

- **`UnsentMailer` attachments and custom headers.** `0.7.0` silently ignored attachments and custom headers on `UnsentMailer`. `0.8.0` rejects both with `MailError::UnsupportedFeature`. Strip attachments and custom headers before calling `UnsentMailer`, or switch to a provider that supports them.
- **`BrevoMailer` batch delivery.** `deliver_many` now rejects batches with `MailError::UnsupportedFeature` when an email after the first specifies a differing effective sender or `sender_id`, attachments differing from the first email, differing `tags`, or differing `schedule_at`. Group batches by shared sender, attachments, tags, and schedule time, or deliver differing messages individually.
- **Typed `provider_options` validation across all nine adapters.** Resend, SendGrid, Postmark, Brevo, Mailgun, Amazon SES, Mailtrap, Mailjet, and SocketLabs now validate JSON option value types and nested schemas and return `MailError::BuildError` on mistyped values instead of silently ignoring them.

Fix common mistyped `provider_options` shapes:

```rust
use missive::Email;
use missive::providers::ResendEmailExt;
use serde_json::json;

// Resend tags: prefer ResendEmailExt, or pass an array of {name, value} string objects
let resend = Email::new()
    .from("sender@example.com")
    .to("user@example.com")
    .subject("Welcome")
    .resend_tag("category", "welcome");

// SendGrid personalizations: pass a non-empty array of personalization objects
let sendgrid = Email::new()
    .from("sender@example.com")
    .subject("Welcome")
    .provider_option("personalizations", json!([
        {"to": [{"email": "user@example.com"}], "subject": "Custom subject"}
    ]));

// Postmark metadata: map keys to strings (not numbers or booleans)
let postmark = Email::new()
    .from("sender@example.com")
    .to("user@example.com")
    .subject("Welcome")
    .provider_option("metadata", json!({"user_id": "123", "plan": "pro"}));

// Mailgun template_options: pass string version, scalar flags, and object or string variables
let mailgun = Email::new()
    .from("sender@example.com")
    .to("user@example.com")
    .subject("Welcome")
    .provider_option("template_name", "welcome-template")
    .provider_option("template_options", json!({
        "version": "v2",
        "text": "yes",
        "variables": {"name": "Alice"}
    }));
```

## Account for duplicate-recipient deduplication

When adapters deliver using top-level `to`, `cc`, and `bcc` fields, `0.8.0` deduplicates recipients by RFC 5321 mailbox identity with `To > Cc > Bcc` precedence. The local part is compared as-is (case-sensitive), and the domain is converted to ASCII Punycode and compared ASCII case-insensitively.

`Email::all_recipients()` still returns every added recipient including duplicates. Call `Email::unique_recipients()` or `PreparedEmail::unique_recipients()` to inspect the effective delivery list:

```rust
use missive::Email;

let email = Email::new()
    .to("alice@example.com")
    .cc("alice@Example.COM")
    .bcc("bob@example.com");

let unique: Vec<&str> = email
    .unique_recipients()
    .into_iter()
    .map(|addr| addr.email())
    .collect();
assert_eq!(unique, vec!["alice@example.com", "bob@example.com"]);
```

Provider-specific recipient overrides such as SendGrid custom `personalizations` are not rewritten by this rule.

## Update `MailError` pattern matches and error construction

`MailError::ProviderError`, `MailError::AttachmentReadError`, and the new `MailError::BatchFailure` struct variants are marked `#[non_exhaustive]`. Add `..` to every struct pattern match.

HTTP adapters now redact raw response bodies from `MailError::ProviderError.message` and populate the structured `code` field from per-provider allowlists. Read `err.provider_code()` instead of parsing error strings.

Before (`0.7.x`):

```rust
use missive::MailError;

match result {
    Err(MailError::ProviderError { provider, message, status }) => {
        tracing::error!(provider, ?status, %message, "provider failed");
    }
    Err(MailError::AttachmentReadError { path, source }) => {
        tracing::error!(%path, %source, "attachment failed");
    }
    _ => {}
}
```

After (`0.8.0`):

```rust
use missive::MailError;

match result {
    Err(ref err @ MailError::ProviderError { provider, ref message, status, .. }) => {
        let code = err.provider_code();
        tracing::error!(provider, ?status, ?code, %message, "provider failed");
    }
    Err(MailError::AttachmentReadError { path, source, .. }) => {
        tracing::error!(%path, %source, "attachment failed");
    }
    Err(MailError::BatchFailure { provider, failed, total, results, .. }) => {
        tracing::error!(provider, failed, total, "batch partially failed");
        for (index, outcome) in results.iter().enumerate() {
            if let Err(item_err) = outcome {
                tracing::error!(index, kind = item_err.kind(), "batch item failed");
            }
        }
    }
    _ => {}
}
```

Because `ProviderError` and `AttachmentReadError` are `#[non_exhaustive]`, external crates can no longer construct them with struct literals. In custom `Mailer` implementations, construct provider errors with `MailError::provider()`, `MailError::provider_with_status()`, or `MailError::provider_with_code()`. There is no public constructor for `MailError::AttachmentReadError`, so return `MailError::AttachmentError(...)` for custom attachment failures:

```rust
use missive::MailError;

let basic = MailError::provider("custom", "request rejected");
let with_status = MailError::provider_with_status("custom", "request rejected (HTTP 502)", 502);
let with_code = MailError::provider_with_code(
    "custom",
    "rate_limit_exceeded",
    "[rate_limit_exceeded] request rejected (HTTP 429)",
    Some(429),
);
let attachment_err = MailError::AttachmentError("attachment exceeds custom adapter limit".into());
```

### Handle `wasm32` HTTP transport errors and redacted `Debug` output

On `wasm32-unknown-unknown`, `From<reqwest::Error> for MailError` now returns `MailError::SendError` with a static redacted message and no retained JavaScript error source. This prevents browser Fetch `TypeError` exceptions from exposing credential-bearing URLs through `Display`, `Debug`, or `Error::source()`.

If your `wasm32` application matches `MailError::HttpError` to catch network or timeout failures, match `MailError::SendError` instead or inspect `err.kind()`. Native targets still return `MailError::HttpError`, with request URLs stripped through `reqwest::Error::without_url()`.

`0.8.0` also narrows `Debug` output on envelope types. `PreparedEmail` and `PrepareContext` format non-sensitive metadata counts and flags without recipient addresses or raw option values, and `Email` redacts sensitive `provider_options` keys such as `security_token`. Update tests or diagnostics that assert on raw `Debug` strings to read explicit accessors instead.

## Construct provider configs through validated builders

All fields on `ApiKeyConfig`, `ResendConfig`, `SmtpConfig`, `MailgunConfig`, `AmazonSesConfig`, `MailtrapConfig`, `MailjetConfig`, `SocketLabsConfig`, `ProtonBridgeConfig`, and `JmapConfig` are now private. Construct them through `new()` (or `with_basic_auth()` and `with_bearer_token()` on `JmapConfig`), configure optional settings through `with_*` methods, and read non-secret fields through accessors. `ApiKeyConfig::new` now takes only `(api_key)` instead of `(api_key_name, api_key)`.

Before (`0.7.x`):

```rust
use missive::{
    ApiKeyConfig, JmapAuthConfig, JmapConfig, MailerConfig, ResendConfig, SmtpConfig,
};
use missive::providers::{LoggerMailer, SendGridMailer, TlsMode};

let postmark = ApiKeyConfig::new("POSTMARK_API_KEY", "pm_test")?;
let sendgrid_cfg = ApiKeyConfig {
    api_key: "SG.test".into(),
};
let resend = ResendConfig {
    api_key: "re_test".into(),
};
let smtp = SmtpConfig {
    host: "smtp.example.com".into(),
    port: 587,
    username: Some("user".into()),
    password: Some("pass".into()),
    tls: TlsMode::StartTls,
};
let jmap = JmapConfig {
    url: "https://jmap.example.com".into(),
    auth: JmapAuthConfig::BearerToken("tok".into()),
};
let sendgrid = SendGridMailer::new("SG.key").compress(true);
let logger = LoggerMailer::new().log_full(true);
let logger_cfg = MailerConfig::Logger { full: true };
```

After (`0.8.0`):

```rust
use std::time::Duration;

use missive::{
    ApiKeyConfig, JmapAuthKind, JmapConfig, LoggerVerbosity, MailerConfig, ResendConfig,
    SmtpConfig,
};
use missive::providers::{LoggerMailer, SendGridCompression, SendGridMailer, TlsMode};

let postmark = ApiKeyConfig::new("pm_test")?;
let sendgrid_cfg = ApiKeyConfig::new("SG.test")?;
let resend = ResendConfig::new("re_test")?;
// Optionally override the API endpoint when testing or using a proxy:
let resend_custom = ResendConfig::new("re_test")?
    .with_base_url("https://api.resend.com");
let smtp = SmtpConfig::new("smtp.example.com", 587)?
    .with_credentials("user", "pass")?
    .with_tls(TlsMode::StartTls)
    .with_timeout(Some(Duration::from_secs(15)));
let jmap = JmapConfig::with_bearer_token("https://jmap.example.com", "tok")?;
assert_eq!(jmap.auth_kind(), JmapAuthKind::BearerToken);

let sendgrid = SendGridMailer::new("SG.key").with_gzip();
let sendgrid_explicit = SendGridMailer::new("SG.key")
    .compression(SendGridCompression::Gzip);

let logger = LoggerMailer::new().verbosity(LoggerVerbosity::Full);
let logger_cfg = MailerConfig::Logger {
    verbosity: LoggerVerbosity::Full,
};
```

`src/lib.rs` also replaced `pub use config::*;` with explicit feature-gated re-exports. Import provider configs directly from `missive::*` when their feature is enabled.

## Switch timestamps from `chrono` to `jiff::Timestamp`

`StoredEmail::sent_at` and `ResendEmailExt::resend_scheduled_at` now use `jiff::Timestamp` instead of `chrono::DateTime<chrono::Utc>`.

Before (`0.7.x`):

```rust
use chrono::{Duration, Utc};
use missive::Email;
use missive::providers::ResendEmailExt;

let email = Email::new()
    .to("user@example.com")
    .subject("Reminder")
    .resend_scheduled_at(Utc::now() + Duration::hours(1));
```

After (`0.8.0`):

```rust
use jiff::{SignedDuration, Timestamp};
use missive::Email;
use missive::providers::ResendEmailExt;

let email = Email::new()
    .to("user@example.com")
    .subject("Reminder")
    .resend_scheduled_at(Timestamp::now() + SignedDuration::from_hours(1));
```

## Upgrade `askama` to `0.16`

If you enable `features = ["templates"]`, update your application's `askama` dependency to `0.16` and disable its default features:

```toml
[dependencies]
missive = { version = "0.8.0", features = ["resend", "templates"] }
askama = { version = "0.16", default-features = false, features = ["std", "derive"] }
```

Disabling default features skips Askama's optional `config` feature and avoids pulling in the unmaintained `basic-toml` crate (`RUSTSEC-2026-0374`). Add `"urlencode"` to Askama's feature list if your templates use the `urlencode` filter.

## Replace `preview-axum`, `preview-actix`, and `local_storage()`

`0.8.0` removes the `preview-axum` and `preview-actix` features (`missive::preview::Router`, `missive::preview::reexports`, `mailbox_router`, `mailbox_router_with_config`, `ActixAppState`, and `actix_configure`) and removes the deprecated `missive::local_storage()` function. The `full` bundle now enables standalone `preview`. If your code imported `Router`, `Body`, `Request`, or `StatusCode` through `missive::preview::Router` or `missive::preview::reexports`, import those types directly from `axum`.

Create `LocalMailer` explicitly and pass `mailer.storage()` to `PreviewServer` for a zero-framework preview server. `PreviewServer::spawn()` now returns `PreviewServerHandle` instead of `()`:

Before (`0.7.x`):

```rust
use missive::preview::{PreviewServer, Router, mailbox_router};
use missive::providers::LocalMailer;

let mailer = LocalMailer::new();
let app = Router::new().nest("/mailbox", mailbox_router(mailer.storage()));

// Standalone spawn returned () in 0.7.x:
fn start_preview(storage: std::sync::Arc<missive::MemoryStorage>) -> std::io::Result<()> {
    Ok(PreviewServer::new("127.0.0.1:3025", storage)?.spawn())
}
```

After (`0.8.0`):

```rust
use missive::EmailClient;
use missive::preview::PreviewServer;
use missive::providers::LocalMailer;

let mailer = LocalMailer::new();
let storage = mailer.storage();
let client = EmailClient::new(mailer)
    .with_default_from("noreply@example.com");

// Bind the handle to shut down cleanly on exit:
let handle = PreviewServer::new("127.0.0.1:3025", storage.clone())?.spawn();
handle.shutdown()?;

// Or add a trailing semicolon to detach in fire-and-forget helpers:
fn start_preview(storage: std::sync::Arc<missive::MemoryStorage>) -> std::io::Result<()> {
    PreviewServer::new("127.0.0.1:3025", storage)?.spawn();
    Ok(())
}
```

If you need preview routes mounted inside an existing Axum, Actix-web, or other HTTP server, wire handlers directly to the public functions in `missive::preview::core` (`list_emails`, `render_index`, `get_email`, `get_email_html`, `get_attachment`, `delete_email`, `clear_emails`, `safe_content_type`, and `content_disposition_attachment`). See [Mailbox preview](./preview.md#custom-web-framework-integration) for route mappings.

## Handle fallible `JmapBuilder::build()`

`JmapBuilder::build()` now validates credentials and returns `Result<JmapMailer, MailError>` instead of `JmapMailer`.

Before (`0.7.x`):

```rust
use missive::providers::JmapMailer;

let mailer = JmapMailer::new("https://jmap.example.com")
    .credentials("user", "pass")
    .build();
```

After (`0.8.0`):

```rust
use missive::providers::JmapMailer;

let mailer = JmapMailer::new("https://jmap.example.com")
    .credentials("user", "pass")
    .build()?;
```

## Review SMTP port 465 defaults and timeouts

In `0.8.0`, `SmtpMailer::new(host, 465)` and `SmtpConfig::new(host, 465)` default to implicit TLS (`TlsMode::Tls`) per RFC 8314 instead of STARTTLS. All other ports still default to `TlsMode::StartTls`.

SMTP delivery also applies a 30-second timeout by default. Override or disable it on the builder or config when you need a different budget:

```rust
use std::time::Duration;
use missive::providers::{SmtpMailer, TlsMode};

let implicit_tls = SmtpMailer::new("smtp.example.com", 465)
    .credentials("user", "pass")
    .timeout(Duration::from_secs(10))
    .build()?;

let custom_starttls = SmtpMailer::new("smtp.example.com", 465)
    .tls(TlsMode::StartTls)
    .no_timeout()
    .build()?;
```

## Guard global mailer initialization with `try_configure`

If your application still uses the legacy global delivery facade, `missive::configure()` and `missive::configure_arc()` now emit a `tracing::warn!` event naming both the old and new providers when overwriting an existing mailer.

Use `missive::try_configure()` or `missive::try_configure_arc()` when duplicate initialization should return `MailError::Configuration` instead of silently replacing the mailer:

```rust
use missive::providers::LocalMailer;

missive::try_configure(LocalMailer::new())?;
```

For independent mailers without shared process state, prefer `EmailClient::new(mailer)`.
