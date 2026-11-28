//! Standalone preview server using tiny_http.
//!
//! A lightweight, zero-framework email preview server for development.
//!
//! # Example
//!
//! ```rust,ignore
//! use missive::providers::LocalMailer;
//! use missive::preview::serve;
//!
//! let mailer = LocalMailer::new();
//! let storage = mailer.storage();
//!
//! // Blocking - runs until error or shutdown
//! serve("127.0.0.1:3025", storage)?;
//! ```

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

use crate::storage::MemoryStorage;

use super::core::{self, AttachmentData, AttachmentError, EmailListResponse, PreviewConfig};

// ============================================================================
// Public API
// ============================================================================

/// Start a blocking preview server at the given address.
///
/// This function blocks forever, handling requests until an error occurs.
///
/// # Example
///
/// ```rust,ignore
/// use missive::providers::LocalMailer;
/// use missive::preview::serve;
///
/// let mailer = LocalMailer::new();
/// serve("127.0.0.1:3025", mailer.storage())?;
/// ```
pub fn serve(addr: &str, storage: Arc<MemoryStorage>) -> io::Result<()> {
    PreviewServer::new(addr, storage)?.run()
}

/// A standalone preview server with lifecycle control.
///
/// Use this when you need to run the server in a background thread
/// or need more control over the server lifecycle.
///
/// # Example
///
/// ```rust,ignore
/// use missive::providers::LocalMailer;
/// use missive::preview::PreviewServer;
///
/// let mailer = LocalMailer::new();
/// let server = PreviewServer::new("127.0.0.1:3025", mailer.storage())?;
///
/// // Run in background
/// let handle = server.spawn();
///
/// // ... do other work ...
///
/// // Shutdown when done
/// handle.shutdown()?;
/// ```
pub struct PreviewServer {
    server: Arc<Server>,
    storage: Arc<MemoryStorage>,
    config: PreviewConfig,
}

impl PreviewServer {
    /// Create a new preview server bound to the given address.
    pub fn new(addr: &str, storage: Arc<MemoryStorage>) -> io::Result<Self> {
        Self::with_config(addr, storage, PreviewConfig::default())
    }

    /// Create a new preview server with CSP nonce configuration.
    pub fn with_config(
        addr: &str,
        storage: Arc<MemoryStorage>,
        config: PreviewConfig,
    ) -> io::Result<Self> {
        let server = Server::http(addr).map_err(io::Error::other)?;

        Ok(Self {
            server: Arc::new(server),
            storage,
            config,
        })
    }

    /// Run the server, blocking the current thread.
    ///
    /// This method handles requests until an error occurs.
    pub fn run(self) -> io::Result<()> {
        run_server(
            &self.server,
            &self.storage,
            &self.config,
            &AtomicBool::new(false),
        )
    }

    /// Spawn the server in a background thread.
    ///
    /// Use the returned handle to shut down the server. Dropping the handle
    /// leaves the server running in the background.
    ///
    /// # Panics
    ///
    /// Panics if the operating system cannot create the background thread.
    pub fn spawn(self) -> PreviewServerHandle {
        let server = Arc::clone(&self.server);
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread = thread::spawn(move || {
            run_server(&self.server, &self.storage, &self.config, &thread_stop)
        });

        PreviewServerHandle {
            server,
            stop,
            thread,
        }
    }
}

/// Handle for shutting down a background preview server.
pub struct PreviewServerHandle {
    server: Arc<Server>,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<io::Result<()>>,
}

impl PreviewServerHandle {
    /// Stop the server and wait for its request-handling thread to finish.
    ///
    /// Waits for in-progress requests and attachment downloads to finish.
    ///
    /// # Errors
    ///
    /// Returns an error if the server thread failed or panicked.
    pub fn shutdown(self) -> io::Result<()> {
        self.stop.store(true, Ordering::Relaxed);
        self.server.unblock();
        self.thread
            .join()
            .map_err(|_| io::Error::other("preview server thread panicked"))?
    }
}

// ============================================================================
// Server Implementation
// ============================================================================

const MAX_ATTACHMENT_WORKERS: usize = 8;

fn run_server(
    server: &Server,
    storage: &Arc<MemoryStorage>,
    config: &PreviewConfig,
    stop: &AtomicBool,
) -> io::Result<()> {
    let mut workers = Vec::new();
    let result = loop {
        if stop.load(Ordering::Relaxed) {
            break Ok(());
        }
        let request = server.recv();
        if stop.load(Ordering::Relaxed) {
            break Ok(());
        }
        match request {
            Ok(request) => handle_request(request, storage, config, &mut workers),
            Err(error) => break Err(error),
        }
    };

    for worker in workers {
        let _ = worker.join();
    }
    result
}

fn handle_request(
    request: Request,
    storage: &Arc<MemoryStorage>,
    config: &PreviewConfig,
    workers: &mut Vec<JoinHandle<()>>,
) {
    let method = request.method().clone();
    let path = request.url().to_string();

    // Parse query string for CSP nonce overrides
    let (path, query) = parse_path_and_query(&path);

    let response = match (&method, path) {
        (Method::Get, "/") => handle_index(storage, config, &query),
        (Method::Get, "/json") => handle_list_json(storage),
        (Method::Post, "/clear") => handle_clear(storage),
        (Method::Get, p) => match parse_attachment_path(p) {
            Some((id, idx)) => {
                dispatch_attachment(request, id, idx, storage, workers);
                return;
            }
            None => handle_dynamic_route(p, storage),
        },
        _ => not_found(),
    };

    let _ = request.respond(response);
}

fn parse_attachment_path(path: &str) -> Option<(&str, usize)> {
    let path = path.strip_prefix('/').unwrap_or(path);
    let (id, idx) = path.split_once("/attachments/")?;
    if is_uuid(id) {
        Some((id, idx.parse().ok()?))
    } else {
        None
    }
}

fn dispatch_attachment(
    request: Request,
    id: &str,
    idx: usize,
    storage: &Arc<MemoryStorage>,
    workers: &mut Vec<JoinHandle<()>>,
) {
    workers.retain(|worker| !worker.is_finished());
    if workers.len() >= MAX_ATTACHMENT_WORKERS {
        let _ = request.respond(Response::empty(503));
        return;
    }

    let id = id.to_owned();
    let storage = Arc::clone(storage);
    match thread::Builder::new().spawn(move || {
        let _ = request.respond(handle_attachment(&id, idx, &storage));
    }) {
        Ok(worker) => workers.push(worker),
        // tiny_http sends a 500 when the unhandled Request is dropped.
        Err(error) => tracing::warn!(
            error_kind = ?error.kind(),
            "could not start preview attachment worker"
        ),
    }
}

fn handle_dynamic_route(path: &str, storage: &Arc<MemoryStorage>) -> Response<io::Cursor<Vec<u8>>> {
    // Strip leading slash
    let path = path.strip_prefix('/').unwrap_or(path);

    // Check for /{uuid}/html
    if let Some(id) = path.strip_suffix("/html") {
        if is_uuid(id) {
            return handle_email_html(id, storage);
        }
    }

    // Check for /{uuid} (single email)
    if is_uuid(path) {
        return handle_view_email(path, storage);
    }

    not_found()
}

// ============================================================================
// Route Handlers
// ============================================================================

fn handle_index(
    storage: &Arc<MemoryStorage>,
    config: &PreviewConfig,
    query: &QueryParams,
) -> Response<io::Cursor<Vec<u8>>> {
    let emails = core::list_emails(storage);
    let script_nonce = query
        .get("script_nonce")
        .or(config.script_nonce.as_deref())
        .map(String::from);
    let style_nonce = query
        .get("style_nonce")
        .or(config.style_nonce.as_deref())
        .map(String::from);

    let html = core::render_index(&emails, script_nonce, style_nonce);
    html_response(html)
}

fn handle_list_json(storage: &Arc<MemoryStorage>) -> Response<io::Cursor<Vec<u8>>> {
    let emails = core::list_emails(storage);
    let response = EmailListResponse { data: emails };
    json_response(&response)
}

fn handle_view_email(id: &str, storage: &Arc<MemoryStorage>) -> Response<io::Cursor<Vec<u8>>> {
    match core::get_email(storage, id) {
        Some(email) => json_response(&email),
        None => not_found(),
    }
}

fn handle_email_html(id: &str, storage: &Arc<MemoryStorage>) -> Response<io::Cursor<Vec<u8>>> {
    match core::get_email_html(storage, id) {
        Some(html) => match Header::from_bytes("Content-Security-Policy", "sandbox") {
            Ok(header) => html_response(html).with_header(header),
            Err(_) => internal_server_error(),
        },
        None => not_found(),
    }
}

fn handle_attachment(
    id: &str,
    idx: usize,
    storage: &Arc<MemoryStorage>,
) -> Response<io::Cursor<Vec<u8>>> {
    match core::get_attachment(storage, id, idx) {
        Ok(AttachmentData {
            data,
            filename,
            content_type,
        }) => {
            let content_type = if content_type.chars().any(char::is_control) {
                "application/octet-stream"
            } else {
                &content_type
            };
            let content_type = Header::from_bytes("Content-Type", content_type)
                .or_else(|_| Header::from_bytes("Content-Type", "application/octet-stream"));
            let disposition = Header::from_bytes(
                "Content-Disposition",
                core::content_disposition_attachment(&filename).as_bytes(),
            )
            .or_else(|_| Header::from_bytes("Content-Disposition", "attachment"));

            match (content_type, disposition) {
                (Ok(content_type), Ok(disposition)) => Response::from_data(data)
                    .with_header(content_type)
                    .with_header(disposition),
                _ => internal_server_error(),
            }
        }
        Err(AttachmentError::NotFound) => not_found(),
        Err(AttachmentError::Read(error)) => {
            tracing::warn!(
                error_kind = error.kind(),
                "could not read preview attachment"
            );
            internal_server_error()
        }
    }
}

fn handle_clear(storage: &Arc<MemoryStorage>) -> Response<io::Cursor<Vec<u8>>> {
    core::clear_emails(storage);
    Response::from_data(Vec::new()).with_status_code(StatusCode(204))
}

// ============================================================================
// Response Helpers
// ============================================================================

fn html_response(body: String) -> Response<io::Cursor<Vec<u8>>> {
    let header = Header::from_bytes("Content-Type", "text/html; charset=utf-8")
        .expect("static content-type header is valid");
    Response::from_data(body.into_bytes()).with_header(header)
}

fn json_response<T: serde::Serialize>(data: &T) -> Response<io::Cursor<Vec<u8>>> {
    let body = match serde_json::to_vec(data) {
        Ok(body) => body,
        Err(_) => return internal_server_error(),
    };
    let header =
        Header::from_bytes("Content-Type", "application/json").expect("static header is valid");
    Response::from_data(body).with_header(header)
}

fn not_found() -> Response<io::Cursor<Vec<u8>>> {
    Response::from_data(Vec::new()).with_status_code(StatusCode(404))
}

fn internal_server_error() -> Response<io::Cursor<Vec<u8>>> {
    Response::from_data(Vec::new()).with_status_code(StatusCode(500))
}

// ============================================================================
// Utilities
// ============================================================================

/// Check if a string looks like a UUID (36 chars, correct format).
fn is_uuid(s: &str) -> bool {
    s.len() == 36 && uuid::Uuid::try_parse(s).is_ok()
}

/// Simple query parameter storage.
struct QueryParams {
    params: Vec<(String, String)>,
}

impl QueryParams {
    fn get(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// Parse path and query string from URL.
fn parse_path_and_query(url: &str) -> (&str, QueryParams) {
    let (path, query_str) = url.split_once('?').unwrap_or((url, ""));

    let params = query_str
        .split('&')
        .filter(|s| !s.is_empty())
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            Some((k.to_string(), v.to_string()))
        })
        .collect();

    (path, QueryParams { params })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_uuid() {
        assert!(is_uuid("550e8400-e29b-41d4-a716-446655440000"));
        assert!(is_uuid("00000000-0000-0000-0000-000000000000"));
        assert!(is_uuid("ffffffff-ffff-ffff-ffff-ffffffffffff"));

        assert!(!is_uuid("not-a-uuid"));
        assert!(!is_uuid("550e8400e29b41d4a716446655440000"));
        assert!(!is_uuid("{550e8400-e29b-41d4-a716-446655440000}"));
        assert!(!is_uuid("550e8400-e29b-41d4-a716-44665544000")); // Too short
        assert!(!is_uuid("550e8400-e29b-41d4-a716-4466554400000")); // Too long
        assert!(!is_uuid("550e8400xe29b-41d4-a716-446655440000")); // Wrong separator
        assert!(!is_uuid("550g8400-e29b-41d4-a716-446655440000")); // Invalid hex char
    }

    #[test]
    fn json_serialization_failure_returns_500() {
        let unsupported = std::collections::HashMap::from([([0], 1)]);
        assert_eq!(json_response(&unsupported).status_code(), StatusCode(500));
    }

    #[test]
    fn spawned_server_handles_requests_and_shuts_down() {
        let storage = MemoryStorage::shared();
        let server = PreviewServer::new("127.0.0.1:0", Arc::clone(&storage)).unwrap();
        let address = server.server.server_addr();
        let handle = server.spawn();

        let response = ureq::get(&format!("http://{address}/json"))
            .timeout(std::time::Duration::from_secs(5))
            .call()
            .unwrap();
        assert_eq!(response.status(), 200);

        handle.shutdown().unwrap();
        assert_eq!(Arc::strong_count(&storage), 1);
    }

    #[cfg(unix)]
    #[test]
    fn json_responds_while_attachment_read_is_blocked() {
        use std::fs::{self, OpenOptions};
        use std::io::Write;
        use std::process::Command;
        use std::sync::mpsc;
        use std::time::Duration;

        use crate::{Attachment, Email, Storage};

        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        assert!(Command::new("mkfifo")
            .arg(&path)
            .status()
            .unwrap()
            .success());

        let attachment = Attachment::from_path_lazy(&path).unwrap();
        let storage = MemoryStorage::shared();
        let id = storage.push(Email::new().attachment(attachment));
        let server = PreviewServer::new("127.0.0.1:0", storage).unwrap();
        let address = server.server.server_addr();
        let handle = server.spawn();

        let (opened_tx, opened_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let writer_path = path.clone();
        let writer = thread::spawn(move || {
            let mut file = OpenOptions::new().write(true).open(writer_path).unwrap();
            opened_tx.send(()).unwrap();
            if release_rx.recv_timeout(Duration::from_secs(15)).is_ok() {
                file.write_all(b"attachment").unwrap();
            }
        });
        let download_url = format!("http://{address}/{id}/attachments/0");
        let download = thread::spawn(move || {
            ureq::get(&download_url)
                .timeout(Duration::from_secs(15))
                .call()
                .unwrap()
                .into_string()
                .unwrap()
        });

        // The FIFO writer opens only once the attachment reader opens its end.
        let opened = opened_rx.recv_timeout(Duration::from_secs(5));
        fs::remove_file(path).unwrap();
        opened.unwrap();

        let json = ureq::get(&format!("http://{address}/json"))
            .timeout(Duration::from_secs(5))
            .call();
        release_tx.send(()).unwrap();
        writer.join().unwrap();
        let download = download.join().unwrap();
        handle.shutdown().unwrap();

        assert_eq!(json.unwrap().status(), 200);
        assert_eq!(download, "attachment");
    }

    #[test]
    fn standalone_attachment_headers_escape_filename_and_reject_controls_in_type() {
        use crate::{Attachment, Email, Storage};

        let storage = MemoryStorage::shared();
        let attachment = Attachment::from_bytes("a\\b\"\r\n\0.txt", vec![1])
            .content_type("text/plain\r\nX-Test: invalid");
        let id = storage.push(Email::new().attachment(attachment));
        let response = handle_attachment(&id, 0, &storage);

        assert_eq!(response.status_code(), StatusCode(200));
        assert!(response.headers().iter().any(|header| {
            header.field.equiv("Content-Disposition")
                && header.value.as_str() == r#"attachment; filename="a\\b\".txt""#
        }));
        assert!(response.headers().iter().any(|header| {
            header.field.equiv("Content-Type")
                && header.value.as_str() == "application/octet-stream"
        }));
    }

    #[test]
    fn attachment_file_read_failure_is_distinct_from_missing_email() {
        use crate::{Attachment, Email, Storage};

        let storage = MemoryStorage::shared();
        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::write(&path, b"attachment").unwrap();
        let attachment = Attachment::from_path_lazy(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let id = storage.push(Email::new().attachment(attachment));

        assert_eq!(
            handle_attachment(&id, 0, &storage).status_code(),
            StatusCode(500)
        );
        assert_eq!(
            handle_attachment("not-a-stored-id", 0, &storage).status_code(),
            StatusCode(404)
        );
    }

    #[test]
    fn test_parse_path_and_query() {
        let (path, query) = parse_path_and_query("/");
        assert_eq!(path, "/");
        assert!(query.get("foo").is_none());

        let (path, query) = parse_path_and_query("/?script_nonce=abc123");
        assert_eq!(path, "/");
        assert_eq!(query.get("script_nonce"), Some("abc123"));

        let (path, query) = parse_path_and_query("/?a=1&b=2");
        assert_eq!(path, "/");
        assert_eq!(query.get("a"), Some("1"));
        assert_eq!(query.get("b"), Some("2"));
    }
}
