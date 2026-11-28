//! Brevo adapter tests.
//!
//! Ported from Swoosh's brevo_test.exs

use missive::providers::BrevoMailer;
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
        "messageId": "<42.11@relay.example.com>"
    }))
}

// ============================================================================
// Basic Delivery Tests
// ============================================================================

#[tokio::test]
async fn successful_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .and(header("Api-Key", "test-api-key"))
        .and(header("Content-Type", "application/json"))
        .and(body_json(json!({
            "sender": {"email": "tony.stark@example.com"},
            "to": [{"email": "steve.rogers@example.com"}],
            "htmlContent": "<h1>Hello</h1>",
            "textContent": "Hello",
            "subject": "Hello, Avengers!"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
    let delivery = result.unwrap();
    assert_eq!(delivery.message_id, "<42.11@relay.example.com>");
}

#[tokio::test]
async fn deliver_serializes_inline_attachments_as_regular_attachments() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());
    let email = valid_email().attachment(
        Attachment::from_bytes("logo.png", vec![1, 2, 3])
            .inline()
            .content_id("custom-logo"),
    );

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .and(body_json(json!({
            "sender": {"email": "tony.stark@example.com"},
            "to": [{"email": "steve.rogers@example.com"}],
            "textContent": "Hello",
            "htmlContent": "<h1>Hello</h1>",
            "subject": "Hello, Avengers!",
            "attachment": [{"name": "logo.png", "content": "AQID"}]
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
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .and(body_json(json!({
            "sender": {"email": "tony.stark@example.com"},
            "to": [{"email": "steve.rogers@example.com"}],
            "textContent": "Hello",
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
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>");

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .and(body_json(json!({
            "sender": {"email": "tony.stark@example.com"},
            "to": [{"email": "steve.rogers@example.com"}],
            "htmlContent": "<h1>Hello</h1>",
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
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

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
        .and(path("/smtp/email"))
        .and(body_json(json!({
            "sender": {"name": "T Stark", "email": "tony.stark@example.com"},
            "replyTo": {"email": "hulk.smash@example.com"},
            "to": [{"name": "Steve Rogers", "email": "steve.rogers@example.com"}],
            "cc": [
                {"email": "hulk.smash@example.com"},
                {"name": "Janet Pym", "email": "wasp.avengers@example.com"}
            ],
            "bcc": [
                {"email": "thor.odinson@example.com"},
                {"name": "Henry McCoy", "email": "beast.avengers@example.com"}
            ],
            "textContent": "Hello",
            "htmlContent": "<h1>Hello</h1>",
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
async fn deliver_with_template_id_returns_ok() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to(("Steve Rogers", "steve.rogers@example.com"))
        .subject("Hello, Avengers!")
        .provider_option("template_id", 42);

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .and(body_json(json!({
            "sender": {"name": "T Stark", "email": "tony.stark@example.com"},
            "to": [{"name": "Steve Rogers", "email": "steve.rogers@example.com"}],
            "subject": "Hello, Avengers!",
            "templateId": 42
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_template_id_and_params_returns_ok() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello")
        .provider_option("template_id", 42)
        .provider_option(
            "params",
            json!({
                "sample_template_param": "sample value",
                "another_one": 99
            }),
        );

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .and(body_json(json!({
            "sender": {"email": "tony.stark@example.com"},
            "to": [{"email": "steve.rogers@example.com"}],
            "textContent": "Hello",
            "subject": "Hello, Avengers!",
            "templateId": 42,
            "params": {
                "sample_template_param": "sample value",
                "another_one": 99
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
async fn deliver_with_tags_returns_ok() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello")
        .provider_option("tags", json!(["welcome", "onboarding"]));

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .and(body_json(json!({
            "sender": {"email": "tony.stark@example.com"},
            "to": [{"email": "steve.rogers@example.com"}],
            "textContent": "Hello",
            "subject": "Hello, Avengers!",
            "tags": ["welcome", "onboarding"]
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
async fn deliver_with_429_response() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .respond_with(ResponseTemplate::new(429).set_body_json(json!({
            "code": "too_many_requests",
            "message": "The expected rate limit is exceeded."
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(429));
    assert_eq!(err.provider_code(), Some("too_many_requests"));
    assert!(err.to_string().contains("too_many_requests"));
}

#[tokio::test]
async fn deliver_with_400_response() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "code": "invalid_parameter",
            "message": "error message explained."
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(400));
    assert_eq!(err.provider_code(), Some("invalid_parameter"));
    assert!(err.to_string().contains("invalid_parameter"));
    assert!(!err.to_string().contains("error message explained"));
}

#[tokio::test]
async fn deliver_with_500_response() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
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
async fn deliver_with_pii_json_and_502_html_never_leaks_pii() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());
    let sensitive = "secret-recipient@example.com";

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "code": "invalid_parameter",
            "message": format!("email {sensitive} is not valid")
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;

    let json_err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(json_err.provider_status(), Some(400));
    assert_eq!(json_err.provider_code(), Some("invalid_parameter"));
    assert!(!format!("{json_err}").contains(sensitive));
    assert!(!format!("{json_err:?}").contains(sensitive));

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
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
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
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
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());
    let credential = "re_live_secret_token_1234567890";

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "code": credential,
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

// ============================================================================
// Validation Tests
// ============================================================================

#[tokio::test]
async fn deliver_without_from_returns_error() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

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
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hi");

    let result = mailer.deliver(&email).await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("to"));
}

// ============================================================================
// Batch Delivery Tests (deliver_many)
// ============================================================================

#[tokio::test]
async fn deliver_many_with_empty_list_returns_ok() {
    let mailer = BrevoMailer::new("test-api-key");
    let result = mailer.deliver_many(&[]).await;
    assert!(result.is_ok());
    assert!(result.unwrap().is_empty());
}

#[tokio::test]
async fn deliver_many_with_two_emails_returns_ok() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    let email1 = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Steve!")
        .html_body("<h1>Hello Steve</h1>");

    let email2 = Email::new()
        .from("tony.stark@example.com")
        .to("natasha.romanova@example.com")
        .subject("Hello, Natasha!")
        .html_body("<h1>Hello Natasha</h1>");

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .and(body_json(json!({
            "sender": {"email": "tony.stark@example.com"},
            "subject": "Hello, Steve!",
            "htmlContent": "<h1>Hello Steve</h1>",
            "messageVersions": [
                {
                    "to": [{"email": "steve.rogers@example.com"}],
                    "subject": "Hello, Steve!",
                    "htmlContent": "<h1>Hello Steve</h1>"
                },
                {
                    "to": [{"email": "natasha.romanova@example.com"}],
                    "subject": "Hello, Natasha!",
                    "htmlContent": "<h1>Hello Natasha</h1>"
                }
            ]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "messageIds": [
                "<42.11@relay.example.com>",
                "<53.22@relay.example.com>"
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver_many(&[email1, email2]).await;
    assert!(result.is_ok());
    let results = result.unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].message_id, "<42.11@relay.example.com>");
    assert_eq!(results[1].message_id, "<53.22@relay.example.com>");
}

#[tokio::test]
async fn deliver_many_with_400_response() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "code": "missing_parameter",
            "message": "subject is required"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver_many(&[valid_email()]).await;
    assert!(result.is_err());
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("missing_parameter")
    );
}

// ============================================================================
// TEMPLATE Sender Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_template_sender_omits_sender() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    // When from email is "TEMPLATE", sender should be omitted
    let email = Email::new()
        .from(("", "TEMPLATE"))
        .to("steve.rogers@example.com")
        .provider_option("template_id", 42);

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .and(body_json(json!({
            "to": [{"email": "steve.rogers@example.com"}],
            "templateId": 42
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_template_sender_still_runs_shared_validation() {
    use missive::{Attachment, MailError};

    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let bad_to = Email::new()
        .from(("", "TEMPLATE"))
        .to("not-an-email")
        .provider_option("template_id", 42);
    assert!(matches!(
        mailer.deliver(&bad_to).await,
        Err(MailError::InvalidAddress(_))
    ));

    let bad_subject = Email::new()
        .from(("", "TEMPLATE"))
        .to("steve.rogers@example.com")
        .subject("Hello\r\nBcc: evil@example.com")
        .provider_option("template_id", 42);
    assert!(matches!(
        mailer.deliver(&bad_subject).await,
        Err(MailError::BuildError(_))
    ));

    let bad_header = Email::new()
        .from(("", "TEMPLATE"))
        .to("steve.rogers@example.com")
        .header("X-Test", "ok\r\nBcc: evil@example.com")
        .provider_option("template_id", 42);
    assert!(matches!(
        mailer.deliver(&bad_header).await,
        Err(MailError::BuildError(_))
    ));

    let bad_attachment = Email::new()
        .from(("", "TEMPLATE"))
        .to("steve.rogers@example.com")
        .attachment(Attachment::from_bytes("bad\r\n.txt", b"data".to_vec()))
        .provider_option("template_id", 42);
    assert!(matches!(
        mailer.deliver(&bad_attachment).await,
        Err(MailError::BuildError(_))
    ));

    let non_template_invalid_from = Email::new()
        .from("INVALID")
        .to("steve.rogers@example.com")
        .provider_option("template_id", 42);
    assert!(matches!(
        mailer.deliver(&non_template_invalid_from).await,
        Err(MailError::InvalidAddress(_))
    ));
}

#[tokio::test]
async fn brevo_prepared_template_sender_rejected_by_other_providers() {
    use missive::MailError;
    use missive::providers::{LocalMailer, SendGridMailer};

    let brevo = BrevoMailer::new("test-api-key");
    let email = Email::new()
        .from(("", "TEMPLATE"))
        .to("steve.rogers@example.com")
        .provider_option("template_id", 42);

    let prepared = brevo.prepare_email(email, None).unwrap();

    // Direct and batch dispatch to LocalMailer must fail without storing anything
    let local = LocalMailer::new();
    assert!(matches!(
        local.deliver_prepared(&prepared).await,
        Err(MailError::BuildError(msg)) if msg.contains("brevo") && msg.contains("local")
    ));
    assert!(matches!(
        local.deliver_many_prepared(std::slice::from_ref(&prepared)).await,
        Err(MailError::BuildError(msg)) if msg.contains("brevo") && msg.contains("local")
    ));
    assert_eq!(local.email_count(), 0);

    // Direct and batch dispatch to SendGridMailer must fail before network I/O
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let sendgrid = SendGridMailer::new("SG.test").base_url(server.uri());
    assert!(matches!(
        sendgrid.deliver_prepared(&prepared).await,
        Err(MailError::BuildError(msg)) if msg.contains("brevo") && msg.contains("sendgrid")
    ));
    assert!(matches!(
        sendgrid
            .deliver_many_prepared(std::slice::from_ref(&prepared))
            .await,
        Err(MailError::BuildError(msg)) if msg.contains("brevo") && msg.contains("sendgrid")
    ));

    // Serializing a Brevo-scoped TEMPLATE PreparedEmail must fail rather than emit unreadable JSON
    let ser_err = serde_json::to_string(&prepared).unwrap_err();
    assert!(ser_err.to_string().contains("brevo"));

    // Intercepted LocalMailer must also reject the Brevo-scoped PreparedEmail
    use missive::InterceptorExt;
    let intercepted = local.clone().with_interceptor(|email: Email| Ok(email));
    assert!(matches!(
        intercepted.deliver_prepared(&prepared).await,
        Err(MailError::BuildError(msg)) if msg.contains("brevo") && msg.contains("local")
    ));
    assert!(matches!(
        intercepted
            .deliver_many_prepared(std::slice::from_ref(&prepared))
            .await,
        Err(MailError::BuildError(msg)) if msg.contains("brevo") && msg.contains("local")
    ));
    assert_eq!(local.email_count(), 0);
}

#[tokio::test]
async fn deliver_with_sender_id_returns_ok() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option("sender_id", 42);

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .and(body_json(json!({
            "sender": {"id": 42, "email": "tony.stark@example.com"},
            "to": [{"email": "steve.rogers@example.com"}],
            "textContent": "Hello",
            "subject": "Hello!"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

// ============================================================================
// Provider Name Test
// ============================================================================

#[test]
fn provider_name_returns_brevo() {
    let mailer = BrevoMailer::new("test-api-key");
    assert_eq!(mailer.provider_name(), "brevo");
}

// ============================================================================
// Duplicate-Recipient Delivery Tests
// ============================================================================

#[tokio::test]
async fn deliver_deduplicates_recipients_with_to_cc_bcc_precedence() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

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
        .and(path("/smtp/email"))
        .and(body_json(json!({
            "sender": {"email": "tony.stark@example.com"},
            "to": [
                {"name": "Steve Primary", "email": "steve@example.com"},
                {"email": "Steve@example.com"},
                {"email": "user@xn--r8jz45g.jp"}
            ],
            "cc": [{"email": "bruce@example.com"}],
            "bcc": [{"email": "natasha@example.com"}],
            "textContent": "Hello",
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
async fn deliver_many_deduplicates_message_version_recipients() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve@example.com")
        .cc("steve@Example.COM")
        .cc("bruce@example.com")
        .bcc("bruce@EXAMPLE.com")
        .subject("Batch dedup")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .and(body_json(json!({
            "sender": {"email": "tony.stark@example.com"},
            "subject": "Batch dedup",
            "textContent": "Hello",
            "messageVersions": [
                {
                    "to": [{"email": "steve@example.com"}],
                    "cc": [{"email": "bruce@example.com"}],
                    "subject": "Batch dedup",
                    "textContent": "Hello"
                }
            ]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "messageIds": ["<42.11@relay.example.com>"]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let results = mailer.deliver_many(&[email]).await.unwrap();
    assert_eq!(results.len(), 1);
}

// ============================================================================
// Typed Provider Options & Batch Override Validation Tests
// ============================================================================

#[tokio::test]
async fn deliver_rejects_mistyped_provider_options_before_http() {
    use missive::MailError;

    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());
    let sensitive = "secret-option-pii@example.com";

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let cases = [
        ("sender_id", json!(sensitive)),
        ("sender_id", json!(null)),
        ("template_id", json!(sensitive)),
        ("template_id", json!(null)),
        ("params", json!(sensitive)),
        ("params", json!(["not", "object"])),
        ("params", json!(null)),
        ("tags", json!(sensitive)),
        ("tags", json!(["ok", 123])),
        ("tags", json!(null)),
        ("schedule_at", json!(12345)),
        ("schedule_at", json!(null)),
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
async fn deliver_many_rejects_mistyped_provider_options_on_subsequent_emails_before_http() {
    use missive::MailError;

    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());
    let sensitive = "secret-batch-pii@example.com";

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let cases = [
        ("sender_id", json!(sensitive)),
        ("template_id", json!(sensitive)),
        ("params", json!(sensitive)),
        ("tags", json!([sensitive, 99])),
        ("schedule_at", json!(false)),
    ];

    for (key, bad_value) in cases {
        let email1 = valid_email();
        let email2 = valid_email()
            .to("natasha.romanova@example.com")
            .provider_option(key, bad_value);
        let err = mailer
            .deliver_many(&[email1, email2])
            .await
            .expect_err("mistyped option on batch email 2 must fail before HTTP");
        assert!(
            matches!(err, MailError::BuildError(_)),
            "expected BuildError for `{key}`, got {err:?}"
        );
        assert!(err.to_string().contains(key));
        assert!(!err.to_string().contains(sensitive));
    }
}

#[tokio::test]
async fn deliver_many_rejects_unsupported_per_email_overrides_before_http() {
    use missive::MailError;

    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    // Differing `from` address
    let diff_from = mailer
        .deliver_many(&[
            valid_email(),
            valid_email().from("other.sender@example.com"),
        ])
        .await
        .expect_err("differing from on email 2 must fail");
    assert!(matches!(diff_from, MailError::UnsupportedFeature(_)));

    // Differing `sender_id` (both different integer and omitted vs present)
    let diff_sender_id = mailer
        .deliver_many(&[
            valid_email().provider_option("sender_id", 10),
            valid_email().provider_option("sender_id", 20),
        ])
        .await
        .expect_err("differing sender_id on email 2 must fail");
    assert!(matches!(diff_sender_id, MailError::UnsupportedFeature(_)));

    let missing_sender_id = mailer
        .deliver_many(&[
            valid_email().provider_option("sender_id", 10),
            valid_email(),
        ])
        .await
        .expect_err("sender_id mismatch on email 2 must fail");
    assert!(matches!(
        missing_sender_id,
        MailError::UnsupportedFeature(_)
    ));

    let extra_sender_id = mailer
        .deliver_many(&[
            valid_email(),
            valid_email().provider_option("sender_id", 20),
        ])
        .await
        .expect_err("extra sender_id on email 2 must fail");
    assert!(matches!(extra_sender_id, MailError::UnsupportedFeature(_)));

    // TEMPLATE senders with differing sender_id must still fail with UnsupportedFeature
    let template_diff_sender_id = mailer
        .deliver_many(&[
            Email::new()
                .from(("", "TEMPLATE"))
                .to("steve.rogers@example.com")
                .provider_option("template_id", 42)
                .provider_option("sender_id", 10),
            Email::new()
                .from(("", "TEMPLATE"))
                .to("natasha.romanova@example.com")
                .provider_option("template_id", 42)
                .provider_option("sender_id", 20),
        ])
        .await
        .expect_err("TEMPLATE senders with differing sender_id must fail");
    assert!(matches!(
        template_diff_sender_id,
        MailError::UnsupportedFeature(_)
    ));

    // Differing `attachments`
    let extra_attachment = mailer
        .deliver_many(&[
            valid_email(),
            valid_email().attachment(Attachment::from_bytes("a.txt", b"hello".to_vec())),
        ])
        .await
        .expect_err("per-email attachment only on email 2 must fail");
    assert!(matches!(extra_attachment, MailError::UnsupportedFeature(_)));

    let diff_attachment = mailer
        .deliver_many(&[
            valid_email().attachment(Attachment::from_bytes("a.txt", b"hello".to_vec())),
            valid_email().attachment(Attachment::from_bytes("b.txt", b"world".to_vec())),
        ])
        .await
        .expect_err("different attachment on email 2 must fail");
    assert!(matches!(diff_attachment, MailError::UnsupportedFeature(_)));

    // Differing `tags`
    let diff_tags = mailer
        .deliver_many(&[
            valid_email().provider_option("tags", json!(["welcome"])),
            valid_email().provider_option("tags", json!(["other"])),
        ])
        .await
        .expect_err("differing tags on email 2 must fail");
    assert!(matches!(diff_tags, MailError::UnsupportedFeature(_)));

    let extra_tags = mailer
        .deliver_many(&[
            valid_email(),
            valid_email().provider_option("tags", json!(["welcome"])),
        ])
        .await
        .expect_err("tags only on email 2 must fail");
    assert!(matches!(extra_tags, MailError::UnsupportedFeature(_)));

    // Differing `schedule_at`
    let diff_schedule = mailer
        .deliver_many(&[
            valid_email().provider_option("schedule_at", "2025-01-01T00:00:00Z"),
            valid_email().provider_option("schedule_at", "2025-01-02T00:00:00Z"),
        ])
        .await
        .expect_err("differing schedule_at on email 2 must fail");
    assert!(matches!(diff_schedule, MailError::UnsupportedFeature(_)));

    let extra_schedule = mailer
        .deliver_many(&[
            valid_email(),
            valid_email().provider_option("schedule_at", "2025-01-02T00:00:00Z"),
        ])
        .await
        .expect_err("schedule_at only on email 2 must fail");
    assert!(matches!(extra_schedule, MailError::UnsupportedFeature(_)));
}

#[tokio::test]
async fn deliver_many_allows_matching_or_omitted_global_fields_on_subsequent_emails() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());
    let shared_attachment = Attachment::from_bytes("doc.txt", b"shared".to_vec());

    let email1 = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Batch 1")
        .text_body("Hello 1")
        .attachment(shared_attachment.clone())
        .provider_option("sender_id", 42)
        .provider_option("tags", json!(["batch-tag"]))
        .provider_option("schedule_at", "2025-01-01T00:00:00Z");

    // Email 2 omits attachments, tags, and schedule_at (standard Brevo batch pattern)
    let email2 = Email::new()
        .from("tony.stark@example.com")
        .to("natasha.romanova@example.com")
        .subject("Batch 2")
        .text_body("Hello 2")
        .provider_option("sender_id", 42);

    // Email 3 matches email 1's global fields explicitly
    let email3 = Email::new()
        .from("tony.stark@example.com")
        .to("bruce.banner@example.com")
        .subject("Batch 3")
        .text_body("Hello 3")
        .attachment(shared_attachment)
        .provider_option("sender_id", 42)
        .provider_option("tags", json!(["batch-tag"]))
        .provider_option("schedule_at", "2025-01-01T00:00:00Z");

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "messageIds": ["<1@example.com>", "<2@example.com>", "<3@example.com>"]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let results = mailer
        .deliver_many(&[email1, email2, email3])
        .await
        .unwrap();
    assert_eq!(results.len(), 3);
}

#[tokio::test]
async fn deliver_many_allows_identical_effective_wire_senders() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    // IDN vs Punycode sender resolves to identical ASCII wire sender
    let idn_email1 = Email::new()
        .from("tony@例え.jp")
        .to("steve.rogers@example.com")
        .subject("IDN 1")
        .text_body("Hello 1");
    let idn_email2 = Email::new()
        .from("tony@xn--r8jz45g.jp")
        .to("natasha.romanova@example.com")
        .subject("IDN 2")
        .text_body("Hello 2");

    // ASCII domain case-folding resolves to identical mailbox identity
    let ascii_case_email1 = Email::new()
        .from("sender@Example.COM")
        .to("steve.rogers@example.com")
        .subject("Case 1")
        .text_body("Hello 1");
    let ascii_case_email2 = Email::new()
        .from("sender@example.com")
        .to("natasha.romanova@example.com")
        .subject("Case 2")
        .text_body("Hello 2");

    // Same sender_id omits display name on the wire, so differing display names match
    let sender_id_email1 = Email::new()
        .from(("Tony Stark", "tony.stark@example.com"))
        .to("steve.rogers@example.com")
        .subject("SenderId 1")
        .text_body("Hello 1")
        .provider_option("sender_id", 42);
    let sender_id_email2 = Email::new()
        .from(("Iron Man", "tony.stark@example.com"))
        .to("natasha.romanova@example.com")
        .subject("SenderId 2")
        .text_body("Hello 2")
        .provider_option("sender_id", 42);

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "messageIds": ["<1@example.com>", "<2@example.com>"]
        })))
        .expect(3)
        .mount(&server)
        .await;

    let res_idn = mailer
        .deliver_many(&[idn_email1, idn_email2])
        .await
        .expect("IDN and Punycode identical senders must succeed in batch");
    assert_eq!(res_idn.len(), 2);

    let res_ascii_case = mailer
        .deliver_many(&[ascii_case_email1, ascii_case_email2])
        .await
        .expect("uppercase vs lowercase ASCII domain senders must succeed in batch");
    assert_eq!(res_ascii_case.len(), 2);

    let res_sender_id = mailer
        .deliver_many(&[sender_id_email1, sender_id_email2])
        .await
        .expect("same sender_id with differing display names must succeed in batch");
    assert_eq!(res_sender_id.len(), 2);
}

#[tokio::test]
async fn deliver_and_batch_serialize_headers_in_deterministic_insertion_order() {
    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    let email = valid_email()
        .header("X-Z-First", "1")
        .header("X-A-Second", "2")
        .header("X-M-Third", "3");

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .respond_with(success_response())
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "messageIds": ["<1@example.com>"]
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
    for request in &requests {
        let raw = String::from_utf8(request.body.clone()).unwrap();
        assert!(
            raw.contains(r#""headers":{"X-Z-First":"1","X-A-Second":"2","X-M-Third":"3"}"#),
            "expected deterministic JSON object header order, got:\n{raw}"
        );
    }
}

#[tokio::test]
async fn deliver_and_batch_reject_duplicate_headers_before_http() {
    use missive::{MailError, PreparedEmail};

    let server = MockServer::start().await;
    let mailer = BrevoMailer::new("test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/smtp/email"))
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
            matches!(err, MailError::UnsupportedFeature(ref msg) if msg.contains("Brevo") && msg.contains("duplicate header")),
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
