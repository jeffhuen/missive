//! Unsent adapter tests.
//!
//! Unsent is a simple email API similar to Resend.

use missive::providers::UnsentMailer;
use missive::{Attachment, Email, MailError, Mailer};
use serde_json::json;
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
        "emailId": "049b9217-30b5-4f61-a8e3-4d2d12f9f5a7"
    }))
}

// ============================================================================
// Basic Delivery Tests
// ============================================================================

#[tokio::test]
async fn successful_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = UnsentMailer::new("unsent_123456789").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(header("Authorization", "Bearer unsent_123456789"))
        .and(header("Content-Type", "application/json"))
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
    let mailer = UnsentMailer::new("unsent_123456789").base_url(server.uri());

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
    let mailer = UnsentMailer::new("unsent_123456789").base_url(server.uri());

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
    let mailer = UnsentMailer::new("unsent_123456789").base_url(server.uri());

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
// Error Response Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_400_response() {
    let server = MockServer::start().await;
    let mailer = UnsentMailer::new("unsent_123456789").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {
                "code": "VALIDATION_ERROR",
                "message": "Missing required field: 'to'"
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(400));
    assert_eq!(err.provider_code(), Some("VALIDATION_ERROR"));
    assert!(err.to_string().contains("VALIDATION_ERROR"));
    assert!(!err.to_string().contains("Missing required field"));
}

#[tokio::test]
async fn deliver_with_500_response() {
    let server = MockServer::start().await;
    let mailer = UnsentMailer::new("unsent_123456789").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(ResponseTemplate::new(500).set_body_string("Internal Server Error"))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(500));
    assert!(err.to_string().contains("HTTP 500"));
    assert!(!err.to_string().contains("Unknown error"));
    assert!(!err.to_string().contains("Internal Server Error"));
}

#[tokio::test]
async fn deliver_with_pii_json_and_502_html_never_leaks_pii() {
    let server = MockServer::start().await;
    let mailer = UnsentMailer::new("unsent_123456789").base_url(server.uri());
    let sensitive = "secret-recipient@example.com";

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {
                "code": "INVALID_RECIPIENT",
                "message": format!("Recipient {sensitive} rejected")
            }
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;

    let json_err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(json_err.provider_status(), Some(400));
    assert_eq!(json_err.provider_code(), Some("INVALID_RECIPIENT"));
    assert!(!format!("{json_err}").contains(sensitive));
    assert!(!format!("{json_err:?}").contains(sensitive));

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(
            ResponseTemplate::new(502)
                .set_body_string(format!("<html>Bad Gateway for {sensitive}</html>")),
        )
        .expect(1)
        .mount(&server)
        .await;

    let html_err = mailer.deliver(&valid_email()).await.unwrap_err();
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
    let mailer = UnsentMailer::new("unsent_123456789").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b'x'; 1024 * 1024 + 1]))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(200));
    assert!(err.to_string().contains("exceeded size limit"));
}

#[tokio::test]
async fn deliver_never_leaks_credential_shaped_error_code() {
    let server = MockServer::start().await;
    let mailer = UnsentMailer::new("unsent_123456789").base_url(server.uri());
    let credential = "re_live_secret_token_1234567890";

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": {
                "code": credential,
                "name": credential,
                "message": format!("Invalid key {credential}")
            }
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

// ============================================================================
// Validation Tests
// ============================================================================

#[tokio::test]
async fn deliver_without_from_returns_error() {
    let server = MockServer::start().await;
    let mailer = UnsentMailer::new("unsent_123456789").base_url(server.uri());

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
    let mailer = UnsentMailer::new("unsent_123456789").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hi");

    let result = mailer.deliver(&email).await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("to"));
}

// ============================================================================
// Provider Name Test
// ============================================================================

#[test]
fn provider_name_returns_unsent() {
    let mailer = UnsentMailer::new("unsent_123456789");
    assert_eq!(mailer.provider_name(), "unsent");
}

// ============================================================================
// Duplicate-Recipient Delivery Tests
// ============================================================================

#[tokio::test]
async fn deliver_deduplicates_recipients_with_to_cc_bcc_precedence() {
    let server = MockServer::start().await;
    let mailer = UnsentMailer::new("unsent_123456789").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve@Example.COM")
        .to("user@例え.jp")
        .cc("steve@example.com")
        .cc("bruce@example.com")
        .bcc("bruce@Example.COM")
        .bcc("user@xn--r8jz45g.jp")
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/emails"))
        .and(body_json(json!({
            "from": "tony.stark@example.com",
            "to": ["steve@example.com", "user@xn--r8jz45g.jp"],
            "cc": ["bruce@example.com"],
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

// ============================================================================
// Unsupported Feature Rejection Tests
// ============================================================================

#[tokio::test]
async fn deliver_rejects_attachments_with_unsupported_feature_before_http() {
    let server = MockServer::start().await;
    let mailer = UnsentMailer::new("unsent_123456789").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let email = valid_email().attachment(Attachment::from_bytes("report.txt", b"hello".to_vec()));
    let err = mailer
        .deliver(&email)
        .await
        .expect_err("attachments must be rejected with UnsupportedFeature");
    assert!(
        matches!(err, MailError::UnsupportedFeature(_)),
        "expected UnsupportedFeature, got {err:?}"
    );
    assert!(err.to_string().contains("attachments"));
}

#[tokio::test]
async fn deliver_rejects_custom_headers_with_unsupported_feature_before_http() {
    let server = MockServer::start().await;
    let mailer = UnsentMailer::new("unsent_123456789").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let email = valid_email().header("X-Custom-Header", "value");
    let err = mailer
        .deliver(&email)
        .await
        .expect_err("custom headers must be rejected with UnsupportedFeature");
    assert!(
        matches!(err, MailError::UnsupportedFeature(_)),
        "expected UnsupportedFeature, got {err:?}"
    );
    assert!(err.to_string().contains("headers"));
}

#[tokio::test]
async fn deliver_many_preflights_attachments_and_headers_before_sending_any_http() {
    use missive::PreparedEmail;

    let server = MockServer::start().await;
    let mailer = UnsentMailer::new("unsent_123456789").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/emails"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let valid = valid_email();
    let with_attachment =
        valid_email().attachment(Attachment::from_bytes("report.txt", b"hello".to_vec()));
    let with_header = valid_email().header("X-Custom-Header", "value");

    let err_att = mailer
        .deliver_many(&[valid.clone(), with_attachment.clone()])
        .await
        .expect_err("attachment on email 2 must fail before sending email 1");
    assert!(matches!(err_att, MailError::UnsupportedFeature(_)));

    let prepared_att = vec![
        PreparedEmail::new(valid.clone()).unwrap(),
        PreparedEmail::new(with_attachment).unwrap(),
    ];
    let err_att_prepared = mailer
        .deliver_many_prepared(&prepared_att)
        .await
        .expect_err("deliver_many_prepared must preflight attachments on email 2");
    assert!(matches!(err_att_prepared, MailError::UnsupportedFeature(_)));

    let prepared_hdr = vec![
        PreparedEmail::new(valid).unwrap(),
        PreparedEmail::new(with_header).unwrap(),
    ];
    let err_hdr_prepared = mailer
        .deliver_many_prepared(&prepared_hdr)
        .await
        .expect_err("deliver_many_prepared must preflight custom headers on email 2");
    assert!(matches!(err_hdr_prepared, MailError::UnsupportedFeature(_)));
}
