# Mailbox Preview

View sent emails in your browser during development. Emails are stored in memory and displayed through a web UI.

## Requirements

The preview UI requires `LocalMailer`, which stores emails in `MemoryStorage`.

| Mailer | Storage | Works with Preview |
|--------|---------|-------------------|
| `LocalMailer` | `MemoryStorage` | Yes |
| `LoggerMailer` | None (console only) | No |
| `ResendMailer`, etc. | Sends to provider | No |

## Quick Start

Enable the `preview` feature (or the `dev` bundle):

| Feature | Use Case | Enables |
|---------|----------|---------|
| `preview` | Standalone server and `preview::core` helpers | `local`, `tiny_http` |
| `dev` | Development bundle | `local`, `preview` |

```toml
# Standalone server and framework-agnostic preview::core helpers
missive = { version = "0.7.0", features = ["preview"] }

# Development bundle (local + preview)
missive = { version = "0.7.0", features = ["dev"] }
```

---

## Standalone Server

The standalone server runs a lightweight HTTP server on a separate port with no web framework dependency.

### How It Works

The standalone preview server and your mailer share the same in-memory storage:

```
Your App                          Preview Server
   │                                    │
   ▼                                    ▼
LocalMailer ──► MemoryStorage ◄── PreviewServer
   │               (shared)             │
   ▼                                    ▼
client.deliver()                 http://127.0.0.1:3025
```

When you send an email with `LocalMailer`, it is stored in `MemoryStorage`. The preview server reads from the same storage to display emails in the browser.

### Default Sender

If your preview emails omit a `from` address, pass `.with_default_from(...)` on `EmailClient` or set `EMAIL_FROM` in your environment:

```bash
EMAIL_FROM=noreply@example.com
```

### Background Server Example

Start the preview server in a background thread alongside your application and shut it down cleanly when done:

```rust
use missive::{Email, EmailClient};
use missive::preview::PreviewServer;
use missive::providers::LocalMailer;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Create the local mailer and keep its preview storage
    let mailer = LocalMailer::new();
    let storage = mailer.storage();
    let client = EmailClient::new(mailer)
        .with_default_from("noreply@example.com");

    // 2. Start preview server with the same storage
    let handle = PreviewServer::new("127.0.0.1:3025", storage)?.spawn();
    println!("Preview UI at http://127.0.0.1:3025");

    // 3. Deliver an email from your app
    let email = Email::new()
        .to("user@example.com")
        .subject("Test Email")
        .text_body("This will appear in the preview UI!");
    client.deliver(email).await?;

    // Run your app here, then stop the preview server on exit.
    handle.shutdown()?;
    Ok(())
}
```

Visit `http://127.0.0.1:3025` to inspect captured emails.

### Blocking Mode

For a dedicated preview server binary (blocks until an error occurs):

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

### With CSP Nonces

If your environment requires Content Security Policy nonces:

```rust
use missive::preview::{PreviewConfig, PreviewServer};

let config = PreviewConfig {
    script_nonce: Some("abc123".to_string()),
    style_nonce: Some("def456".to_string()),
};

let handle = PreviewServer::with_config("127.0.0.1:3025", storage, config)?.spawn();
```

### Key Points

| Concept | Explanation |
|---------|-------------|
| **Shared storage** | `LocalMailer` and `PreviewServer` must use the same `MemoryStorage` instance |
| **Background server** | Keep the `PreviewServerHandle` returned by `spawn()` to call `handle.shutdown()`. Dropping the handle detaches the server. |
| **Attachment downloads** | The standalone server runs up to eight downloads at a time and returns HTTP 503 when all download workers are busy. Shutdown waits for active downloads. |
| **Port separation** | Preview runs on a different port (for example, 3025) from your app (for example, 3000) |
| **Development only** | Do not run the preview server in production |

---

## Custom Web Framework Integration

Missive does not bundle HTTP framework adapters. If you want to mount the preview UI inside your existing web server, wire routes directly to `missive::preview::core`:

| Route | Core Helper | Response Notes |
|-------|-------------|----------------|
| `GET /` | `core::list_emails(&storage)` + `core::render_index(&emails, script_nonce, style_nonce)` | `text/html; charset=utf-8` |
| `GET /json` | `EmailListResponse { data: core::list_emails(&storage) }` | `application/json` |
| `GET /{id}` | `core::get_email(&storage, &id)` | `application/json`, or `404` when `None` |
| `GET /{id}/html` | `core::get_email_html(&storage, &id)` | `text/html; charset=utf-8` with header `Content-Security-Policy: sandbox`, or `404` when `None` |
| `GET /{id}/attachments/{idx}` | `core::get_attachment(&storage, &id, idx)` | Set `Content-Type` from `attachment.safe_content_type()` (or `core::safe_content_type(...)`, which rejects empty, non-ASCII, or control-character values and falls back to `application/octet-stream`) and `Content-Disposition` via `core::content_disposition_attachment(&attachment.filename)`. Map `AttachmentError::NotFound` to `404` and `AttachmentError::Read(_)` to `500`. |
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

In an async runtime, run `core::get_attachment` on a blocking thread pool (for example, `tokio::task::spawn_blocking`) when serving lazy path-backed attachments so file reads do not block executor threads.

Email IDs must be UUID strings (as generated by `MemoryStorage`). The preview UI HTML-escapes `data-id` attributes and validates UUID syntax before fetching `/{id}` or rendering `/{id}/html` and `/{id}/attachments/{idx}` links, so non-UUID IDs are ignored by the browser client.

---

## Features

- **Email list**: View all sent emails with sender, recipient, and subject
- **HTML preview**: Rendered HTML body in a sandboxed iframe with inline `cid:` image rewriting
- **Plain text view**: Inspect text bodies
- **Headers**: Inspect custom email headers and provider options
- **Attachments**: Download attachments with escaped filenames
- **Clear**: Remove individual emails via `core::delete_email` or clear all emails via `POST /clear`
- **Dark mode**: Toggle between light and dark themes
- **JSON API**: Programmatic access to stored emails

## Routes

| Method | Path | Description |
|--------|------|-------------|
| GET | `/` | HTML UI listing all emails |
| GET | `/json` | JSON API - list all emails |
| GET | `/{id}` | View single email as JSON |
| GET | `/{id}/html` | Raw HTML body (for iframe) |
| GET | `/{id}/attachments/{idx}` | Download attachment |
| POST | `/clear` | Delete all emails |

---

## JSON API

```bash
# List all emails
curl http://localhost:3025/json

# Get specific email
curl http://localhost:3025/{id}

# Get HTML body (for iframe embedding)
curl http://localhost:3025/{id}/html

# Download attachment
curl http://localhost:3025/{id}/attachments/{index}

# Clear all emails
curl -X POST http://localhost:3025/clear
```

---

## Shared Storage

`LocalMailer` and the preview server share storage via `Arc`:

```rust
use std::sync::Arc;
use missive::MemoryStorage;
use missive::providers::LocalMailer;

// Option 1: Get storage from mailer
let mailer = LocalMailer::new();
let storage = mailer.storage();

// Option 2: Create shared storage first
let storage = MemoryStorage::shared();
let mailer = LocalMailer::with_storage(Arc::clone(&storage));
```

---

## Development-Only Startup

### Using Conditional Compilation

```rust
#[cfg(debug_assertions)]
let _preview = missive::preview::PreviewServer::new("127.0.0.1:3025", mailer.storage())?
    .spawn();
```

### Using Environment Variables

```rust
if std::env::var("ENABLE_MAILBOX_PREVIEW").is_ok() {
    missive::preview::PreviewServer::new("127.0.0.1:3025", mailer.storage())?
        .spawn();
}
```

---

## Storage Limits

By default, `MemoryStorage` keeps all emails. For long-running dev servers:

```rust
// Periodically clear old emails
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

---

## Production Warning

The mailbox preview is for development only. In production:

1. Use a real email provider (`resend`, `sendgrid`, etc.)
2. Do not mount custom preview routes or start the preview server
3. Disable the `preview` feature in production builds
