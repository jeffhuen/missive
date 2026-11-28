//! Mailtrap adapter tests.
//!
//! Ported from Swoosh's mailtrap_test.exs

use missive::providers::MailtrapMailer;
use missive::{Attachment, Email, Mailer};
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
        "success": true,
        "message_ids": ["0c7fd939-02cf-11ed-88c2-0a58a9feac02"]
    }))
}

// ============================================================================
// Basic Delivery Tests
// ============================================================================

#[tokio::test]
async fn successful_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/api/send"))
        .and(header("Authorization", "Bearer test-api-key"))
        .and(header("Content-Type", "application/json"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "to": [{"email": "steve.rogers@example.com"}],
            "text": "Hello",
            "html": "<h1>Hello</h1>",
            "subject": "Hello, Avengers!"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
    let delivery = result.unwrap();
    assert_eq!(delivery.message_id, "0c7fd939-02cf-11ed-88c2-0a58a9feac02");
}

#[tokio::test]
async fn deliver_preserves_inline_content_id_or_falls_back_to_filename() {
    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());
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
        .and(path("/api/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "to": [{"email": "steve.rogers@example.com"}],
            "text": "Hello",
            "html": "<h1>Hello</h1>",
            "subject": "Hello, Avengers!",
            "attachments": [
                {"filename": "logo.png", "type": "image/png", "content": "AQID", "disposition": "inline", "content_id": "custom-logo"},
                {"filename": "fallback.png", "type": "image/png", "content": "AQID", "disposition": "inline", "content_id": "fallback.png"},
                {"filename": "report.txt", "type": "text/plain", "content": "UmVwb3J0", "disposition": "attachment"}
            ]
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();
}

#[tokio::test]
async fn text_only_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/api/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "to": [{"email": "steve.rogers@example.com"}],
            "text": "Hello",
            "subject": "Hello, Avengers!"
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
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>");

    Mock::given(method("POST"))
        .and(path("/api/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "to": [{"email": "steve.rogers@example.com"}],
            "html": "<h1>Hello</h1>",
            "subject": "Hello, Avengers!"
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
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to(("Steve Rogers", "steve.rogers@example.com"))
        .reply_to("hulk.smash@example.com")
        .cc("hulk.smash@example.com")
        .cc(("Janet Pym", "wasp.avengers@example.com"))
        .bcc("thor.odinson@example.com")
        .bcc(("Henry McCoy", "beast.avengers@example.com"))
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/api/send"))
        .and(body_json(json!({
            "from": {"name": "T Stark", "email": "tony.stark@example.com"},
            "headers": {"Reply-To": "hulk.smash@example.com"},
            "to": [{"name": "Steve Rogers", "email": "steve.rogers@example.com"}],
            "cc": [
                {"email": "hulk.smash@example.com"},
                {"name": "Janet Pym", "email": "wasp.avengers@example.com"}
            ],
            "bcc": [
                {"email": "thor.odinson@example.com"},
                {"name": "Henry McCoy", "email": "beast.avengers@example.com"}
            ],
            "text": "Hello",
            "html": "<h1>Hello</h1>",
            "subject": "Hello, Avengers!"
        })))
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
async fn deliver_with_custom_variables_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to(("Steve Rogers", "steve.rogers@example.com"))
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .text_body("Hello")
        .provider_option(
            "custom_variables",
            json!({
                "my_var": {"my_message_id": 123},
                "my_other_var": {"my_other_id": 1, "stuff": 2}
            }),
        );

    Mock::given(method("POST"))
        .and(path("/api/send"))
        .and(body_json(json!({
            "from": {"name": "T Stark", "email": "tony.stark@example.com"},
            "to": [{"name": "Steve Rogers", "email": "steve.rogers@example.com"}],
            "text": "Hello",
            "html": "<h1>Hello</h1>",
            "subject": "Hello, Avengers!",
            "custom_variables": {
                "my_var": {"my_message_id": 123},
                "my_other_var": {"my_other_id": 1, "stuff": 2}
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
async fn deliver_with_category_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to(("Steve Rogers", "steve.rogers@example.com"))
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .text_body("Hello")
        .provider_option("category", "alert");

    Mock::given(method("POST"))
        .and(path("/api/send"))
        .and(body_json(json!({
            "from": {"name": "T Stark", "email": "tony.stark@example.com"},
            "to": [{"name": "Steve Rogers", "email": "steve.rogers@example.com"}],
            "text": "Hello",
            "html": "<h1>Hello</h1>",
            "subject": "Hello, Avengers!",
            "category": "alert"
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
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to(("Steve Rogers", "steve.rogers@example.com"))
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .text_body("Hello")
        .header("In-Reply-To", "<1234@example.com>")
        .header("X-Accept-Language", "en")
        .header("X-Mailer", "missive");

    Mock::given(method("POST"))
        .and(path("/api/send"))
        .and(body_json(json!({
            "from": {"name": "T Stark", "email": "tony.stark@example.com"},
            "to": [{"name": "Steve Rogers", "email": "steve.rogers@example.com"}],
            "text": "Hello",
            "html": "<h1>Hello</h1>",
            "subject": "Hello, Avengers!",
            "headers": {
                "In-Reply-To": "<1234@example.com>",
                "X-Accept-Language": "en",
                "X-Mailer": "missive"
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
async fn deliver_with_reply_to_and_custom_headers_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to(("Steve Rogers", "steve.rogers@example.com"))
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .text_body("Hello")
        .reply_to("hulk.smash@example.com")
        .header("In-Reply-To", "<1234@example.com>")
        .header("X-Accept-Language", "en")
        .header("X-Mailer", "missive");

    Mock::given(method("POST"))
        .and(path("/api/send"))
        .and(body_json(json!({
            "from": {"name": "T Stark", "email": "tony.stark@example.com"},
            "to": [{"name": "Steve Rogers", "email": "steve.rogers@example.com"}],
            "text": "Hello",
            "html": "<h1>Hello</h1>",
            "subject": "Hello, Avengers!",
            "headers": {
                "Reply-To": "hulk.smash@example.com",
                "In-Reply-To": "<1234@example.com>",
                "X-Accept-Language": "en",
                "X-Mailer": "missive"
            }
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

// ============================================================================
// Sandbox Mode Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_sandbox_config_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key")
        .base_url(server.uri())
        .sandbox_inbox_id("11111");

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/api/send/11111"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "to": [{"email": "steve.rogers@example.com"}],
            "text": "Hello",
            "html": "<h1>Hello</h1>",
            "subject": "Hello, Avengers!"
        })))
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
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/api/send"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errors": ["bla bla"],
            "success": false
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(400));
    assert!(err.to_string().contains("HTTP 400"));
    assert!(!err.to_string().contains("bla bla"));
}

#[tokio::test]
async fn deliver_with_500_response() {
    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/api/send"))
        .respond_with(ResponseTemplate::new(500).set_body_string(""))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(500));
    assert!(err.to_string().contains("HTTP 500"));
    assert!(!err.to_string().contains("Unknown error"));
}

#[tokio::test]
async fn deliver_with_empty_message_ids_returns_provider_error() {
    for body in [
        json!({"success": true, "message_ids": []}),
        json!({"success": true, "message_ids": ["   "]}),
    ] {
        let server = MockServer::start().await;
        let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

        Mock::given(method("POST"))
            .and(path("/api/send"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .expect(1)
            .mount(&server)
            .await;

        let err = mailer
            .deliver(&valid_email())
            .await
            .expect_err("empty or blank message_ids must fail instead of fabricating a UUID");
        assert_eq!(err.kind(), "provider_error");
        assert_eq!(err.provider_status(), Some(200));
        assert!(err.to_string().contains("missing message ID in response"));
    }
}

#[tokio::test]
async fn deliver_with_pii_json_and_502_html_never_leaks_pii() {
    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());
    let sensitive = "secret-recipient@example.com";

    Mock::given(method("POST"))
        .and(path("/api/send"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errors": [format!("'to' address {sensitive} is invalid")],
            "success": false
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;

    let json_err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(json_err.provider_status(), Some(400));
    assert!(!format!("{json_err}").contains(sensitive));
    assert!(!format!("{json_err:?}").contains(sensitive));

    Mock::given(method("POST"))
        .and(path("/api/send"))
        .respond_with(
            ResponseTemplate::new(502)
                .set_body_string(format!("<html>Bad Gateway for {sensitive}</html>")),
        )
        .expect(1)
        .mount(&server)
        .await;

    let html_err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(html_err.provider_status(), Some(502));
    assert!(html_err.to_string().contains("HTTP 502"));
    assert!(!html_err.to_string().contains("Unknown error"));
    assert!(!format!("{html_err}").contains(sensitive));
    assert!(!format!("{html_err:?}").contains(sensitive));
}

#[tokio::test]
async fn deliver_rejects_oversized_response_body() {
    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/api/send"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b'x'; 1024 * 1024 + 1]))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(200));
    assert!(err.to_string().contains("exceeded size limit"));
}

// ============================================================================
// Validation Tests
// ============================================================================

#[tokio::test]
async fn deliver_without_from_returns_error() {
    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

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
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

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
fn provider_name_returns_mailtrap() {
    let mailer = MailtrapMailer::new("test-api-key");
    assert_eq!(mailer.provider_name(), "mailtrap");
}

// ============================================================================
// Duplicate-Recipient Delivery Tests
// ============================================================================

#[tokio::test]
async fn deliver_deduplicates_recipients_with_to_cc_bcc_precedence() {
    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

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
        .and(path("/api/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "to": [
                {"email": "steve@example.com"},
                {"email": "user@xn--r8jz45g.jp"}
            ],
            "cc": [{"email": "bruce@example.com"}],
            "text": "Hello",
            "subject": "Hello, Avengers!"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

// ============================================================================
// Typed Provider Options & URL Path Encoding Tests
// ============================================================================

#[tokio::test]
async fn deliver_rejects_mistyped_provider_options_before_http() {
    use missive::MailError;

    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());
    let sensitive = "secret-option-pii@example.com";

    Mock::given(method("POST"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let cases = [
        ("category", json!(123)),
        ("category", json!(null)),
        ("custom_variables", json!(sensitive)),
        ("custom_variables", json!(["bad"])),
        ("custom_variables", json!(null)),
    ];

    for (key, bad_value) in cases {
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
}

#[tokio::test]
async fn deliver_rejects_invalid_sandbox_inbox_id_segments_before_http() {
    use missive::MailError;

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    for invalid_inbox in [
        "", "   ", ".", "..", "../evil", "a/b", "a\\b", "a?x=1", "a#frag", "a b", "a\nb", "a\x00b",
        "a\x7fb",
    ] {
        let mailer = MailtrapMailer::new("test-api-key")
            .base_url(server.uri())
            .sandbox_inbox_id(invalid_inbox);
        let err = mailer
            .deliver(&valid_email())
            .await
            .expect_err("invalid sandbox_inbox_id must fail before HTTP");
        assert!(
            matches!(err, MailError::Configuration(_)),
            "expected Configuration error for {invalid_inbox:?}, got {err:?}"
        );
        assert!(!err.to_string().contains("evil"));
        assert!(!err.to_string().contains("frag"));
    }
}

#[tokio::test]
async fn deliver_percent_encodes_sandbox_inbox_id_and_trims_trailing_slash() {
    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key")
        .base_url(format!("{}/", server.uri()))
        .sandbox_inbox_id("inbox+1@test");

    Mock::given(method("POST"))
        .and(path("/api/send/inbox%2B1%40test"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok(), "expected Ok, got: {result:?}");
}

#[tokio::test]
async fn deliver_many_preflights_all_emails_and_sandbox_id_before_sending_any_http() {
    use missive::{MailError, PreparedEmail};

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());
    let valid = valid_email();
    let invalid = valid_email().provider_option("category", json!(123));

    let err = mailer
        .deliver_many(&[valid.clone(), invalid.clone()])
        .await
        .expect_err("malformed email 2 must fail before sending email 1");
    assert!(matches!(err, MailError::BuildError(_)));

    let prepared = vec![
        PreparedEmail::new(valid.clone()).unwrap(),
        PreparedEmail::new(invalid).unwrap(),
    ];
    let err_prepared = mailer
        .deliver_many_prepared(&prepared)
        .await
        .expect_err("deliver_many_prepared must preflight email 2 before sending email 1");
    assert!(matches!(err_prepared, MailError::BuildError(_)));

    let bad_inbox_mailer = MailtrapMailer::new("test-api-key")
        .base_url(server.uri())
        .sandbox_inbox_id("../evil");
    let err_inbox = bad_inbox_mailer
        .deliver_many_prepared(&[PreparedEmail::new(valid).unwrap()])
        .await
        .expect_err("invalid sandbox_inbox_id must fail batch preflight before HTTP");
    assert!(matches!(err_inbox, MailError::Configuration(_)));
}

#[tokio::test]
async fn deliver_serializes_headers_in_deterministic_order_and_replaces_case_variant_reply_to() {
    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

    let email = valid_email()
        .reply_to("reply@example.com")
        .header("X-Z-First", "1")
        .header("reply-to", "stale@example.com")
        .header("X-A-Second", "2")
        .header("X-M-Third", "3");

    Mock::given(method("POST"))
        .and(path("/api/send"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let raw = String::from_utf8(requests[0].body.clone()).unwrap();
    assert!(
        raw.contains(
            r#""headers":{"X-Z-First":"1","X-A-Second":"2","X-M-Third":"3","Reply-To":"reply@example.com"}"#
        ),
        "expected deterministic JSON object header order with single Reply-To, got:\n{raw}"
    );
}

#[tokio::test]
async fn deliver_and_batch_reject_duplicate_headers_before_http() {
    use missive::{MailError, PreparedEmail};

    let server = MockServer::start().await;
    let mailer = MailtrapMailer::new("test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let valid = valid_email();
    let exact_dup = valid_email().header("X-Tag", "1").header("X-Tag", "2");
    let case_dup = valid_email().header("X-Tag", "1").header("x-tag", "2");
    let reply_to_dup = valid_email()
        .reply_to("reply@example.com")
        .header("Reply-To", "one@example.com")
        .header("reply-to", "two@example.com");

    for bad in [&exact_dup, &case_dup, &reply_to_dup] {
        let err = mailer
            .deliver(bad)
            .await
            .expect_err("duplicate headers must fail before HTTP");
        assert!(
            matches!(err, MailError::UnsupportedFeature(ref msg) if msg.contains("Mailtrap") && msg.contains("duplicate header")),
            "unexpected error: {err:?}"
        );

        let err_batch = mailer
            .deliver_many(&[valid.clone(), bad.clone()])
            .await
            .expect_err("duplicate header on batch email 2 must fail before sending email 1");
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
