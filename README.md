# Missive

Compose, deliver, test, and preview emails in Rust.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/jeffhuen/missive/main/docs/images/preview-dark.webp">
  <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/jeffhuen/missive/main/docs/images/preview-light.webp">
  <img alt="Mailbox preview UI" src="https://raw.githubusercontent.com/jeffhuen/missive/main/docs/images/preview-dark.webp">
</picture>

Missive ships adapters for Amazon SES, Brevo, Gmail, JMAP, Mailgun, Mailjet, Mailtrap, Postmark, Proton Bridge, Resend, SendGrid, SMTP, SocketLabs, and Unsent. For local development and testing, it includes an in-memory mailbox, a standalone web preview server, and a tracing logger provider.

## Requirements

Rust 1.96 or newer (Edition 2024).

## Quick start

Create an `EmailClient` with your provider and pass it through your application state:

```rust
use missive::{Email, EmailClient};
use missive::providers::ResendMailer;

let mailer = ResendMailer::new(std::env::var("RESEND_API_KEY")?);
let client = EmailClient::new(mailer)
    .with_default_from("noreply@example.com");

let email = Email::new()
    .to("user@example.com")
    .subject("Welcome!")
    .text_body("Thanks for signing up.");

client.deliver(email).await?;
```

`EmailClient` is the primary API. The legacy `deliver(&email)` global facade remains available for small applications and backward compatibility.

To load provider settings from environment variables explicitly at startup, call `EmailClient::from_env()`:

```rust
let client = EmailClient::from_env()?;
```

## Installation

Add Missive to your `Cargo.toml` and enable the feature for your email provider:

```toml
[dependencies]
missive = { version = "0.8.0", features = ["resend"] }
```

See [Feature flags](#feature-flags) for all available features.

## Providers

Missive supports these providers:

| Provider | Feature | Environment variables |
|----------|---------|----------------------|
| SMTP | `smtp` | `SMTP_HOST`, `SMTP_PORT`, `SMTP_USERNAME`, `SMTP_PASSWORD`, `SMTP_TLS` |
| Resend | `resend` | `RESEND_API_KEY` |
| SendGrid | `sendgrid` | `SENDGRID_API_KEY` |
| Postmark | `postmark` | `POSTMARK_API_KEY` |
| Brevo | `brevo` | `BREVO_API_KEY` |
| Mailgun | `mailgun` | `MAILGUN_API_KEY`, `MAILGUN_DOMAIN`, `MAILGUN_BASE_URL` |
| Mailjet | `mailjet` | `MAILJET_API_KEY`, `MAILJET_SECRET_KEY` |
| Amazon SES | `amazon_ses` | `AWS_REGION`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` |
| Mailtrap | `mailtrap` | `MAILTRAP_API_KEY`, `MAILTRAP_SANDBOX_INBOX_ID` |
| SocketLabs | `socketlabs` | `SOCKETLABS_SERVER_ID`, `SOCKETLABS_API_KEY` |
| Gmail | `gmail` | `GMAIL_ACCESS_TOKEN` |
| JMAP | `jmap` | `JMAP_URL`, `JMAP_USERNAME`, `JMAP_PASSWORD`, or `JMAP_BEARER_TOKEN` |
| Proton Bridge | `protonbridge` | `PROTONBRIDGE_USERNAME`, `PROTONBRIDGE_PASSWORD`, `PROTONBRIDGE_HOST`, `PROTONBRIDGE_PORT` |
| Unsent | `unsent` | `UNSENT_API_KEY` |
| Local | `local` | None |
| Logger | Always available | None |

Select a provider explicitly with `EMAIL_PROVIDER`:

```bash
EMAIL_PROVIDER=sendgrid
```

## Feature flags

Missive gates each provider behind a Cargo feature so your binary compiles only the adapters you enable. No features are enabled by default.

### Single provider

To compile only one provider, enable just that feature:

```toml
[dependencies]
missive = { version = "0.8.0", features = ["resend"] }
```

```bash
RESEND_API_KEY=re_xxxxx
# EMAIL_PROVIDER is auto-detected when only one provider key is set
```

`reqwest`'s `multipart` feature is enabled only when you enable `mailgun`.

### Multiple providers

To switch providers by environment without recompiling, enable each feature you need:

```toml
[dependencies]
missive = { version = "0.8.0", features = ["smtp", "resend", "local"] }
```

Then configure each environment in `.env`:

```bash
# Development: local in-memory mailer
EMAIL_PROVIDER=local
EMAIL_FROM=noreply@example.com
```

```bash
# Staging: Resend
EMAIL_PROVIDER=resend
EMAIL_FROM=noreply@example.com
RESEND_API_KEY=re_test_xxx
```

```bash
# Production: SMTP
EMAIL_PROVIDER=smtp
EMAIL_FROM=noreply@example.com
SMTP_HOST=mail.example.com
SMTP_USERNAME=apikey
SMTP_PASSWORD=your-api-key
SMTP_TLS=starttls
```

### Auto-detection

When `EMAIL_PROVIDER` is unset, `EmailClient::from_env()` and `MailerConfig::from_env()` pick a provider using three checks:

1. **Available credentials.** Missive checks provider environment variables such as `RESEND_API_KEY` and `SENDGRID_API_KEY`.
2. **Compiled features.** Missive checks only providers whose Cargo feature is enabled.
3. **Local fallback.** If `local` is enabled and no provider credentials are set, Missive selects `local`.

Auto-detection checks providers in this order: Resend, SendGrid, Postmark, Unsent, Brevo, Mailgun, Amazon SES, Mailtrap, Mailjet, SocketLabs, Gmail, Proton Bridge, JMAP, SMTP, and Local.

Set `EMAIL_PROVIDER` explicitly when:

- Multiple providers are enabled and you want to pick one directly.
- You want to override auto-detection.
- You want `logger` or `logger_full`, which require no credentials.

### Feature bundles

```toml
# Development bundle: local + standalone preview server
missive = { version = "0.8.0", features = ["dev"] }

# Broad bundle: all providers + local + templates + preview
missive = { version = "0.8.0", features = ["full"] }
```

The `full` bundle excludes `metrics`. Enable `metrics` explicitly when you want Prometheus counters and histograms.

### WebAssembly

Missive supports `wasm32-unknown-unknown` for browser, worker, and edge runtimes when you enable the `wasm` marker feature with a WASM-compatible provider:

```toml
[dependencies]
missive = { version = "0.8.0", default-features = false, features = ["wasm", "resend"] }
```

Build for the WASM target:

```bash
rustup target add wasm32-unknown-unknown
cargo check --target wasm32-unknown-unknown --no-default-features --features "wasm,resend"
```

The `wasm` feature is an explicit opt-in marker for Cargo configuration and documentation. Target-specific dependency wiring comes from `--target wasm32-unknown-unknown`.

WASM-compatible providers: `resend`, `unsent`, `postmark`, `sendgrid`, `brevo`, `amazon_ses`, `mailtrap`, `mailjet`, `socketlabs`, `jmap`, `local`, and the always-available logger provider. HTTP providers use `reqwest`'s WASM Fetch backend without pulling in Tokio.

Native-only features on `wasm32-unknown-unknown`: `smtp`, `gmail`, `protonbridge`, `mailgun`, and `preview`. The `dev` and `full` bundles are native-only because they include native-only features.

Because `wasm32-unknown-unknown` has no process environment, `EmailClient::from_env()` and the global auto-configuration path return `MailError::UnsupportedFeature`. Construct the provider directly or pass runtime bindings through `EmailClient::from_env_with`:

```rust
use missive::{Email, EmailClient};
use missive::providers::ResendMailer;

let client = EmailClient::new(ResendMailer::new(resend_api_key))
    .with_default_from("noreply@example.com");

client.deliver(
    Email::new()
        .to("user@example.com")
        .subject("Welcome")
        .text_body("Hello from WASM"),
).await?;
```

```rust
use missive::EmailClient;

let client = EmailClient::from_env_with(|key| match key {
    "EMAIL_PROVIDER" => Some("resend".to_string()),
    "RESEND_API_KEY" => Some(resend_api_key.clone()),
    "EMAIL_FROM" => Some("noreply@example.com".to_string()),
    _ => None,
})?;
```

Byte-backed attachments (`Attachment::from_bytes`) work in WASM. Path-based attachment methods return `MailError::UnsupportedFeature`. HTTP transport failures on `wasm32-unknown-unknown` return redacted `MailError::SendError` values with no retained JavaScript error source so browser Fetch exceptions cannot expose URL credentials.

### Available features

| Feature | Description |
|---------|-------------|
| `wasm` | Marker feature for `wasm32-unknown-unknown` builds; pair with a supported provider |
| `smtp` | SMTP provider via `lettre` |
| `resend` | Resend API provider |
| `sendgrid` | SendGrid API provider with optional gzip request compression |
| `postmark` | Postmark API provider |
| `brevo` | Brevo API provider (formerly Sendinblue) |
| `mailgun` | Mailgun API provider (enables `reqwest/multipart`) |
| `mailjet` | Mailjet API provider |
| `amazon_ses` | Amazon SES API provider with SigV4 signing |
| `mailtrap` | Mailtrap API provider |
| `socketlabs` | SocketLabs Injection API provider |
| `gmail` | Gmail API provider (OAuth2) |
| `jmap` | JMAP (RFC 8621) provider for Stalwart, Fastmail, Cyrus, and compatible servers |
| `protonbridge` | Proton Mail via local Proton Bridge |
| `unsent` | Unsent API provider |
| `local` | `LocalMailer`, `MemoryStorage`, and test assertion helpers |
| `preview` | Standalone `tiny_http` preview server and public `preview::core` helpers; enables `local` |
| `templates` | Askama `0.16` template integration |
| `metrics` | Prometheus-style counters and histograms via `metrics` |
| `dev` | Enables `local` and `preview` |
| `full` | Enables all providers, `local`, `templates`, and `preview`; excludes `metrics` |

## Environment variables

### Global settings

| Variable | Description | Default |
|----------|-------------|---------|
| `EMAIL_PROVIDER` | Provider name; auto-detected when unset | Auto |
| `EMAIL_FROM` | Default sender email | None |
| `EMAIL_FROM_NAME` | Default sender display name | None |

### Provider settings

SMTP variables:

| Variable | Description | Default |
|----------|-------------|---------|
| `SMTP_HOST` | SMTP server hostname | Required |
| `SMTP_PORT` | SMTP server port | `587` |
| `SMTP_USERNAME` | SMTP username (requires `SMTP_PASSWORD`) | Optional |
| `SMTP_PASSWORD` | SMTP password (requires `SMTP_USERNAME`) | Optional |
| `SMTP_TLS` | TLS mode: `starttls`, `tls`, or `none`; `opportunistic` is rejected | `tls` on port `465`, `starttls` otherwise |

API and bridge provider variables:

| Variable | Provider |
|----------|----------|
| `RESEND_API_KEY` | Resend |
| `SENDGRID_API_KEY` | SendGrid |
| `POSTMARK_API_KEY` | Postmark |
| `UNSENT_API_KEY` | Unsent |
| `BREVO_API_KEY` | Brevo |
| `MAILGUN_API_KEY`, `MAILGUN_DOMAIN`, `MAILGUN_BASE_URL` | Mailgun |
| `MAILJET_API_KEY`, `MAILJET_SECRET_KEY` | Mailjet |
| `AWS_REGION`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` | Amazon SES |
| `MAILTRAP_API_KEY`, `MAILTRAP_SANDBOX_INBOX_ID` | Mailtrap |
| `SOCKETLABS_SERVER_ID`, `SOCKETLABS_API_KEY` | SocketLabs |
| `GMAIL_ACCESS_TOKEN` | Gmail |
| `JMAP_URL`, `JMAP_USERNAME`, `JMAP_PASSWORD` | JMAP basic authentication |
| `JMAP_URL`, `JMAP_BEARER_TOKEN` | JMAP bearer authentication |
| `PROTONBRIDGE_USERNAME`, `PROTONBRIDGE_PASSWORD`, `PROTONBRIDGE_HOST`, `PROTONBRIDGE_PORT` | Proton Bridge |

## Compose emails

### Basic email

```rust
use missive::Email;

let email = Email::new()
    .from("sender@example.com")
    .to("recipient@example.com")
    .subject("Hello!")
    .text_body("Plain text content")
    .html_body("<h1>HTML content</h1>");
```

### Display names

```rust
use missive::Email;

let email = Email::new()
    .from(("Alice Smith", "alice@example.com"))
    .to(("Bob Jones", "bob@example.com"))
    .subject("Meeting tomorrow");
```

### Multiple recipients

```rust
use missive::Email;

let email = Email::new()
    .to("one@example.com")
    .to("two@example.com")
    .cc("cc@example.com")
    .bcc("bcc@example.com")
    .reply_to("replies@example.com");
```

Adapters deduplicate top-level recipients by RFC 5321 mailbox identity with `To > Cc > Bcc` precedence. Call `email.unique_recipients()` to inspect the deduplicated list.

### Custom headers

`Email::header()` appends headers in deterministic insertion order and preserves repeated header names. Call `Email::replace_header()` to replace existing entries matching a header name (ASCII case-insensitively), and read headers via `email.headers()`, `email.header_value()`, or `email.header_values()`.

```rust
use missive::Email;

let email = Email::new()
    .header("X-Tag", "welcome")
    .header("X-Tag", "v2")
    .replace_header("X-Priority", "1");

let tags: Vec<&str> = email.header_values("x-tag").collect();
assert_eq!(tags, vec!["welcome", "v2"]);
assert_eq!(email.header_value("x-priority"), Some("1"));
```

### Provider options

```rust
use jiff::{SignedDuration, Timestamp};
use missive::Email;
use missive::providers::{ResendEmailExt, SendGridCompression, SendGridMailer};
use serde_json::json;

// Resend typed helpers: tags, scheduling, and idempotency
let resend_email = Email::new()
    .to("user@example.com")
    .subject("Welcome")
    .resend_tag("category", "welcome")
    .resend_scheduled_at(Timestamp::now() + SignedDuration::from_hours(1))
    .resend_idempotency_key("welcome-123");

// SendGrid request compression and raw options
let sendgrid = SendGridMailer::new("SG.your-api-key")
    .with_gzip();
let sendgrid_explicit = SendGridMailer::new("SG.your-api-key")
    .compression(SendGridCompression::Gzip);

let sendgrid_email = Email::new()
    .to("user@example.com")
    .subject("Welcome")
    .provider_option("categories", json!(["transactional", "welcome"]))
    .provider_option("tracking_settings", json!({"click_tracking": {"enable": true}}));
```

## Custom recipient types

Implement `ToAddress` for your own types to pass them directly to email builder methods:

```rust
use missive::{Address, Email, ToAddress};

struct User {
    name: String,
    email: String,
}

impl ToAddress for User {
    fn to_address(&self) -> Address {
        Address::with_name(&self.name, &self.email)
    }
}

let user = User {
    name: "Alice".into(),
    email: "alice@example.com".into(),
};
let email = Email::new()
    .to(&user)
    .subject("Welcome!");
```

## Validate email addresses

```rust
use missive::Address;

// Strict RFC 5321 and RFC 5322 validation
let addr = Address::parse("user@example.com")?;
let parsed: Address = "user@example.com".parse()?;
let named = Address::parse_with_name("Alice", "alice@example.com")?;

// Lenient construction (logs a warning for suspicious input; validated at delivery)
let lenient = Address::new("user@example.com");

// International domain names (IDN to Punycode)
let idn = Address::parse("user@例え.jp")?;
let ascii = idn.to_ascii()?;
```

## Attachments

### From bytes

```rust
use missive::{Attachment, Email};

let email = Email::new()
    .to("user@example.com")
    .subject("Your report")
    .attachment(
        Attachment::from_bytes("report.pdf", pdf_bytes)
            .content_type("application/pdf"),
    );
```

### From file

Path-based attachments are native-only. On `wasm32-unknown-unknown`, use `Attachment::from_bytes`.

```rust
use missive::Attachment;

// Eager loading: reads the file immediately
let eager = Attachment::from_path("/path/to/file.pdf")?;

// Lazy loading: reads the file asynchronously at delivery time
let lazy = Attachment::from_path_lazy("/path/to/large-file.zip")?;
```

### Inline attachments

```rust
use missive::{Attachment, Email};

let email = Email::new()
    .html_body(r#"<img src="cid:logo">"#)
    .attachment(
        Attachment::from_bytes("logo.png", png_bytes)
            .inline()
            .content_id("logo"),
    );
```

## Test email delivery

Use `LocalMailer` and `missive::testing` assertions in unit and integration tests:

```rust
use missive::{Email, EmailClient};
use missive::providers::LocalMailer;
use missive::testing::*;

#[tokio::test]
async fn sends_welcome_email() {
    let mailer = LocalMailer::new();
    let client = EmailClient::new(mailer.clone())
        .with_default_from("noreply@example.com");

    let email = Email::new()
        .to("user@example.com")
        .subject("Welcome")
        .text_body("Thanks for signing up.");
    client.deliver(email).await.unwrap();

    assert_email_sent(&mailer);
    assert_email_to(&mailer, "user@example.com");
    assert_email_subject_contains(&mailer, "Welcome");
    assert_email_count(&mailer, 1);
}
```

### Assertion helpers

| Function | Description |
|----------|-------------|
| `assert_email_sent(&mailer)` | At least one email was sent |
| `assert_no_emails_sent(&mailer)` | No emails were sent |
| `assert_email_count(&mailer, n)` | Exactly `n` emails were sent |
| `assert_email_to(&mailer, email)` | Email was sent to `email` |
| `assert_email_from(&mailer, email)` | Last email was sent from `email` |
| `assert_email_subject(&mailer, subject)` | Email has exact `subject` |
| `assert_email_subject_contains(&mailer, text)` | Email subject contains `text` |
| `assert_email_html_contains(&mailer, text)` | Last email HTML body contains `text` |
| `assert_email_text_contains(&mailer, text)` | Last email text body contains `text` |
| `refute_email_to(&mailer, email)` | No email was sent to `email` |

### Simulate failures

```rust
let mailer = LocalMailer::new();
let client = EmailClient::new(mailer.clone())
    .with_default_from("noreply@example.com");
mailer.set_failure("SMTP connection refused");

let result = client.deliver(email).await;
assert!(result.is_err());
```

### Flush captured emails

```rust
let emails = flush_emails(&mailer);
assert_eq!(emails.len(), 3);
assert_no_emails_sent(&mailer);
```

## Mailbox preview

Inspect captured emails in your browser during development.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/jeffhuen/missive/main/docs/images/preview-light.webp">
  <source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/jeffhuen/missive/main/docs/images/preview-dark.webp">
  <img alt="Mailbox preview UI" src="https://raw.githubusercontent.com/jeffhuen/missive/main/docs/images/preview-light.webp">
</picture>

### Standalone server

Run the built-in preview server on a separate port with no web framework dependencies:

```rust
use missive::EmailClient;
use missive::preview::PreviewServer;
use missive::providers::LocalMailer;

let mailer = LocalMailer::new();
let storage = mailer.storage();
let client = EmailClient::new(mailer)
    .with_default_from("noreply@example.com");

let handle = PreviewServer::new("127.0.0.1:3025", storage)?.spawn();
println!("Preview UI at http://127.0.0.1:3025");

// Shut down cleanly on exit:
handle.shutdown()?;
```

### Custom web frameworks

To mount preview routes inside your own web server, call the framework-agnostic helpers in `missive::preview::core`: `list_emails`, `render_index`, `get_email`, `get_email_html`, `get_attachment`, `delete_email`, `clear_emails`, `safe_content_type`, and `content_disposition_attachment`. See [Mailbox preview](./docs/preview.md) for route mappings.

### Preview capabilities

- List all captured emails.
- Inspect HTML previews inside a sandboxed iframe and view plain-text bodies.
- Inspect custom headers and redacted provider options.
- Download attachments with escaped filenames.
- Delete individual emails or clear the mailbox.
- Toggle light and dark themes.
- Query the JSON API.

## Interceptors

Interceptors modify or block emails before delivery:

```rust
use missive::{Email, InterceptorExt, MailError};
use missive::providers::ResendMailer;

let mailer = ResendMailer::new(api_key)
    .with_interceptor(|email: Email| {
        Ok(email.header("X-Request-ID", get_request_id()))
    })
    .with_interceptor(|email: Email| {
        for recipient in email.to_addresses() {
            if recipient.email().ends_with("@blocked.com") {
                return Err(MailError::SendError("Blocked domain".into()));
            }
        }
        Ok(email)
    });
```

See [Interceptors](./docs/interceptors.md) for development redirects, multi-tenant branding, and custom `Mailer` middleware forwarding with `PrepareContext`.

## Multiple clients

Create separate `EmailClient` instances when your application needs distinct providers, API keys, or default senders:

```rust
use missive::{Email, EmailClient};
use missive::providers::ResendMailer;

let special_client = EmailClient::new(ResendMailer::new("different_api_key"))
    .with_default_from("vip@example.com");

let email = Email::new()
    .to("vip@example.com")
    .subject("Special delivery");

special_client.deliver(email).await?;
```

## Async delivery

Missive delivery is async. For background sends inside a Tokio application:

```rust
let client = client.clone();
tokio::spawn(async move {
    if let Err(err) = client.deliver(email).await {
        tracing::error!(kind = err.kind(), "Failed to send email");
    }
});
```

For durable retries, run `client.deliver(email)` inside a job queue such as [apalis](https://github.com/geofmureithi/apalis):

```rust
use apalis::prelude::*;
use missive::{Email, EmailClient, Mailer};

#[derive(Debug, Serialize, Deserialize)]
struct SendEmailJob {
    to: String,
    subject: String,
    body: String,
}

async fn send_email<M: Mailer>(
    job: SendEmailJob,
    client: &EmailClient<M>,
    _ctx: JobContext,
) -> Result<(), Error> {
    let email = Email::new()
        .to(&job.to)
        .subject(&job.subject)
        .text_body(&job.body);

    client.deliver(email).await?;
    Ok(())
}
```

## Metrics

Enable Prometheus-style metrics with `features = ["metrics"]`:

```toml
missive = { version = "0.8.0", features = ["resend", "metrics"] }
```

Missive emits these metrics:

| Metric | Type | Labels | Description |
|--------|------|--------|-------------|
| `missive_emails_total` | Counter | `provider`, `status` | Total emails sent |
| `missive_delivery_duration_seconds` | Histogram | `provider` | Delivery duration |
| `missive_batch_total` | Counter | `provider`, `status` | Batch operations |
| `missive_batch_size` | Histogram | `provider` | Emails per batch |

Install a recorder in your application to collect them:

```rust
metrics_exporter_prometheus::PrometheusBuilder::new()
    .install()
    .expect("failed to install Prometheus recorder");
```

Without an installed recorder, metric calls are no-ops.

## Observability

Missive emits `tracing` spans for every delivery:

```text
missive.deliver { provider="resend", recipient_count=1, attachment_count=0, status="success", duration_ms=42 }
```

Register a subscriber in your application:

```rust
tracing_subscriber::fmt::init();
```

## Error handling

Missive returns delivery errors directly and does not retry automatically. Provider errors redact raw response bodies and expose structured provider codes through `provider_code()`.

```rust
use missive::MailError;

match client.deliver(email).await {
    Ok(result) => println!("Sent with ID: {}", result.message_id),
    Err(MailError::MissingField(field)) => println!("Missing: {field}"),
    Err(MailError::InvalidAddress(msg)) => println!("Bad address: {msg}"),
    Err(ref err @ MailError::ProviderError { provider, ref message, status, .. }) => {
        println!("{provider} error (status={status:?}, code={:?}): {message}", err.provider_code());
    }
    Err(MailError::BatchFailure { provider, failed, total, .. }) => {
        println!("{provider} batch failed: {failed} of {total} messages failed");
    }
    Err(err) => println!("Error ({}): {err}", err.kind()),
}
```

## Logger provider

Use `EMAIL_PROVIDER=logger` or `EMAIL_PROVIDER=logger_full` to log emails without sending them:

```bash
# Brief logging: message ID, recipients, and subject
EMAIL_PROVIDER=logger

# Full logging: envelope metadata at info level and bodies at debug level
EMAIL_PROVIDER=logger_full
```

You can also construct `LoggerMailer` directly with `LoggerMailer::new()`, `LoggerMailer::full()`, or `LoggerMailer::new().verbosity(LoggerVerbosity::Full)`.

## Templates

Enable `features = ["templates"]` alongside `askama` `0.16` (with default features disabled):

```toml
[dependencies]
missive = { version = "0.8.0", features = ["resend", "templates"] }
askama = { version = "0.16", default-features = false, features = ["std", "derive"] }
```

Implement `EmailTemplate` on your Askama template and call `into_email()`:

```rust
use askama::Template;
use missive::{Address, EmailTemplate};

#[derive(Template)]
#[template(path = "welcome.html")]
struct WelcomeEmail {
    username: String,
    action_url: String,
    recipient: String,
}

impl EmailTemplate for WelcomeEmail {
    fn subject(&self) -> String {
        format!("Welcome, {}!", self.username)
    }

    fn to(&self) -> Address {
        Address::new(&self.recipient)
    }
}

let email = WelcomeEmail {
    username: "Alice".into(),
    action_url: "https://example.com/verify".into(),
    recipient: "alice@example.com".into(),
}
.into_email()?;
```

## Migrate to v0.8

Upgrading from `0.7.x` to `0.8.0` includes breaking changes to Edition 2024 and MSRV `1.96`, fallible `Address` parsing, `PreparedEmail` accessors and provider scopes, ordered multi-value `Email.headers`, `MailError` non-exhaustive struct variants, encapsulated provider configs, `jiff::Timestamp`, `askama` `0.16`, and standalone preview.

See the [v0.8 migration guide](./docs/migration-v0.8.md) for complete before and after Rust examples. For older upgrades from `0.6.x` to `0.7.x`, see the [v0.7 migration guide](./docs/migration-v0.7.md).

## API reference

### Core API

| Function | Description |
|----------|-------------|
| `EmailClient::new(mailer)` | Create an explicit delivery client |
| `EmailClient::from_env()` | Create a client from environment variables explicitly |
| `EmailClient::from_env_with(get)` | Create a client from a custom environment lookup closure |
| `client.with_default_from(addr)` | Set the sender used when an email omits `from` |
| `client.deliver(email)` | Send one email |
| `client.deliver_many(emails)` | Send multiple emails |
| `deliver(&email)` | Compatibility facade using the global mailer |
| `deliver_with(&email, &mailer)` | Compatibility helper for a specific mailer |
| `configure(mailer)` | Set or replace the global compatibility mailer (warns on overwrite) |
| `try_configure(mailer)` | Set the global compatibility mailer only if none is configured |
| `is_configured()` | Check whether environment configuration succeeds |

### Email builder

| Method | Description |
|--------|-------------|
| `.from(addr)` | Set sender |
| `.to(addr)` | Add primary recipient |
| `.cc(addr)` | Add CC recipient |
| `.bcc(addr)` | Add BCC recipient |
| `.reply_to(addr)` | Add reply-to address |
| `.subject(text)` | Set subject line |
| `.text_body(text)` | Set plain-text body |
| `.html_body(html)` | Set HTML body |
| `.attachment(att)` | Add attachment |
| `.header(name, value)` | Append custom header in insertion order (preserves duplicates) |
| `.replace_header(name, value)` | Replace matching custom headers (ASCII case-insensitive) and append |
| `.provider_option(key, value)` | Set provider-specific option |
| `.assign(key, value)` | Set template variable |

## Documentation

Read the detailed guides in [docs/](./docs/):

- [Interceptors](./docs/interceptors.md): modify or block emails before delivery.
- [Providers](./docs/providers.md): configuration details for each email provider.
- [Testing](./docs/testing.md): testing guide and assertion reference.
- [Observability](./docs/observability.md): telemetry, metrics, dashboards, and alerting.
- [Preview](./docs/preview.md): standalone preview server and `preview::core` custom framework integration.
- [Templates](./docs/templates.md): Askama template integration.
- [v0.8 migration guide](./docs/migration-v0.8.md): upgrade steps from `0.7.x` to `0.8.0`.
- [v0.7 migration guide](./docs/migration-v0.7.md): historical upgrade notes from `0.6.x` to `0.7.x`.

## Acknowledgments

Missive's design draws inspiration from [Swoosh](https://github.com/swoosh/swoosh), the Elixir email library.

## License

MIT
