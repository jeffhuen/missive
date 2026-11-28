//! Standalone preview server using tiny_http.
//!
//! A lightweight, zero-framework email preview server for development.
//!
//! # Example
//!
//! ```rust,no_run
//! # fn main() -> std::io::Result<()> {
//! use missive::providers::LocalMailer;
//! use missive::preview::serve;
//!
//! let mailer = LocalMailer::new();
//! let storage = mailer.storage();
//!
//! // Blocking - runs until error or shutdown
//! serve("127.0.0.1:3025", storage)?;
//! # Ok(())
//! # }
//! ```

use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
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
/// ```rust,no_run
/// # fn main() -> std::io::Result<()> {
/// use missive::providers::LocalMailer;
/// use missive::preview::serve;
///
/// let mailer = LocalMailer::new();
/// serve("127.0.0.1:3025", mailer.storage())?;
/// # Ok(())
/// # }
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
/// ```rust,no_run
/// # fn main() -> std::io::Result<()> {
/// use missive::providers::LocalMailer;
/// use missive::preview::PreviewServer;
///
/// let mailer = LocalMailer::new();
/// let server = PreviewServer::new("127.0.0.1:3025", mailer.storage())?;
///
/// // Run in background
/// let handle = server.spawn();
///
/// // Shutdown when done
/// handle.shutdown()?;
/// # Ok(())
/// # }
/// ```
pub struct PreviewServer {
    server: Arc<Server>,
    storage: Arc<MemoryStorage>,
    config: PreviewConfig,
}

impl std::fmt::Debug for PreviewServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreviewServer")
            .field("addr", &self.server.server_addr())
            .field("stored_emails", &self.storage.len_if_unpoisoned())
            .field("has_script_nonce", &self.config.script_nonce.is_some())
            .field("has_style_nonce", &self.config.style_nonce.is_some())
            .finish_non_exhaustive()
    }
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

impl std::fmt::Debug for PreviewServerHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreviewServerHandle")
            .field("addr", &self.server.server_addr())
            .field("stopped", &self.stop.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl PreviewServerHandle {
    /// Stop the server and wait for its request-handling thread to finish.
    ///
    /// Waits for in-progress requests and requests already queued behind them.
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

// Requests without a peer address share one queue, so none can overtake a pending response.
// shortcut: the backlog is unbounded until the transport supports per-connection backpressure.
type ConnectionQueues = Mutex<HashMap<Option<SocketAddr>, VecDeque<Request>>>;

fn run_server(
    server: &Server,
    storage: &Arc<MemoryStorage>,
    config: &PreviewConfig,
    stop: &AtomicBool,
) -> io::Result<()> {
    let queues = Arc::new(ConnectionQueues::default());
    let mut workers: Vec<JoinHandle<()>> = Vec::new();
    let mut result = loop {
        if stop.load(Ordering::Relaxed) {
            break Ok(());
        }
        let request = server.recv();
        let joined = workers
            .extract_if(.., |worker| worker.is_finished())
            .try_for_each(join_worker);
        if stop.load(Ordering::Relaxed) || joined.is_err() {
            if let Ok(request) = request {
                // Dropping a tiny_http Request sends a response too.
                let peer = request.remote_addr().copied();
                drop(enqueue_if_active(request, peer, &queues));
            }
            break joined;
        }
        match request {
            Ok(request) => dispatch_request(request, storage, config, &queues, &mut workers),
            Err(error) => break Err(error),
        }
    };

    for worker in workers {
        result = result.and(join_worker(worker));
    }
    result
}

fn join_worker(worker: JoinHandle<()>) -> io::Result<()> {
    worker
        .join()
        .map_err(|_| io::Error::other("preview attachment worker panicked"))
}

fn enqueue_if_active(
    request: Request,
    peer: Option<SocketAddr>,
    queues: &ConnectionQueues,
) -> Option<Request> {
    // tiny_http writes responses in request order on each socket. Let the worker
    // send later responses so the receive loop never waits for its earlier response.
    if let Some(queue) = queues
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_mut(&peer)
    {
        queue.push_back(request);
        None
    } else {
        Some(request)
    }
}

fn dispatch_request(
    request: Request,
    storage: &Arc<MemoryStorage>,
    config: &PreviewConfig,
    queues: &Arc<ConnectionQueues>,
    workers: &mut Vec<JoinHandle<()>>,
) {
    let peer = request.remote_addr().copied();
    let Some(request) = enqueue_if_active(request, peer, queues) else {
        return;
    };

    let url = request.url();
    let path = url.split_once('?').map_or(url, |(path, _)| path);
    if request.method() != &Method::Get || parse_attachment_path(path).is_none() {
        handle_request(request, storage, config);
    } else if workers.len() >= MAX_ATTACHMENT_WORKERS {
        // No unfinished response on this connection, so this 503 can be sent inline.
        let _ = request.respond(Response::empty(503));
    } else {
        queues
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(peer, VecDeque::new());
        let worker_queues = Arc::clone(queues);
        let storage = Arc::clone(storage);
        let config = config.clone();
        match thread::Builder::new().spawn(move || {
            let mut request = request;
            loop {
                handle_request(request, &storage, &config);
                let mut queues = worker_queues.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(next) = queues.get_mut(&peer).and_then(VecDeque::pop_front) {
                    request = next;
                } else {
                    queues.remove(&peer);
                    break;
                }
            }
        }) {
            Ok(worker) => workers.push(worker),
            Err(error) => {
                queues
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&peer);
                // tiny_http sends a 500 when the unhandled Request is dropped.
                tracing::warn!(
                    error_kind = ?error.kind(),
                    "could not start preview attachment worker"
                );
            }
        }
    }
}

fn handle_request(request: Request, storage: &Arc<MemoryStorage>, config: &PreviewConfig) {
    let (path, query) = parse_path_and_query(request.url());
    let response = match (request.method(), path) {
        (Method::Get, "/") => handle_index(storage, config, &query),
        (Method::Get, "/json") => handle_list_json(storage),
        (Method::Post, "/clear") => handle_clear(storage),
        (Method::Get, p) => match parse_attachment_path(p) {
            Some((id, idx)) => handle_attachment(id, idx, storage),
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

fn handle_dynamic_route(path: &str, storage: &Arc<MemoryStorage>) -> Response<io::Cursor<Vec<u8>>> {
    // Strip leading slash
    let path = path.strip_prefix('/').unwrap_or(path);

    // Check for /{uuid}/html
    if let Some(id) = path.strip_suffix("/html")
        && is_uuid(id)
    {
        return handle_email_html(id, storage);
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
    let script_nonce = query.get("script_nonce").or(config.script_nonce.as_deref());
    let style_nonce = query.get("style_nonce").or(config.style_nonce.as_deref());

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
            let content_type =
                Header::from_bytes("Content-Type", core::safe_content_type(&content_type))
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
    match Header::from_bytes("Content-Type", "text/html; charset=utf-8") {
        Ok(header) => Response::from_data(body.into_bytes()).with_header(header),
        Err(()) => internal_server_error(),
    }
}

fn json_response<T: serde::Serialize>(data: &T) -> Response<io::Cursor<Vec<u8>>> {
    let body = match serde_json::to_vec(data) {
        Ok(body) => body,
        Err(_) => return internal_server_error(),
    };
    match Header::from_bytes("Content-Type", "application/json") {
        Ok(header) => Response::from_data(body).with_header(header),
        Err(()) => internal_server_error(),
    }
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
    fn separate_connection_responds_while_download_and_pipeline_wait() {
        use std::fs::{self, OpenOptions};
        use std::io::{Read, Write};
        use std::net::TcpStream;
        use std::process::Command;
        use std::sync::mpsc;
        use std::time::Duration;

        use crate::{Attachment, Email, Storage};

        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        assert!(
            Command::new("mkfifo")
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );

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
        let mut pipeline = TcpStream::connect(address.to_string()).unwrap();
        pipeline
            .write_all(
                format!(
                    "GET /{id}/attachments/0 HTTP/1.1\r\nHost: localhost\r\n\r\n\
                     GET /json HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
                )
                .as_bytes(),
            )
            .unwrap();

        // The FIFO writer opens only once the attachment reader opens its end.
        let opened = opened_rx.recv_timeout(Duration::from_secs(5));
        fs::remove_file(path).unwrap();
        opened.unwrap();

        pipeline
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let pending = pipeline.peek(&mut [0]);
        let json = ureq::get(&format!("http://{address}/json"))
            .timeout(Duration::from_secs(5))
            .call();

        release_tx.send(()).unwrap();
        writer.join().unwrap();
        pipeline
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut responses = String::new();
        pipeline.read_to_string(&mut responses).unwrap();
        handle.shutdown().unwrap();

        assert!(matches!(
            pending.unwrap_err().kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
        ));
        assert_eq!(json.unwrap().status(), 200);

        let (download_headers, rest) = responses.split_once("\r\n\r\n").unwrap();
        assert!(download_headers.starts_with("HTTP/1.1 200 "));
        let (json_headers, body) = rest
            .strip_prefix("attachment")
            .unwrap()
            .split_once("\r\n\r\n")
            .unwrap();
        assert!(json_headers.starts_with("HTTP/1.1 200 "));
        let list: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(list["data"][0]["id"], id);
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
