# Email providers

This reference lists the feature flags, environment variables, programmatic builders, and `provider_options` keys for every provider in Missive.

Every HTTP adapter validates `provider_options` value types and nested schemas before sending and returns `MailError::BuildError` on mistyped JSON values.

## SMTP

Traditional SMTP delivery through [lettre](https://github.com/lettre/lettre).

**Feature:** `smtp`

**Environment variables:**

| Variable | Required | Default | Description |
|----------|----------|---------|-------------|
| `SMTP_HOST` | Yes | None | SMTP server hostname |
| `SMTP_PORT` | No | `587` | SMTP server port |
| `SMTP_USERNAME` | No | None | Authentication username (must be paired with `SMTP_PASSWORD`) |
| `SMTP_PASSWORD` | No | None | Authentication password (must be paired with `SMTP_USERNAME`) |
| `SMTP_TLS` | No | `starttls` (`tls` on port `465`) | TLS mode: `starttls`, `tls`, or `none` |

`SMTP_TLS=opportunistic` is rejected because it allows silent TLS downgrade. Delivery connections time out after 30 seconds by default, with a separate bounded timeout for SMTP `QUIT` cleanup.

**Example:**

```bash
EMAIL_PROVIDER=smtp
SMTP_HOST=smtp.example.com
SMTP_PORT=587
SMTP_USERNAME=apikey
SMTP_PASSWORD=your-api-key
```

**Programmatic configuration:**

```rust
use std::time::Duration;
use missive::EmailClient;
use missive::providers::{SmtpMailer, TlsMode};

let mailer = SmtpMailer::new("smtp.example.com", 587)
    .credentials("username", "password")
    .tls(TlsMode::StartTls)
    .timeout(Duration::from_secs(15))
    .build()?;
let client = EmailClient::new(mailer)
    .with_default_from("noreply@example.com");
```

`SmtpMailer::new(host, 465)` defaults to implicit TLS (`TlsMode::Tls`). Call `.no_timeout()` to disable the default 30-second delivery timeout.

## Resend

Transactional email API from [Resend](https://resend.com).

**Feature:** `resend`

**Environment variables:**

| Variable | Required | Description |
|----------|----------|-------------|
| `RESEND_API_KEY` | Yes | Resend API key (starts with `re_`) |

**Typed provider options:**

```rust
use jiff::Timestamp;
use missive::Email;
use missive::providers::ResendEmailExt;

let email = Email::new()
    .to("user@example.com")
    .subject("Hello")
    .resend_tag("category", "welcome")
    .resend_scheduled_at(Timestamp::now())
    .resend_idempotency_key("welcome-123");
```

Raw `.provider_option(...)` remains available for provider fields without typed helpers.

**Available options:**

| Option | Type | Description |
|--------|------|-------------|
| `tags` | Array of `{name, value}` string objects | Email tags for analytics |
| `scheduled_at` | String (ISO 8601) | Schedule email for later delivery |
| `idempotency_key` | String | Sent as the `Idempotency-Key` request header |
| `template` | Object | Resend template payload |

## SendGrid

Email delivery API from [SendGrid](https://sendgrid.com).

**Feature:** `sendgrid`

**Environment variables:**

| Variable | Required | Description |
|----------|----------|-------------|
| `SENDGRID_API_KEY` | Yes | SendGrid API key |

**Programmatic configuration:**

```rust
use missive::providers::{SendGridCompression, SendGridMailer};

let mailer = SendGridMailer::new("SG.your-api-key");

// Enable gzip request compression:
let compressed = SendGridMailer::new("SG.your-api-key").with_gzip();
let explicit = SendGridMailer::new("SG.your-api-key")
    .compression(SendGridCompression::Gzip);
```

**Provider options:**

```rust
use missive::Email;
use serde_json::json;

let email = Email::new()
    .to("user@example.com")
    .subject("Hello")
    .provider_option("categories", json!(["transactional", "welcome"]))
    .provider_option("send_at", 1734048000)
    .provider_option("tracking_settings", json!({
        "click_tracking": {"enable": true},
        "open_tracking": {"enable": true}
    }));
```

**Available options:**

| Option | Type | Description |
|--------|------|-------------|
| `categories` | Array of strings | Email categories (maximum 10) |
| `send_at` | Integer | Unix timestamp for scheduled send |
| `batch_id` | String | Batch identifier for scheduled cancellation |
| `ip_pool_name` | String | Dedicated IP pool name |
| `template_id` | String | Dynamic template ID |
| `dynamic_template_data` | Object | Variables for dynamic template rendering |
| `personalizations` | Array of objects | Explicit SendGrid personalization blocks |
| `tracking_settings` | Object | Click and open tracking settings |
| `mail_settings` | Object | Sandbox and footer settings |
| `custom_args` | Object | Custom key and value arguments |
| `asm` | Object | Unsubscribe group settings |

## Postmark

Transactional email API from [Postmark](https://postmarkapp.com).

**Feature:** `postmark`

**Environment variables:**

| Variable | Required | Description |
|----------|----------|-------------|
| `POSTMARK_API_KEY` | Yes | Postmark server token |

**Provider options:**

```rust
use missive::Email;
use serde_json::json;

let email = Email::new()
    .to("user@example.com")
    .subject("Hello")
    .provider_option("tag", "welcome-email")
    .provider_option("track_opens", true)
    .provider_option("track_links", "HtmlAndText")
    .provider_option("message_stream", "outbound")
    .provider_option("metadata", json!({"user_id": "123"}));
```

**Available options:**

| Option | Type | Description |
|--------|------|-------------|
| `tag` | String | Email tag for analytics |
| `track_opens` | Boolean | Enable open tracking |
| `track_links` | String | Link tracking: `None`, `HtmlAndText`, `HtmlOnly`, or `TextOnly` |
| `message_stream` | String | Message stream ID |
| `metadata` | Object (string values) | Custom metadata map |
| `inline_css` | Boolean | Inline CSS when using templates |
| `template_id` | Integer | Postmark template ID |
| `template_alias` | String | Postmark template alias |
| `template_model` | Object | Variables for template rendering |

## Mailgun

Email API from [Mailgun](https://mailgun.com).

**Feature:** `mailgun`

**Environment variables:**

| Variable | Required | Description |
|----------|----------|-------------|
| `MAILGUN_API_KEY` | Yes | Mailgun API key |
| `MAILGUN_DOMAIN` | Yes | Sending domain such as `mg.yourdomain.com` |

**Programmatic configuration:**

```rust
use missive::providers::MailgunMailer;

let mailer = MailgunMailer::new("your-api-key", "mg.yourdomain.com");

// Use the EU endpoint:
let eu_mailer = MailgunMailer::new("your-api-key", "mg.yourdomain.com")
    .base_url("https://api.eu.mailgun.net/v3");
```

**Provider options:**

```rust
use missive::Email;
use serde_json::json;

let email = Email::new()
    .to("user@example.com")
    .subject("Hello")
    .provider_option("tags", json!(["welcome", "onboarding"]))
    .provider_option("custom_vars", json!({"user_id": "123"}))
    .provider_option("recipient_vars", json!({
        "bob@example.com": {"name": "Bob"},
        "alice@example.com": {"name": "Alice"}
    }))
    .provider_option("sending_options", json!({"tracking": "yes", "dkim": "yes"}))
    .provider_option("template_name", "welcome-template")
    .provider_option("template_options", json!({"version": "v2", "text": "yes"}));
```

**Available options:**

| Option | Type | Description |
|--------|------|-------------|
| `tags` | Array of strings | Tags for analytics (maximum 3) |
| `custom_vars` | Object | Custom variables sent as `h:X-Mailgun-Variables` |
| `recipient_vars` | Object | Per-recipient variables for batch sending |
| `sending_options` | Object | Options such as `tracking`, `dkim`, and `testmode` |
| `template_name` | String | Name of a stored Mailgun template |
| `template_options` | Object | Template options such as `version`, `text`, and `variables` |

## Amazon SES

AWS Simple Email Service from [Amazon SES](https://aws.amazon.com/ses/).

**Feature:** `amazon_ses`

**Environment variables:**

| Variable | Required | Description |
|----------|----------|-------------|
| `AWS_REGION` | Yes | AWS region such as `us-east-1` |
| `AWS_ACCESS_KEY_ID` | Yes | IAM access key ID |
| `AWS_SECRET_ACCESS_KEY` | Yes | IAM secret access key |

**Programmatic configuration:**

```rust
use missive::providers::AmazonSesMailer;

let mailer = AmazonSesMailer::new("us-east-1", "AKIAIOSFODNN7EXAMPLE", "your-secret-key");

let with_arns = AmazonSesMailer::new("us-east-1", "access-key", "secret-key")
    .ses_source_arn("arn:aws:ses:us-east-1:123456789:identity/example.com")
    .ses_from_arn("arn:aws:ses:us-east-1:123456789:identity/example.com");
```

**Provider options:**

```rust
use missive::Email;
use serde_json::json;

let email = Email::new()
    .to("user@example.com")
    .subject("Hello")
    .provider_option("configuration_set_name", "my-config-set")
    .provider_option("tags", json!([
        {"name": "campaign", "value": "welcome"},
        {"name": "env", "value": "production"}
    ]))
    .provider_option("security_token", "temporary-session-token");
```

**Available options:**

| Option | Type | Description |
|--------|------|-------------|
| `configuration_set_name` | String | SES configuration set name |
| `tags` | Array of `{name, value}` string objects | Message tags for tracking |
| `security_token` | String | Temporary session token for IAM roles (redacted in `Email` `Debug` output) |

## Mailtrap

Email testing and sending API from [Mailtrap](https://mailtrap.io).

**Feature:** `mailtrap`

**Environment variables:**

| Variable | Required | Description |
|----------|----------|-------------|
| `MAILTRAP_API_KEY` | Yes | Mailtrap API key |

**Programmatic configuration:**

```rust
use missive::providers::MailtrapMailer;

let mailer = MailtrapMailer::new("your-api-key");

// Send to a sandbox inbox:
let sandbox = MailtrapMailer::new("your-api-key")
    .sandbox_inbox_id("111111");
```

**Provider options:**

```rust
use missive::Email;
use serde_json::json;

let email = Email::new()
    .to("user@example.com")
    .subject("Hello")
    .provider_option("category", "welcome")
    .provider_option("custom_variables", json!({
        "my_var": {"my_message_id": 123},
        "my_other_var": {"my_other_id": 1}
    }));
```

**Available options:**

| Option | Type | Description |
|--------|------|-------------|
| `category` | String | Email category for filtering |
| `custom_variables` | Object | Custom variables for tracking |

## Brevo

Transactional and marketing email API from [Brevo](https://brevo.com) (formerly Sendinblue).

**Feature:** `brevo`

**Environment variables:**

| Variable | Required | Description |
|----------|----------|-------------|
| `BREVO_API_KEY` | Yes | Brevo API key |

**Provider options:**

```rust
use missive::Email;
use serde_json::json;

let email = Email::new()
    .to("user@example.com")
    .subject("Hello")
    .provider_option("template_id", 123)
    .provider_option("params", json!({"name": "John", "order_id": 456}))
    .provider_option("tags", json!(["welcome", "onboarding"]))
    .provider_option("schedule_at", "2026-12-01T00:00:00Z");
```

**Available options:**

| Option | Type | Description |
|--------|------|-------------|
| `template_id` | Integer | Transactional email template ID |
| `params` | Object | Key and value attributes for template rendering |
| `tags` | Array of strings | Tags for filtering in the Brevo dashboard |
| `schedule_at` | String (RFC 3339) | UTC timestamp to schedule delivery |
| `sender_id` | Integer | Verified Brevo sender ID |

In `deliver_many`, Brevo sends one batch request with shared top-level fields. Emails after the first must match the first email's sender, `sender_id`, attachments, `tags`, and `schedule_at`, or `BrevoMailer` returns `MailError::UnsupportedFeature`.

## Mailjet

Email delivery API from [Mailjet](https://mailjet.com).

**Feature:** `mailjet`

**Environment variables:**

| Variable | Required | Description |
|----------|----------|-------------|
| `MAILJET_API_KEY` | Yes | Mailjet API key |
| `MAILJET_SECRET_KEY` | Yes | Mailjet secret key |

**Programmatic configuration:**

```rust
use missive::providers::MailjetMailer;

let mailer = MailjetMailer::new("api-key", "secret-key");
```

**Provider options:**

```rust
use missive::Email;
use serde_json::json;

let email = Email::new()
    .to("user@example.com")
    .subject("Hello")
    .provider_option("template_id", 123)
    .provider_option("variables", json!({"firstname": "John", "lastname": "Doe"}))
    .provider_option("custom_id", "my-custom-id")
    .provider_option("event_payload", "custom-payload-string")
    .provider_option("template_error_deliver", true)
    .provider_option("template_error_reporting", "developer@example.com")
    .provider_option("track_opens", false)
    .provider_option("track_clicks", false)
    .provider_option("url_tags", "utm_source=transactional");
```

**Available options:**

| Option | Type | Description |
|--------|------|-------------|
| `template_id` | Integer | Mailjet template ID |
| `variables` | Object | Key and value variables for template substitution |
| `custom_id` | String | Custom ID for tracking |
| `event_payload` | String or JSON value | Custom payload for webhook events |
| `template_error_deliver` | Boolean | Deliver even if template rendering errors occur |
| `template_error_reporting` | String | Address to notify on template errors |
| `track_opens` | Boolean | Enable or disable open tracking |
| `track_clicks` | Boolean | Enable or disable click tracking |
| `url_tags` | String | URL query parameters to append to links |

## Unsent

Email API from [Unsent](https://unsent.dev).

**Feature:** `unsent`

**Environment variables:**

| Variable | Required | Description |
|----------|----------|-------------|
| `UNSENT_API_KEY` | Yes | Unsent API key |

**Limitations:**

`UnsentMailer` does not support attachments or custom headers. Passing either returns `MailError::UnsupportedFeature` before sending.

## SocketLabs

Injection API from [SocketLabs](https://socketlabs.com).

**Feature:** `socketlabs`

> **Note:** SocketLabs retired Injection API Version 1 keys. Generate a SocketLabs API key with `Injection Api` access from the SocketLabs dashboard. Missive sends this key as a Bearer token.

**Environment variables:**

| Variable | Required | Description |
|----------|----------|-------------|
| `SOCKETLABS_SERVER_ID` | Yes | SocketLabs server ID |
| `SOCKETLABS_API_KEY` | Yes | SocketLabs API key with `Injection Api` access |

**Programmatic configuration:**

```rust
use missive::providers::SocketLabsMailer;

let mailer = SocketLabsMailer::new("12345", "your-api-key");
```

**Supported fields:**

SocketLabs supports display names, CC, BCC, reply-to, plain text, HTML, custom headers, and attachments:

```rust
use missive::Email;

let email = Email::new()
    .from(("Sender Name", "sender@example.com"))
    .to(("Recipient Name", "recipient@example.com"))
    .cc("cc@example.com")
    .bcc("bcc@example.com")
    .reply_to("reply@example.com")
    .subject("Hello")
    .text_body("Plain text content")
    .html_body("<html>HTML content</html>")
    .header("X-Custom-Header", "value")
    .attachment(attachment);
```

**Provider options:**

```rust
use missive::Email;
use serde_json::json;

let email = Email::new()
    .from("sender@example.com")
    .to("user@example.com")
    .subject("Hello")
    .provider_option("api_template", "template-id")
    .provider_option("mailing_id", "batch-001")
    .provider_option("message_id", "msg-001")
    .provider_option("charset", "UTF-8")
    .provider_option("amp_body", "<html amp4email>...</html>")
    .provider_option("merge_data", json!({
        "PerMessage": [{"firstname": "John"}],
        "Global": {"company": "Acme Inc"}
    }));
```

**Available options:**

| Option | Type | Description |
|--------|------|-------------|
| `api_template` | String | Template identifier from Email Content Manager |
| `mailing_id` | String | Tracking identifier for email batches |
| `message_id` | String | Tracking identifier for individual messages |
| `charset` | String | Character encoding (default `UTF-8`) |
| `amp_body` | String | AMP HTML body |
| `merge_data` | Object | Inline merge payload with `PerMessage` and `Global` keys |

## Gmail

Email delivery through the [Gmail API](https://developers.google.com/gmail/api).

**Feature:** `gmail`

**Environment variables:**

| Variable | Required | Description |
|----------|----------|-------------|
| `GMAIL_ACCESS_TOKEN` | Yes | OAuth2 access token with the `gmail.send` scope |

**Authentication:**

Gmail requires an OAuth2 access token with the `gmail.send` scope. `GmailMailer` does not refresh expired tokens. Obtain and refresh tokens with one of these flows:

- **Service account with domain-wide delegation.** Use for automated systems sending as users in a Google Workspace domain.
- **OAuth2 web or desktop flow.** Use for user-consented access to a Gmail account.
- **Google Cloud Application Default Credentials.** Use on GCP with an authorized service account.

**Programmatic configuration:**

```rust
use missive::providers::GmailMailer;

let mailer = GmailMailer::new("your-oauth2-access-token");
```

**Example:**

```bash
EMAIL_PROVIDER=gmail
GMAIL_ACCESS_TOKEN=ya29.xxx...your-access-token
```

**Delivery format:**

`GmailMailer` builds an RFC 2822 message through the shared `lettre` MIME builder (preserving the `Bcc` header for Gmail delivery) and uploads it with `uploadType=media` and `Content-Type: message/rfc822`.

**Response data:**

`DeliveryResult::provider_response` contains Gmail's JSON response, including `threadId` and `labelIds`:

```rust
let result = client.deliver(email).await?;

println!("Message ID: {}", result.message_id);

if let Some(response) = result.provider_response {
    println!("Thread ID: {}", response["threadId"]);
    println!("Labels: {:?}", response["labelIds"]);
}
```

## JMAP

Stateless email submission through [JMAP](https://jmap.io/) (RFC 8621). Works with JMAP-compliant servers including [Stalwart](https://stalw.art/), [Fastmail](https://www.fastmail.com/), and [Cyrus](https://www.cyrusimap.org/).

**Feature:** `jmap`

**Environment variables:**

| Variable | Required | Description |
|----------|----------|-------------|
| `JMAP_URL` | Yes | JMAP session URL such as `https://jmap.example.com/session` |
| `JMAP_USERNAME` | Conditional | Username for HTTP Basic authentication |
| `JMAP_PASSWORD` | Conditional | Password for HTTP Basic authentication |
| `JMAP_BEARER_TOKEN` | Conditional | Bearer token for OAuth2 (alternative to username and password) |

**Programmatic configuration:**

```rust
use missive::providers::JmapMailer;

// Basic authentication
let mailer = JmapMailer::new("https://jmap.example.com")
    .credentials("username", "password")
    .build()?;

// Bearer token (OAuth2)
let oauth_mailer = JmapMailer::new("https://jmap.example.com")
    .bearer_token("your-oauth-token")
    .build()?;
```

**Submission flow:**

JMAP email submission runs five steps per RFC 8621, caching the session, identity ID, and drafts mailbox ID across sends:

1. **Session discovery.** Fetch account metadata from `/.well-known/jmap` or the configured session URL.
2. **Identity lookup.** Fetch the sender identity through `Identity/get`.
3. **Mailbox lookup.** Find the drafts mailbox through `Mailbox/get`.
4. **Create draft.** Create the message in the drafts mailbox through `Email/set`.
5. **Submit.** Send the message through `EmailSubmission/set` with `onSuccessDestroyEmail` to clean up the draft after delivery.

**Local testing:**

See the [JMAP testing guide](./jmap-testing.md) to run a local Stalwart server with Docker.

## Proton Bridge

Send through [Proton Mail](https://proton.me/mail) using the local [Proton Mail Bridge](https://proton.me/mail/bridge) application.

**Feature:** `protonbridge`

**Prerequisites:**

1. Install and start [Proton Mail Bridge](https://proton.me/mail/bridge).
2. Sign in to your Proton account inside Bridge.
3. Copy the Bridge password (not your Proton account password).

**Environment variables:**

| Variable | Required | Default | Description |
|----------|----------|---------|-------------|
| `PROTONBRIDGE_USERNAME` | Yes | None | Proton email address |
| `PROTONBRIDGE_PASSWORD` | Yes | None | Bridge-generated password |
| `PROTONBRIDGE_HOST` | No | `127.0.0.1` | Bridge hostname |
| `PROTONBRIDGE_PORT` | No | `1025` | Bridge SMTP port |

**Programmatic configuration:**

```rust
use missive::providers::ProtonBridgeMailer;

// Default localhost:1025
let mailer = ProtonBridgeMailer::new("user@proton.me", "bridge-password")
    .build()?;

// Custom host and port
let custom = ProtonBridgeMailer::new("user@proton.me", "bridge-password")
    .host("192.168.1.100")
    .port(1026)
    .build()?;
```

**Connection details:**

`ProtonBridgeMailer` wraps `SmtpMailer` for the local Bridge daemon:

- Connects to `127.0.0.1:1025` by default.
- Uses SMTP `PLAIN` authentication (Bridge encrypts traffic to Proton servers).
- Disables local SMTP TLS on the loopback hop.

## Development providers

These providers never send real emails.

| Provider | Storage | Use case |
|----------|---------|----------|
| `LocalMailer` | `MemoryStorage` | Local preview UI and unit tests |
| `LoggerMailer` | None | Staging, CI, and console debugging |

### Local

Stores delivered emails in `MemoryStorage` for preview and test assertions.

**Feature:** `local`

View captured emails with the [mailbox preview UI](./preview.md):

```rust
use missive::EmailClient;
use missive::preview::PreviewServer;
use missive::providers::LocalMailer;

let mailer = LocalMailer::new();
let storage = mailer.storage();
let client = EmailClient::new(mailer)
    .with_default_from("noreply@example.com");

let handle = PreviewServer::new("127.0.0.1:3025", storage)?.spawn();
```

Assert on captured emails in tests:

```rust
use missive::providers::LocalMailer;
use missive::testing::*;

let mailer = LocalMailer::new();

// Run code that delivers through mailer.

assert_email_sent(&mailer);
assert_email_to(&mailer, "user@example.com");
```

See the [testing guide](./testing.md) for all assertion helpers.

### Logger

Logs email delivery events through `tracing` without storing messages.

**Always available** (no feature flag required).

| `EMAIL_PROVIDER` | Output |
|------------------|--------|
| `logger` | Brief metadata (message ID, recipients, and subject) |
| `logger_full` | Full envelope metadata at `INFO` level and bodies at `DEBUG` level |

```rust
use missive::providers::{LoggerMailer, LoggerVerbosity};

let brief = LoggerMailer::new();
let full = LoggerMailer::full();
let explicit = LoggerMailer::new().verbosity(LoggerVerbosity::Full);
```
