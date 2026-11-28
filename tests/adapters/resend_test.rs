//! Resend adapter tests.
//!
//! Ported from Swoosh's resend_test.exs

use jiff::Timestamp;
use missive::providers::{ResendEmailExt, ResendMailer};
use missive::{Attachment, Email, MailError, Mailer, PreparedEmail};
use serde_json::json;
use std::fs;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

// ============================================================================
// Helper Functions
// ============================================================================

fn valid_email() -> Email {
    Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .text_body("Hello")
}

fn success_response() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "id": "049b9217-30b5-4f61-a8e3-4d2d12f9f5a7"
    }))
}

// ============================================================================
// Basic Delivery Tests
// ============================================================================

#[tokio::test]
async fn successful_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let expected_user_agent = format!("missive/{}", missive::VERSION);

    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(header("Authorization", "Bearer re_123456789"))
        .and(header("Content-Type", "application/json"))
        .and(header("User-Agent", expected_user_agent.as_str()))
        .and(body_json(json!({
            "from": "tony.stark@example.com",
            "to": ["steve.rogers@example.com"],
            "subject": "Hello, Avengers!",
            "html": "<h1>Hello</h1>",
            "text": "Hello"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
    let delivery = result.unwrap();
    assert_eq!(delivery.message_id, "049b9217-30b5-4f61-a8e3-4d2d12f9f5a7");
}

#[tokio::test]
async fn text_only_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(body_json(json!({
            "from": "tony.stark@example.com",
            "to": ["steve.rogers@example.com"],
            "subject": "Hello, Avengers!",
            "text": "Hello"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn html_only_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>");

    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(body_json(json!({
            "from": "tony.stark@example.com",
            "to": ["steve.rogers@example.com"],
            "subject": "Hello, Avengers!",
            "html": "<h1>Hello</h1>"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

// ============================================================================
// All Fields Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_all_fields_returns_ok() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to(("Steve Rogers", "steve.rogers@example.com"))
        .to("bruce.banner@example.com")
        .reply_to("hulk.smash@example.com")
        .cc("hulk.smash@example.com")
        .cc(("Janet Pym", "wasp.avengers@example.com"))
        .bcc("thor.odinson@example.com")
        .bcc(("Henry McCoy", "beast.avengers@example.com"))
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

// ============================================================================
// Provider Options Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_tags_returns_ok() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello")
        .provider_option(
            "tags",
            json!([
                {"name": "category", "value": "confirm_email"},
                {"name": "user_id", "value": "123"}
            ]),
        );

    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(body_json(json!({
            "from": "tony.stark@example.com",
            "to": ["steve.rogers@example.com"],
            "subject": "Hello, Avengers!",
            "text": "Hello",
            "tags": [
                {"name": "category", "value": "confirm_email"},
                {"name": "user_id", "value": "123"}
            ]
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn typed_resend_options_are_sent() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());
    let scheduled_at: Timestamp = "2024-12-01T00:00:00Z".parse().unwrap();

    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(header("Idempotency-Key", "welcome-123"))
        .and(body_json(json!({
            "from": "tony.stark@example.com",
            "to": ["steve.rogers@example.com"],
            "subject": "Hello, Avengers!",
            "html": "<h1>Hello</h1>",
            "text": "Hello",
            "tags": [
                {"name": "category", "value": "welcome"},
                {"name": "source", "value": "signup"}
            ],
            "scheduled_at": "2024-12-01T00:00:00Z",
            "template": {
                "id": "welcome-template",
                "variables": {
                    "name": "Steve"
                }
            }
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let email = valid_email()
        .resend_tag("category", "welcome")
        .resend_tag("source", "signup")
        .resend_scheduled_at(scheduled_at)
        .resend_idempotency_key("welcome-123")
        .resend_template(json!({
            "id": "welcome-template",
            "variables": {
                "name": "Steve"
            }
        }))
        .unwrap();

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_scheduled_at_returns_ok() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello")
        .provider_option("scheduled_at", "2024-08-05T11:52:01.858Z");

    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(body_json(json!({
            "from": "tony.stark@example.com",
            "to": ["steve.rogers@example.com"],
            "subject": "Hello, Avengers!",
            "text": "Hello",
            "scheduled_at": "2024-08-05T11:52:01.858Z"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_formats_named_and_idn_addresses_for_provider_api() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let email = Email::new()
        .from(("Tony, \"Iron\" Stark", "tony@例え.jp"))
        .to(("Steve, Rogers", "steve@例え.jp"))
        .reply_to(("Pepper \"Rescue\" Potts", "pepper@例え.jp"))
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(body_json(json!({
            "from": "\"Tony, \\\"Iron\\\" Stark\" <tony@xn--r8jz45g.jp>",
            "to": ["\"Steve, Rogers\" <steve@xn--r8jz45g.jp>"],
            "reply_to": "\"Pepper \\\"Rescue\\\" Potts\" <pepper@xn--r8jz45g.jp>",
            "subject": "Hello, Avengers!",
            "text": "Hello"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_custom_headers_returns_ok() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello")
        .header("X-Custom-Header", "CustomValue")
        .header("X-Another-Header", "AnotherValue");

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_sets_content_id_only_for_inline_attachments() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("test-api-key").base_url(server.uri());
    let email = valid_email()
        .attachment(
            Attachment::from_bytes("logo.png", vec![1, 2, 3])
                .inline()
                .content_id("custom-logo"),
        )
        .attachment(
            serde_json::from_value(json!({
                "filename": "fallback.png",
                "content_type": "image/png",
                "data": [1, 2, 3],
                "disposition": "Inline"
            }))
            .unwrap(),
        )
        .attachment(
            Attachment::from_bytes("report.txt", b"Report".to_vec()).content_id("not-inline"),
        );

    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(body_json(json!({
            "from": "tony.stark@example.com",
            "to": ["steve.rogers@example.com"],
            "text": "Hello",
            "html": "<h1>Hello</h1>",
            "subject": "Hello, Avengers!",
            "attachments": [
                {"filename": "logo.png", "content_type": "image/png", "content": "AQID", "content_id": "custom-logo"},
                {"filename": "fallback.png", "content_type": "image/png", "content": "AQID", "content_id": "fallback.png"},
                {"filename": "report.txt", "content_type": "text/plain", "content": "UmVwb3J0"}
            ]
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();
}

#[tokio::test]
async fn deliver_with_missing_lazy_attachment_returns_attachment_error() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());
    let path = std::env::temp_dir().join(format!(
        "missive-resend-missing-attachment-{}.txt",
        std::process::id()
    ));
    fs::write(&path, b"content").unwrap();

    let email = valid_email().attachment(Attachment::from_path_lazy(&path).unwrap());
    fs::remove_file(&path).unwrap();

    let err = mailer.deliver(&email).await.unwrap_err();
    assert!(matches!(err, MailError::AttachmentFileNotFound(_)));
}

#[tokio::test]
async fn deliver_with_lazy_attachment_sends_file_contents() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());
    let filename = format!("missive-resend-lazy-attachment-{}.txt", std::process::id());
    let attachment_path = std::env::temp_dir().join(&filename);
    fs::write(&attachment_path, b"assemble").unwrap();

    let email = valid_email().attachment(Attachment::from_path_lazy(&attachment_path).unwrap());

    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(body_json(json!({
            "from": "tony.stark@example.com",
            "to": ["steve.rogers@example.com"],
            "subject": "Hello, Avengers!",
            "html": "<h1>Hello</h1>",
            "text": "Hello",
            "attachments": [{
                "filename": filename,
                "content": "YXNzZW1ibGU=",
                "content_type": "text/plain"
            }]
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    fs::remove_file(&attachment_path).unwrap();

    assert!(result.is_ok());
}

// ============================================================================
// Error Response Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_400_response() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "statusCode": 400,
            "message": "Missing required field: 'to'",
            "name": "validation_error"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(400));
    assert_eq!(err.provider_code(), Some("validation_error"));
    assert!(err.to_string().contains("validation_error"));
    assert!(!err.to_string().contains("Missing required field"));
}

#[tokio::test]
async fn deliver_with_429_response() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(ResponseTemplate::new(429).set_body_json(json!({
            "statusCode": 429,
            "message": "Too many requests",
            "name": "rate_limit_exceeded"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert!(err.to_string().contains("rate_limit_exceeded"));
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(429));
    assert_eq!(err.provider_code(), Some("rate_limit_exceeded"));
    match err {
        MailError::ProviderError {
            provider,
            status,
            code,
            ..
        } => {
            assert_eq!(provider, "resend");
            assert_eq!(status, Some(429));
            assert_eq!(code.as_deref(), Some("rate_limit_exceeded"));
        }
        other => panic!("expected provider error, got {other:?}"),
    }
}

#[tokio::test]
async fn deliver_with_500_response() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(ResponseTemplate::new(500).set_body_string("Internal Server Error"))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(500));
    assert_eq!(err.provider_code(), None);
    assert!(err.to_string().contains("HTTP 500"));
    assert!(!err.to_string().contains("Unknown error"));
    assert!(!err.to_string().contains("Internal Server Error"));
}

#[tokio::test]
async fn deliver_with_pii_json_and_502_html_never_leaks_pii() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());
    let sensitive = "secret-recipient@example.com";

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "statusCode": 400,
            "message": format!("Invalid recipient {sensitive}"),
            "name": "validation_error"
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;

    let json_err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(json_err.provider_status(), Some(400));
    assert_eq!(json_err.provider_code(), Some("validation_error"));
    assert!(!format!("{json_err}").contains(sensitive));
    assert!(!format!("{json_err:?}").contains(sensitive));

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(ResponseTemplate::new(502).set_body_string(format!(
            "<html><body>Bad Gateway for {sensitive}</body></html>"
        )))
        .expect(1)
        .mount(&server)
        .await;

    let html_err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(html_err.kind(), "provider_error");
    assert_eq!(html_err.provider_status(), Some(502));
    assert_eq!(html_err.provider_code(), None);
    assert!(html_err.to_string().contains("HTTP 502"));
    assert!(!html_err.to_string().contains("Unknown error"));
    assert!(!format!("{html_err}").contains(sensitive));
    assert!(!format!("{html_err:?}").contains(sensitive));
}

#[tokio::test]
async fn deliver_rejects_oversized_response_body() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());
    let oversized = vec![b'x'; 1024 * 1024 + 1];

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(oversized))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(200));
    assert!(err.to_string().contains("exceeded size limit"));
}

#[tokio::test]
async fn deliver_never_leaks_credential_shaped_error_code() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());
    let credential = "re_live_secret_token_1234567890";

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "statusCode": 401,
            "name": credential,
            "message": format!("Invalid key {credential}")
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(401));
    assert_eq!(err.provider_code(), None);
    assert!(!format!("{err}").contains(credential));
    assert!(!format!("{err:?}").contains(credential));
}

#[tokio::test]
async fn deliver_preserves_http_status_when_error_body_is_truncated() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let sensitive = "secret-recipient@example.com";

    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut req_buf = [0u8; 2048];
        let _ = socket.read(&mut req_buf).await;
        let truncated = format!(
            "HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{{\"name\":\"rate_limit_exceeded\",\"message\":\"{sensitive}"
        );
        socket.write_all(truncated.as_bytes()).await.unwrap();
        let _ = socket.shutdown().await;
    });

    let mailer = ResendMailer::new("re_123456789").base_url(format!("http://{addr}"));
    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    server.await.unwrap();

    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(429));
    assert_eq!(err.provider_code(), None);
    assert_eq!(
        err.to_string(),
        "provider error (resend): failed to read response body"
    );
    assert!(!format!("{err}").contains(sensitive));
    assert!(!format!("{err:?}").contains(sensitive));
    assert!(!format!("{err}").contains("127.0.0.1"));
    assert!(!format!("{err:?}").contains("127.0.0.1"));
}

// ============================================================================
// Validation Tests
// ============================================================================

#[tokio::test]
async fn deliver_without_from_returns_error() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let email = Email::new()
        .to("steve.rogers@example.com")
        .subject("Hello!")
        .text_body("Hi");

    let result = mailer.deliver(&email).await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("from"));
}

#[tokio::test]
async fn deliver_without_to_returns_error() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hi");

    let result = mailer.deliver(&email).await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("to"));
}

// ============================================================================
// Batch Delivery Tests (validate_batch)
// ============================================================================

#[test]
fn validate_batch_rejects_scheduled_at() {
    let mailer = ResendMailer::new("re_123456789");

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Test")
        .text_body("Test")
        .provider_option("scheduled_at", "2024-08-05T11:52:01.858Z");

    let email = PreparedEmail::new(email).unwrap();
    let result = mailer.validate_batch(&[email]);
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("scheduled_at"));
}

#[test]
fn validate_batch_rejects_attachments() {
    let mailer = ResendMailer::new("re_123456789");

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("With attachment")
        .text_body("See attached")
        .attachment(Attachment::from_bytes("file.txt", b"Content".to_vec()));

    let email = PreparedEmail::new(email).unwrap();
    let result = mailer.validate_batch(&[email]);
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("attachments"));
}

#[test]
fn validate_batch_rejects_if_any_email_has_scheduled_at() {
    let mailer = ResendMailer::new("re_123456789");

    let email1 = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Test 1")
        .text_body("Test");

    let email2 = Email::new()
        .from("tony.stark@example.com")
        .to("natasha.romanova@example.com")
        .subject("Test 2")
        .text_body("Test")
        .provider_option("scheduled_at", "2024-08-05T11:52:01.858Z");

    let email1 = PreparedEmail::new(email1).unwrap();
    let email2 = PreparedEmail::new(email2).unwrap();
    let result = mailer.validate_batch(&[email1, email2]);
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("scheduled_at"));
}

#[test]
fn validate_batch_rejects_if_any_email_has_attachments() {
    let mailer = ResendMailer::new("re_123456789");

    let email1 = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Test 1")
        .text_body("Test");

    let email2 = Email::new()
        .from("tony.stark@example.com")
        .to("natasha.romanova@example.com")
        .subject("Test 2")
        .text_body("Test")
        .attachment(Attachment::from_bytes("file.txt", b"Content".to_vec()));

    let email1 = PreparedEmail::new(email1).unwrap();
    let email2 = PreparedEmail::new(email2).unwrap();
    let result = mailer.validate_batch(&[email1, email2]);
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("attachments"));
}

// ============================================================================
// Template Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_template_returns_ok() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello!")
        .provider_option(
            "template",
            json!({
                "id": "tmpl_123",
                "data": {"name": "Steve"}
            }),
        );

    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(body_json(json!({
            "from": "tony.stark@example.com",
            "to": ["steve.rogers@example.com"],
            "subject": "Hello!",
            "template": {
                "id": "tmpl_123",
                "data": {"name": "Steve"}
            }
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_idempotency_key_sets_header() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option("idempotency_key", "unique-key-123");

    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(header("Idempotency-Key", "unique-key-123"))
        .and(body_json(json!({
            "from": "tony.stark@example.com",
            "to": ["steve.rogers@example.com"],
            "subject": "Hello!",
            "text": "Hello"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

// ============================================================================
// Batch Delivery Tests (deliver_many)
// ============================================================================

#[tokio::test]
async fn deliver_many_with_empty_list_returns_ok() {
    let mailer = ResendMailer::new("re_123456789");
    let result = mailer.deliver_many(&[]).await;
    assert!(result.is_ok());
    assert!(result.unwrap().is_empty());
}

#[tokio::test]
async fn deliver_many_with_two_emails_returns_ok() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let email1 = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello Steve!")
        .text_body("Hi Steve");

    let email2 = Email::new()
        .from("tony.stark@example.com")
        .to("natasha.romanova@example.com")
        .subject("Hello Natasha!")
        .text_body("Hi Natasha");

    Mock::given(method("POST"))
        .and(path("/emails/batch"))
        .and(body_json(json!([
            {
                "from": "tony.stark@example.com",
                "to": ["steve.rogers@example.com"],
                "subject": "Hello Steve!",
                "text": "Hi Steve"
            },
            {
                "from": "tony.stark@example.com",
                "to": ["natasha.romanova@example.com"],
                "subject": "Hello Natasha!",
                "text": "Hi Natasha"
            }
        ])))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [
                {"id": "msg-id-1"},
                {"id": "msg-id-2"}
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver_many(&[email1, email2]).await;
    assert!(result.is_ok());
    let results = result.unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].message_id, "msg-id-1");
    assert_eq!(results[1].message_id, "msg-id-2");
}

// ============================================================================
// Provider Name Test
// ============================================================================

#[test]
fn provider_name_returns_resend() {
    let mailer = ResendMailer::new("re_123456789");
    assert_eq!(mailer.provider_name(), "resend");
}

// ============================================================================
// Duplicate-Recipient Delivery Tests
// ============================================================================

#[tokio::test]
async fn deliver_deduplicates_recipients_with_to_cc_bcc_precedence() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to(("Steve Primary", "steve@Example.COM"))
        .to("Steve@example.com")
        .to("user@例え.jp")
        .cc("steve@example.com")
        .cc("bruce@example.com")
        .bcc("steve@EXAMPLE.com")
        .bcc("bruce@Example.COM")
        .bcc("user@xn--r8jz45g.jp")
        .bcc("natasha@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(body_json(json!({
            "from": "tony.stark@example.com",
            "to": [
                "\"Steve Primary\" <steve@example.com>",
                "Steve@example.com",
                "user@xn--r8jz45g.jp"
            ],
            "cc": ["bruce@example.com"],
            "bcc": ["natasha@example.com"],
            "subject": "Hello, Avengers!",
            "text": "Hello"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_many_deduplicates_recipients_and_omits_empty_cc_bcc() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve@example.com")
        .cc("steve@Example.COM")
        .bcc("steve@EXAMPLE.com")
        .subject("Batch dedup")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/emails/batch"))
        .and(body_json(json!([
            {
                "from": "tony.stark@example.com",
                "to": ["steve@example.com"],
                "subject": "Batch dedup",
                "text": "Hello"
            }
        ])))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "msg-id-1"}]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let results = mailer.deliver_many(&[email]).await.unwrap();
    assert_eq!(results.len(), 1);
}

// ============================================================================
// Typed Provider Options Tests
// ============================================================================

#[tokio::test]
async fn deliver_and_batch_reject_mistyped_provider_options_before_http() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());
    let sensitive = "secret-option-pii@example.com";

    Mock::given(method("POST"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let single_cases = [
        ("tags", json!(sensitive)),
        ("tags", json!(null)),
        ("tags", json!([["env", "prod"]])),
        ("tags", json!([{"name": sensitive}])),
        ("tags", json!([{"name": "k", "value": 123}])),
        ("scheduled_at", json!(12345)),
        ("scheduled_at", json!(null)),
        ("template", json!(sensitive)),
        ("template", json!(["bad"])),
        ("template", json!({"id": false})),
        ("template", json!({"id": ""})),
        ("template", json!({})),
        ("template", json!({"id": "tmpl_1", "variables": false})),
        (
            "template",
            json!({"id": "welcome-template", "variables": {"name": null}}),
        ),
        (
            "template",
            json!({"id": "welcome-template", "variables": {"active": true}}),
        ),
        (
            "template",
            json!({"id": "welcome-template", "variables": {"nested": {"a": 1}}}),
        ),
        (
            "template",
            json!({"id": "welcome-template", "variables": {"items": [1]}}),
        ),
        (
            "template",
            json!({"id": "welcome-template", "data": {"name": null}}),
        ),
        ("template", json!(null)),
        ("idempotency_key", json!(123)),
        ("idempotency_key", json!(null)),
    ];

    for (key, bad_value) in single_cases {
        let email = valid_email().provider_option(key, bad_value);
        let err = mailer
            .deliver(&email)
            .await
            .expect_err("mistyped provider option must fail before HTTP");
        assert!(
            matches!(err, MailError::BuildError(_)),
            "expected BuildError for `{key}`, got {err:?}"
        );
        assert!(err.to_string().contains(key));
        assert!(!err.to_string().contains(sensitive));
        assert!(!format!("{err:?}").contains(sensitive));
    }

    // Batch must also validate option types on every email (including email 2..N),
    // returning BuildError for mistyped scheduled_at instead of UnsupportedFeature.
    let batch_cases = [
        ("tags", json!(sensitive)),
        ("tags", json!([["env", "prod"]])),
        ("template", json!(42)),
        ("template", json!({"id": false})),
        (
            "template",
            json!({"id": "welcome-template", "variables": {"name": null}}),
        ),
        ("idempotency_key", json!(false)),
        ("scheduled_at", json!(null)),
        ("scheduled_at", json!(12345)),
    ];

    for (key, bad_value) in batch_cases {
        let email2 = valid_email()
            .to("natasha.romanova@example.com")
            .provider_option(key, bad_value);
        let err = mailer
            .deliver_many(&[valid_email(), email2])
            .await
            .expect_err("mistyped provider option on batch email 2 must fail before HTTP");
        assert!(
            matches!(err, MailError::BuildError(_)),
            "expected batch BuildError for `{key}`, got {err:?}"
        );
        assert!(err.to_string().contains(key));
        assert!(!err.to_string().contains(sensitive));
    }
}

#[tokio::test]
async fn deliver_and_batch_serialize_headers_as_json_object_in_insertion_order() {
    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Ordered headers")
        .text_body("Hello")
        .header("X-Z-First", "1")
        .header("X-A-Second", "2")
        .header("X-M-Third", "3");

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/emails/batch"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "batch-id-1"}]
        })))
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();
    mailer
        .deliver_many(std::slice::from_ref(&email))
        .await
        .unwrap();

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        let raw = String::from_utf8(request.body.clone()).unwrap();
        assert!(
            raw.contains(r#""headers":{"X-Z-First":"1","X-A-Second":"2","X-M-Third":"3"}"#),
            "expected JSON object headers in deterministic insertion order, got:\n{raw}"
        );
    }
}

#[tokio::test]
async fn deliver_and_batch_reject_duplicate_headers_before_http() {
    use missive::{MailError, PreparedEmail};

    let server = MockServer::start().await;
    let mailer = ResendMailer::new("re_123456789").base_url(server.uri());

    Mock::given(method("POST"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let valid = valid_email();
    let exact_dup = valid_email().header("X-Tag", "1").header("X-Tag", "2");
    let case_dup = valid_email().header("X-Tag", "1").header("x-tag", "2");

    for bad in [&exact_dup, &case_dup] {
        let err = mailer
            .deliver(bad)
            .await
            .expect_err("duplicate headers must fail before HTTP");
        assert!(
            matches!(err, MailError::UnsupportedFeature(ref msg) if msg.contains("Resend") && msg.contains("duplicate header")),
            "unexpected error: {err:?}"
        );

        let err_batch = mailer
            .deliver_many(&[valid.clone(), bad.clone()])
            .await
            .expect_err("duplicate header on batch email 2 must fail before HTTP");
        assert!(matches!(err_batch, MailError::UnsupportedFeature(_)));

        let prepared = vec![
            PreparedEmail::new(valid.clone()).unwrap(),
            PreparedEmail::new(bad.clone()).unwrap(),
        ];
        let err_prepared = mailer
            .deliver_many_prepared(&prepared)
            .await
            .expect_err("deliver_many_prepared must preflight duplicate headers on email 2");
        assert!(matches!(err_prepared, MailError::UnsupportedFeature(_)));
    }
}

#[tokio::test]
async fn deliver_http_connection_refused_strips_url_credentials_and_query_tokens() {
    use missive::{MailerConfig, ResendConfig};
    use std::error::Error as StdError;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let url = format!("http://alice:super_secret_pw@127.0.0.1:{port}/v1?token=secret_q");
    let mailer = MailerConfig::Resend(ResendConfig::new("re_key").unwrap().with_base_url(url))
        .into_mailer()
        .unwrap();

    let err = mailer
        .deliver(&valid_email())
        .await
        .expect_err("connection refused must return MailError::HttpError");
    assert!(
        matches!(err, MailError::HttpError(_)),
        "expected MailError::HttpError, got {err:?}"
    );
    assert!(StdError::source(&err).is_some());

    let display = err.to_string();
    let debug = format!("{err:?}");
    for leaked in ["super_secret_pw", "secret_q", "alice"] {
        assert!(
            !display.contains(leaked),
            "HttpError Display leaked {leaked:?}: {display}"
        );
        assert!(
            !debug.contains(leaked),
            "HttpError Debug leaked {leaked:?}: {debug}"
        );
    }
}

#[tokio::test]
async fn deliver_http_timeout_and_invalid_url_strip_url_credentials_and_query_tokens() {
    use std::error::Error as StdError;
    use std::time::Duration;

    // 1. Timeout on stalled server
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (accepted_tx, accepted_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();

    let server = tokio::spawn(async move {
        let (_socket, _peer) = listener.accept().await.unwrap();
        let _ = accepted_tx.send(());
        let _ = release_rx.await;
    });

    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(100))
        .build()
        .unwrap();
    let timeout_url = format!("http://alice:super_secret_pw@127.0.0.1:{port}/v1?token=secret_q");
    let timeout_mailer = ResendMailer::with_client("re_key", client).base_url(timeout_url);

    let timeout_err = timeout_mailer
        .deliver(&valid_email())
        .await
        .expect_err("stalled server must time out with MailError::HttpError");
    let _ = tokio::time::timeout(Duration::from_secs(2), accepted_rx)
        .await
        .expect("server accept should complete");
    drop(release_tx);
    server.await.unwrap();

    assert!(
        matches!(timeout_err, MailError::HttpError(_)),
        "expected MailError::HttpError on timeout, got {timeout_err:?}"
    );
    assert!(StdError::source(&timeout_err).is_some());

    // 2. Invalid URL parse/builder error
    let invalid_mailer = ResendMailer::new("re_key")
        .base_url("http://alice:super_secret_pw@bad host:99999/v1?token=secret_q");
    let invalid_err = invalid_mailer
        .deliver(&valid_email())
        .await
        .expect_err("invalid base URL must return MailError::HttpError");
    assert!(
        matches!(invalid_err, MailError::HttpError(_)),
        "expected MailError::HttpError on invalid URL, got {invalid_err:?}"
    );
    assert!(StdError::source(&invalid_err).is_some());

    for err in [&timeout_err, &invalid_err] {
        let display = err.to_string();
        let debug = format!("{err:?}");
        for leaked in ["super_secret_pw", "secret_q", "alice"] {
            assert!(
                !display.contains(leaked),
                "HttpError Display leaked {leaked:?}: {display}"
            );
            assert!(
                !debug.contains(leaked),
                "HttpError Debug leaked {leaked:?}: {debug}"
            );
        }
    }
}
