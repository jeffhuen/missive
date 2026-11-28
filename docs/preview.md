# Mailbox preview

Inspect captured emails in your browser during development. `LocalMailer` stores emails in memory, and the preview server renders them over HTTP.

## Requirements

The preview UI requires `LocalMailer`, which stores emails in `MemoryStorage`.

| Mailer | Storage | Works with preview |
|--------|---------|-------------------|
| `LocalMailer` | `MemoryStorage` | Yes |
| `LoggerMailer` | None (console only) | No |
| Production providers | Sends to remote server | No |

## Quick start

Enable the `preview` feature or the `dev` bundle:

| Feature | Use case | Enables |
|---------|----------|---------|
| `preview` | Standalone server and `preview::core` helpers | `local`, `tiny_http` |
| `dev` | Development bundle | `local`, `preview` |

```toml
# Standalone server and framework-agnostic preview::core helpers
missive = { version = "0.8.0", features = ["preview"] }

# Development bundle (local + preview)
missive = { version = "0.8.0", features = ["dev"] }
```

## Standalone server

The standalone server runs a `tiny_http` server on its own port without adding a web framework dependency.

### How shared storage works

`LocalMailer` and `PreviewServer` share one `MemoryStorage` instance:

```
Your App                          Preview Server
   │                                    │
   ▼                                    ▼
LocalMailer ──► MemoryStorage ◄── PreviewServer
   │               (shared)             │
   ▼                                    ▼
client.deliver()                 http://127.0.0.1:3025
```

When `LocalMailer` delivers an email, it writes the message to `MemoryStorage`. `PreviewServer` reads from that same storage to render the inbox.

### Set a default sender

If your preview emails omit `from`, call `.with_default_from(...)` on `EmailClient` or set `EMAIL_FROM`:

```bash
EMAIL_FROM=noreply@example.com
```

### Run the preview server in the background

Start `PreviewServer` on a background thread alongside your application and call `handle.shutdown()` on exit:

```rust
use missive::{Email, EmailClient};
use missive::preview::PreviewServer;
use missive::providers::LocalMailer;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mailer = LocalMailer::new();
    let storage = mailer.storage();
    let client = EmailClient::new(mailer)
        .with_default_from("noreply@example.com");

    let handle = PreviewServer::new("127.0.0.1:3025", storage)?.spawn();
    println!("Preview UI at http://127.0.0.1:3025");

    let email = Email::new()
        .to("user@example.com")
        .subject("Test Email")
        .text_body("This appears in the preview UI.");
    client.deliver(email).await?;

    // Run your app here, then stop the preview server on exit.
    handle.shutdown()?;
    Ok(())
}
```

Open `http://127.0.0.1:3025` to inspect captured emails.

### Run in blocking mode

For a dedicated preview binary, call `serve()`, which blocks until an I/O error occurs:

```rust
use missive::preview::serve;
use missive::providers::LocalMailer;

fn main() -> std::io::Result<()> {
    let mailer = LocalMailer::new();
    let storage = mailer.storage();
    missive::configure(mailer);

    println!("Preview server at http://127.0.0.1:3025");
    serve("127.0.0.1:3025", storage)
}
```

### Configure CSP nonces

Pass `PreviewConfig` to attach Content Security Policy nonces to inline `<script>` and `<style>` tags:

```rust
use missive::preview::{PreviewConfig, PreviewServer};

let config = PreviewConfig {
    script_nonce: Some("abc123".to_string()),
    style_nonce: Some("def456".to_string()),
};

let handle = PreviewServer::with_config("127.0.0.1:3025", storage, config)?.spawn();
```

### Operational details

| Topic | Behavior |
|-------|----------|
| **Shared storage** | `LocalMailer` and `PreviewServer` must share the same `MemoryStorage` instance. |
| **Shutdown handle** | Keep the `PreviewServerHandle` returned by `spawn()` to call `handle.shutdown()`. Dropping the handle detaches the server. |
| **Attachment downloads** | The standalone server runs up to eight downloads at a time and returns HTTP 503 when all eight workers are busy. Shutdown waits for active downloads. |
| **Port separation** | Run the preview server on its own port, such as `3025`, separate from your app port. |
| **Development only** | Do not enable or start the preview server in production. |

## Custom web framework integration

Missive does not bundle HTTP framework adapters. To mount the preview UI inside an existing web server, wire your routes directly to `missive::preview::core`:

| Route | Core helper | Response requirements |
|-------|-------------|-----------------------|
| `GET /` | `core::list_emails(&storage)` and `core::render_index(&emails, script_nonce, style_nonce)` | `text/html; charset=utf-8` |
| `GET /json` | `EmailListResponse { data: core::list_emails(&storage) }` | `application/json` |
| `GET /{id}` | `core::get_email(&storage, &id)` | `application/json`, or `404` when `None` |
| `GET /{id}/html` | `core::get_email_html(&storage, &id)` | `text/html; charset=utf-8` with `Content-Security-Policy: sandbox`, or `404` when `None` |
| `GET /{id}/attachments/{idx}` | `core::get_attachment(&storage, &id, idx)` | Set `Content-Type` from `attachment.safe_content_type()` (or `core::safe_content_type(...)`, which falls back to `application/octet-stream` for empty, non-ASCII, or control-character values) and `Content-Disposition` from `core::content_disposition_attachment(&attachment.filename)`. Map `AttachmentError::NotFound` to `404` and `AttachmentError::Read(_)` to `500`. |
| `DELETE /{id}` (optional) | `core::delete_email(&storage, &id)` | Returns `true` if the email existed |
| `POST /clear` | `core::clear_emails(&storage)` | `204 No Content` |

```rust
use std::sync::Arc;
use missive::MemoryStorage;
use missive::preview::core::{
    self, AttachmentData, AttachmentError, EmailListResponse, PreviewConfig,
};

fn render_mailbox_page(storage: &MemoryStorage, config: &PreviewConfig) -> String {
    let emails = core::list_emails(storage);
    core::render_index(
        &emails,
        config.script_nonce.as_deref(),
        config.style_nonce.as_deref(),
    )
}

fn serialize_mailbox_json(storage: &MemoryStorage) -> serde_json::Result<String> {
    let payload = EmailListResponse {
        data: core::list_emails(storage),
    };
    serde_json::to_string(&payload)
}

fn load_download(
    storage: &Arc<MemoryStorage>,
    id: &str,
    idx: usize,
) -> Result<(AttachmentData, String, String), AttachmentError> {
    let attachment = core::get_attachment(storage, id, idx)?;
    let content_type = attachment.safe_content_type().to_string();
    let disposition = core::content_disposition_attachment(&attachment.filename);
    Ok((attachment, content_type, disposition))
}
```

In an async runtime, run `core::get_attachment` on a blocking thread pool such as `tokio::task::spawn_blocking` so lazy path-backed attachment reads do not block executor threads.

Email IDs must be UUID strings matching the format generated by `MemoryStorage`. The preview UI HTML-escapes `data-id` attributes and validates UUID syntax before fetching `/{id}` or rendering `/{id}/html` and `/{id}/attachments/{idx}` links, so the browser script ignores non-UUID IDs.

## UI features

- **Email list.** View all captured emails with sender, recipients, and subject.
- **HTML preview.** Inspect rendered HTML inside a sandboxed iframe with inline `cid:` image rewriting.
- **Plain text view.** Inspect text bodies directly.
- **Headers and options.** Inspect custom email headers and redacted provider options.
- **Attachments.** Download attachments with escaped `Content-Disposition` filenames.
- **Clear and delete.** Remove single emails through `core::delete_email` or clear the mailbox through `POST /clear`.
- **Dark mode.** Toggle between light and dark themes.
- **JSON API.** Fetch stored emails programmatically.

## HTTP routes

| Method | Path | Description |
|--------|------|-------------|
| `GET` | `/` | HTML UI listing all emails |
| `GET` | `/json` | JSON list of all emails |
| `GET` | `/{id}` | Single email as JSON |
| `GET` | `/{id}/html` | Raw HTML body for iframe preview |
| `GET` | `/{id}/attachments/{idx}` | Download attachment by index |
| `POST` | `/clear` | Delete all stored emails |

## JSON API commands

```bash
# List all emails
curl http://localhost:3025/json

# Get one email
curl http://localhost:3025/{id}

# Get the HTML body
curl http://localhost:3025/{id}/html

# Download an attachment
curl http://localhost:3025/{id}/attachments/{index}

# Clear all emails
curl -X POST http://localhost:3025/clear
```

## Share storage explicitly

Create storage either from `LocalMailer` or beforehand with `MemoryStorage::shared()`:

```rust
use std::sync::Arc;
use missive::MemoryStorage;
use missive::providers::LocalMailer;

// Option 1: read storage from LocalMailer
let mailer = LocalMailer::new();
let storage = mailer.storage();

// Option 2: create shared storage first
let storage = MemoryStorage::shared();
let mailer = LocalMailer::with_storage(Arc::clone(&storage));
```

## Start only in development

### Gate by `debug_assertions`

```rust
#[cfg(debug_assertions)]
let _preview = missive::preview::PreviewServer::new("127.0.0.1:3025", mailer.storage())?
    .spawn();
```

### Gate by environment variable

```rust
if std::env::var("ENABLE_MAILBOX_PREVIEW").is_ok() {
    missive::preview::PreviewServer::new("127.0.0.1:3025", mailer.storage())?
        .spawn();
}
```

## Bound storage size

`MemoryStorage` keeps every email until cleared. For long-running development servers, clear old messages on an interval:

```rust
tokio::spawn(async move {
    let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
    loop {
        interval.tick().await;
        if storage.count() > 100 {
            storage.clear();
        }
    }
});
```

## Production checklist

Do not expose mailbox preview in production:

1. Configure a production provider such as `resend`, `sendgrid`, or `smtp`.
2. Do not start `PreviewServer` or mount `preview::core` routes.
3. Omit the `preview` and `dev` features from production builds.
