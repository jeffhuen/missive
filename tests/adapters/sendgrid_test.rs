//! SendGrid adapter tests.
//!
//! Ported from Swoosh's sendgrid_test.exs

use missive::providers::SendGridMailer;
use missive::{Email, Mailer};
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
    ResponseTemplate::new(200)
        .insert_header("X-Message-Id", "123-xyz")
        .set_body_json(json!({"message": "success"}))
}

// ============================================================================
// Basic Delivery Tests
// ============================================================================

#[tokio::test]
async fn successful_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(header("Authorization", "Bearer SG.test-api-key"))
        .and(header("Content-Type", "application/json"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "personalizations": [{"to": [{"email": "steve.rogers@example.com"}]}],
            "content": [
                {"type": "text/plain", "value": "Hello"},
                {"type": "text/html", "value": "<h1>Hello</h1>"}
            ],
            "subject": "Hello, Avengers!"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
    let delivery = result.unwrap();
    assert_eq!(delivery.message_id, "123-xyz");
}

#[tokio::test]
async fn text_only_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "personalizations": [{"to": [{"email": "steve.rogers@example.com"}]}],
            "content": [{"type": "text/plain", "value": "Hello"}],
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
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>");

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "personalizations": [{"to": [{"email": "steve.rogers@example.com"}]}],
            "content": [{"type": "text/html", "value": "<h1>Hello</h1>"}],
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
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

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
        .and(path("/mail/send"))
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
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to(("Steve Rogers", "steve.rogers@example.com"))
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .text_body("Hello")
        .provider_option("template_id", "Welcome");

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"name": "T Stark", "email": "tony.stark@example.com"},
            "personalizations": [
                {"to": [{"name": "Steve Rogers", "email": "steve.rogers@example.com"}]}
            ],
            "content": [
                {"type": "text/plain", "value": "Hello"},
                {"type": "text/html", "value": "<h1>Hello</h1>"}
            ],
            "subject": "Hello, Avengers!",
            "template_id": "Welcome"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_dynamic_template_data_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to(("Steve Rogers", "steve.rogers@example.com"))
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .text_body("Hello")
        .provider_option("dynamic_template_data", json!({"name": "Steve Rogers"}));

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"name": "T Stark", "email": "tony.stark@example.com"},
            "personalizations": [
                {
                    "to": [{"name": "Steve Rogers", "email": "steve.rogers@example.com"}],
                    "dynamic_template_data": {"name": "Steve Rogers"}
                }
            ],
            "content": [
                {"type": "text/plain", "value": "Hello"},
                {"type": "text/html", "value": "<h1>Hello</h1>"}
            ],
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
async fn deliver_with_categories_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to(("Steve Rogers", "steve.rogers@example.com"))
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .text_body("Hello")
        .provider_option("categories", json!(["welcome"]));

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"name": "T Stark", "email": "tony.stark@example.com"},
            "categories": ["welcome"],
            "personalizations": [
                {"to": [{"name": "Steve Rogers", "email": "steve.rogers@example.com"}]}
            ],
            "content": [
                {"type": "text/plain", "value": "Hello"},
                {"type": "text/html", "value": "<h1>Hello</h1>"}
            ],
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
async fn deliver_with_429_response() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .respond_with(ResponseTemplate::new(429).set_body_json(json!({
            "errors": [{"field": null, "message": "too many requests"}]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(429));
    assert!(err.to_string().contains("HTTP 429"));
    assert!(!err.to_string().contains("too many requests"));
}

#[tokio::test]
async fn deliver_with_400_response() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errors": [{"field": "identifier1", "message": "error message explained"}]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(400));
    assert!(err.to_string().contains("HTTP 400"));
    assert!(!err.to_string().contains("error message explained"));
}

#[tokio::test]
async fn deliver_with_500_response() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .respond_with(ResponseTemplate::new(500).set_body_string(""))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(500));
    assert!(err.to_string().contains("HTTP 500"));
    assert!(!err.to_string().contains("Unknown error"));
}

#[tokio::test]
async fn deliver_with_pii_json_and_502_html_never_leaks_pii() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());
    let sensitive = "secret-recipient@example.com";

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errors": [{"field": "personalizations.0.to.0.email", "message": format!("Invalid recipient {sensitive}")}]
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
        .and(path("/mail/send"))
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
async fn deliver_rejects_oversized_error_response() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .respond_with(ResponseTemplate::new(500).set_body_bytes(vec![b'x'; 1024 * 1024 + 1]))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(500));
    assert!(err.to_string().contains("exceeded size limit"));
}

// ============================================================================
// Validation Tests
// ============================================================================

#[tokio::test]
async fn deliver_without_from_returns_error() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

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
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hi");

    let result = mailer.deliver(&email).await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("to"));
}

// ============================================================================
// Additional Provider Options Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_custom_args_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello")
        .provider_option(
            "custom_args",
            json!({
                "campaign_id": "123",
                "environment": "production"
            }),
        );

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "personalizations": [{
                "to": [{"email": "steve.rogers@example.com"}],
                "custom_args": {
                    "campaign_id": "123",
                    "environment": "production"
                }
            }],
            "content": [{"type": "text/plain", "value": "Hello"}],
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
async fn deliver_with_substitutions_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, -name-!")
        .text_body("Hello -name-")
        .provider_option("substitutions", json!({"-name-": "Steve"}));

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "personalizations": [{
                "to": [{"email": "steve.rogers@example.com"}],
                "substitutions": {"-name-": "Steve"}
            }],
            "content": [{"type": "text/plain", "value": "Hello -name-"}],
            "subject": "Hello, -name-!"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_asm_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option(
            "asm",
            json!({
                "group_id": 1,
                "groups_to_display": [1, 2, 3]
            }),
        );

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "personalizations": [{"to": [{"email": "steve.rogers@example.com"}]}],
            "content": [{"type": "text/plain", "value": "Hello"}],
            "subject": "Hello!",
            "asm": {"group_id": 1, "groups_to_display": [1, 2, 3]}
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_mail_settings_sandbox_mode_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option("mail_settings", json!({"sandbox_mode": {"enable": true}}));

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "personalizations": [{"to": [{"email": "steve.rogers@example.com"}]}],
            "content": [{"type": "text/plain", "value": "Hello"}],
            "subject": "Hello!",
            "mail_settings": {"sandbox_mode": {"enable": true}}
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_tracking_settings_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option(
            "tracking_settings",
            json!({"subscription_tracking": {"enable": false}}),
        );

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "personalizations": [{"to": [{"email": "steve.rogers@example.com"}]}],
            "content": [{"type": "text/plain", "value": "Hello"}],
            "subject": "Hello!",
            "tracking_settings": {"subscription_tracking": {"enable": false}}
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_scheduling_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option("batch_id", "batch-123")
        .provider_option("send_at", 1617260400);

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "personalizations": [{"to": [{"email": "steve.rogers@example.com"}]}],
            "content": [{"type": "text/plain", "value": "Hello"}],
            "subject": "Hello!",
            "batch_id": "batch-123",
            "send_at": 1617260400
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_ip_pool_name_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option("ip_pool_name", "my-pool");

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "personalizations": [{"to": [{"email": "steve.rogers@example.com"}]}],
            "content": [{"type": "text/plain", "value": "Hello"}],
            "subject": "Hello!",
            "ip_pool_name": "my-pool"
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
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .header("X-Custom-Header", "CustomValue");

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "personalizations": [{"to": [{"email": "steve.rogers@example.com"}]}],
            "content": [{"type": "text/plain", "value": "Hello"}],
            "subject": "Hello!",
            "headers": {"X-Custom-Header": "CustomValue"}
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_punycodes_structured_address_domains() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from(("Tony, \"Iron\" Stark", "tony@例え.jp"))
        .to(("Steve, Rogers", "steve@例え.jp"))
        .subject("Hello!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"email": "tony@xn--r8jz45g.jp", "name": "Tony, \"Iron\" Stark"},
            "personalizations": [{
                "to": [{"email": "steve@xn--r8jz45g.jp", "name": "Steve, Rogers"}]
            }],
            "content": [{"type": "text/plain", "value": "Hello"}],
            "subject": "Hello!"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_multiple_reply_to_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .reply_to("reply1@example.com")
        .reply_to("reply2@example.com")
        .subject("Hello!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "personalizations": [{"to": [{"email": "steve.rogers@example.com"}]}],
            "content": [{"type": "text/plain", "value": "Hello"}],
            "subject": "Hello!",
            "reply_to_list": [
                {"email": "reply1@example.com"},
                {"email": "reply2@example.com"}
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
async fn deliver_with_custom_personalizations_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    // When using custom personalizations, no `to` field is required on the email
    // since the personalizations contain their own recipients.
    let email = Email::new()
        .from("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option(
            "personalizations",
            json!([
                {"to": [{"email": "user1@example.com"}], "subject": "Custom Subject 1"},
                {"to": [{"email": "user2@example.com"}], "subject": "Custom Subject 2"}
            ]),
        );

    // Accept any POST to /mail/send
    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok(), "Expected Ok, got: {:?}", result);
}

#[tokio::test]
async fn deliver_rejects_invalid_from_subject_headers_and_personalization_addresses() {
    use missive::MailError;

    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    // None of these invalid emails should ever hit the network.
    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let invalid_from = Email::new().from("not-an-email").provider_option(
        "personalizations",
        json!([{"to": [{"email": "user1@example.com"}]}]),
    );
    assert!(matches!(
        mailer.deliver(&invalid_from).await,
        Err(MailError::InvalidAddress(_))
    ));

    let crlf_subject = Email::new()
        .from("tony.stark@example.com")
        .subject("Hello\r\nBcc: attacker@example.com")
        .provider_option(
            "personalizations",
            json!([{"to": [{"email": "user1@example.com"}]}]),
        );
    assert!(matches!(
        mailer.deliver(&crlf_subject).await,
        Err(MailError::BuildError(_))
    ));

    let crlf_header = Email::new()
        .from("tony.stark@example.com")
        .header("X-Test", "ok\r\nBcc: attacker@example.com")
        .provider_option(
            "personalizations",
            json!([{"to": [{"email": "user1@example.com"}]}]),
        );
    assert!(matches!(
        mailer.deliver(&crlf_header).await,
        Err(MailError::BuildError(_))
    ));

    let invalid_personalization_addr = Email::new()
        .from("tony.stark@example.com")
        .subject("Hello!")
        .provider_option("personalizations", json!([{"to": [{"email": "bad@"}]}]));
    assert!(matches!(
        mailer.deliver(&invalid_personalization_addr).await,
        Err(MailError::InvalidAddress(_))
    ));
}

#[tokio::test]
async fn sendgrid_prepared_personalizations_rejected_by_other_providers() {
    use missive::providers::{BrevoMailer, LocalMailer, ResendMailer};
    use missive::MailError;

    let sendgrid = SendGridMailer::new("SG.test-api-key");
    let email = Email::new()
        .from("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option(
            "personalizations",
            json!([{"to": [{"email": "user1@example.com"}]}]),
        );

    let prepared = sendgrid.prepare_email(email, None).unwrap();

    // Direct and batch dispatch to LocalMailer must fail without storing anything
    let local = LocalMailer::new();
    assert!(matches!(
        local.deliver_prepared(&prepared).await,
        Err(MailError::BuildError(msg)) if msg.contains("sendgrid") && msg.contains("local")
    ));
    assert!(matches!(
        local.deliver_many_prepared(std::slice::from_ref(&prepared)).await,
        Err(MailError::BuildError(msg)) if msg.contains("sendgrid") && msg.contains("local")
    ));
    assert_eq!(local.email_count(), 0);

    // Direct and batch dispatch to BrevoMailer and ResendMailer must fail before network I/O
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let brevo = BrevoMailer::new("test-key").base_url(server.uri());
    assert!(matches!(
        brevo.deliver_prepared(&prepared).await,
        Err(MailError::BuildError(msg)) if msg.contains("sendgrid") && msg.contains("brevo")
    ));
    assert!(matches!(
        brevo.deliver_many_prepared(std::slice::from_ref(&prepared)).await,
        Err(MailError::BuildError(msg)) if msg.contains("sendgrid") && msg.contains("brevo")
    ));

    let resend = ResendMailer::new("re_test").base_url(server.uri());
    assert!(matches!(
        resend.deliver_prepared(&prepared).await,
        Err(MailError::BuildError(msg)) if msg.contains("sendgrid") && msg.contains("resend")
    ));
    assert!(matches!(
        resend.deliver_many_prepared(std::slice::from_ref(&prepared)).await,
        Err(MailError::BuildError(msg)) if msg.contains("sendgrid") && msg.contains("resend")
    ));
}

#[tokio::test]
async fn sendgrid_scoped_prepared_email_rejects_serialization_and_intercepted_other_provider() {
    use missive::providers::LocalMailer;
    use missive::{InterceptorExt, MailError};

    let sendgrid = SendGridMailer::new("SG.test-api-key");

    // Shape 1: custom personalizations WITH a valid top-level `to`
    let with_top_level_to = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option(
            "personalizations",
            json!([{"to": [{"email": "user1@example.com"}]}]),
        );
    let prepared_both = sendgrid.prepare_email(with_top_level_to, None).unwrap();

    // Shape 2: personalization-only (no top-level `to`)
    let personalization_only = Email::new()
        .from("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option(
            "personalizations",
            json!([{"to": [{"email": "user1@example.com"}]}]),
        );
    let prepared_only = sendgrid.prepare_email(personalization_only, None).unwrap();

    // Serializing either scoped PreparedEmail must fail so scope cannot be stripped
    let err_both = serde_json::to_string(&prepared_both).unwrap_err();
    assert!(err_both.to_string().contains("sendgrid"));
    let err_only = serde_json::to_string(&prepared_only).unwrap_err();
    assert!(err_only.to_string().contains("sendgrid"));

    // Passing a SendGrid-scoped PreparedEmail (even with valid top-level `to`) into
    // LocalMailer wrapped in an identity interceptor must fail on both direct and batch paths
    let local = LocalMailer::new();
    let intercepted = local.clone().with_interceptor(|email: Email| Ok(email));
    assert!(matches!(
        intercepted.deliver_prepared(&prepared_both).await,
        Err(MailError::BuildError(msg)) if msg.contains("sendgrid") && msg.contains("local")
    ));
    assert!(matches!(
        intercepted
            .deliver_many_prepared(std::slice::from_ref(&prepared_both))
            .await,
        Err(MailError::BuildError(msg)) if msg.contains("sendgrid") && msg.contains("local")
    ));
    assert_eq!(local.email_count(), 0);
}

// ============================================================================
// Provider Name Test
// ============================================================================

#[test]
fn provider_name_returns_sendgrid() {
    let mailer = SendGridMailer::new("SG.test-api-key");
    assert_eq!(mailer.provider_name(), "sendgrid");
}

// ============================================================================
// Duplicate-Recipient Delivery Tests
// ============================================================================

#[tokio::test]
async fn deliver_deduplicates_recipients_across_to_cc_and_bcc_with_precedence() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to(("Steve Primary", "steve@Example.COM"))
        .to("steve@example.com")
        .to("Steve@example.com")
        .to("user@例え.jp")
        .cc("steve@EXAMPLE.com")
        .cc(("Bruce CC", "bruce@example.com"))
        .cc("bruce@Example.COM")
        .bcc("steve@example.com")
        .bcc("bruce@EXAMPLE.com")
        .bcc("user@xn--r8jz45g.jp")
        .bcc("natasha@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "personalizations": [{
                "to": [
                    {"name": "Steve Primary", "email": "steve@example.com"},
                    {"email": "Steve@example.com"},
                    {"email": "user@xn--r8jz45g.jp"}
                ],
                "cc": [
                    {"name": "Bruce CC", "email": "bruce@example.com"}
                ],
                "bcc": [
                    {"email": "natasha@example.com"}
                ]
            }],
            "content": [{"type": "text/plain", "value": "Hello"}],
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
async fn deliver_omits_cc_and_bcc_when_all_duplicate_to() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve@example.com")
        .cc("steve@Example.COM")
        .bcc("steve@EXAMPLE.com")
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "personalizations": [{
                "to": [{"email": "steve@example.com"}]
            }],
            "content": [{"type": "text/plain", "value": "Hello"}],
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
// Typed Provider Options Tests
// ============================================================================

#[tokio::test]
async fn deliver_rejects_mistyped_provider_options_before_http() {
    use missive::MailError;

    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());
    let sensitive = "secret-option-pii@example.com";

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let cases = [
        ("template_id", json!(123)),
        ("template_id", json!(null)),
        ("categories", json!(sensitive)),
        ("categories", json!(["ok", 42])),
        ("categories", json!(null)),
        ("asm", json!(sensitive)),
        ("asm", json!({"group_id": 1, "groups_to_display": [false]})),
        ("asm", json!({"group_id": "1"})),
        ("asm", json!({})),
        ("asm", json!(null)),
        ("mail_settings", json!(sensitive)),
        ("mail_settings", json!({"sandbox_mode": true})),
        ("mail_settings", json!({"sandbox_mode": {"enable": "yes"}})),
        ("mail_settings", json!(null)),
        ("tracking_settings", json!(["bad"])),
        ("tracking_settings", json!({"click_tracking": false})),
        (
            "tracking_settings",
            json!({"click_tracking": {"enable": "no"}}),
        ),
        ("tracking_settings", json!(null)),
        ("send_at", json!(sensitive)),
        ("send_at", json!(12.5)),
        ("send_at", json!(null)),
        ("batch_id", json!(123)),
        ("batch_id", json!(null)),
        ("ip_pool_name", json!(true)),
        ("ip_pool_name", json!(null)),
        ("dynamic_template_data", json!(sensitive)),
        ("dynamic_template_data", json!(null)),
        ("custom_args", json!(["bad"])),
        ("custom_args", json!({"k": 123})),
        ("custom_args", json!({"k": {"nested": 1}})),
        ("custom_args", json!(null)),
        ("substitutions", json!(123)),
        ("substitutions", json!({"-name-": false})),
        ("substitutions", json!(null)),
        ("personalizations", json!(null)),
        (
            "personalizations",
            json!([{"to": [{"email": "user@example.com"}], "dynamic_template_data": 42}]),
        ),
        (
            "personalizations",
            json!([{"to": [{"email": "user@example.com"}], "dynamic_template_data": null}]),
        ),
        ("personalizations", json!([{"to": [{"email": 123}]}])),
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

    // Even when custom personalizations are set, mistyped top-level personalization options fail
    let with_personalizations = Email::new()
        .from("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option(
            "personalizations",
            json!([{"to": [{"email": "user@example.com"}]}]),
        )
        .provider_option("dynamic_template_data", json!(sensitive));
    let err = mailer
        .deliver(&with_personalizations)
        .await
        .expect_err("mistyped dynamic_template_data with custom personalizations must fail");
    assert!(matches!(err, MailError::BuildError(_)));
    assert!(err.to_string().contains("dynamic_template_data"));
    assert!(!err.to_string().contains(sensitive));
}

#[tokio::test]
async fn deliver_many_preflights_all_emails_before_sending_any_http() {
    use missive::{MailError, PreparedEmail};

    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let valid = valid_email();
    let invalid_asm =
        valid_email().provider_option("asm", json!({"group_id": 1, "groups_to_display": [false]}));

    let err = mailer
        .deliver_many(&[valid.clone(), invalid_asm.clone()])
        .await
        .expect_err("malformed email 2 must fail before sending email 1");
    assert!(matches!(err, MailError::BuildError(_)));

    let prepared_asm = vec![
        PreparedEmail::new(valid.clone()).unwrap(),
        PreparedEmail::new(invalid_asm).unwrap(),
    ];
    let err_prepared = mailer
        .deliver_many_prepared(&prepared_asm)
        .await
        .expect_err("deliver_many_prepared must preflight email 2 before sending email 1");
    assert!(matches!(err_prepared, MailError::BuildError(_)));

    // Generic PreparedEmail bypassing SendGridMailer::prepare_email with bad personalizations
    let invalid_pers = valid_email().provider_option(
        "personalizations",
        json!([{"to": [{"email": "user@example.com"}], "dynamic_template_data": 42}]),
    );
    let prepared_pers = vec![
        PreparedEmail::new(valid).unwrap(),
        PreparedEmail::new(invalid_pers).unwrap(),
    ];
    let err_pers = mailer
        .deliver_many_prepared(&prepared_pers)
        .await
        .expect_err("direct PreparedEmail with invalid personalizations must fail preflight");
    assert!(matches!(err_pers, MailError::BuildError(_)));
}

#[tokio::test]
async fn deliver_serializes_headers_in_deterministic_insertion_order() {
    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    let email = valid_email()
        .header("X-Z-First", "1")
        .header("X-A-Second", "2")
        .header("X-M-Third", "3");

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let raw = String::from_utf8(requests[0].body.clone()).unwrap();
    assert!(
        raw.contains(r#""headers":{"X-Z-First":"1","X-A-Second":"2","X-M-Third":"3"}"#),
        "expected deterministic JSON object header order, got:\n{raw}"
    );
}

#[tokio::test]
async fn deliver_and_batch_reject_duplicate_headers_before_http() {
    use missive::{MailError, PreparedEmail};

    let server = MockServer::start().await;
    let mailer = SendGridMailer::new("SG.test-api-key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let valid = valid_email();
    let exact_dup = valid_email().header("X-Tag", "1").header("X-Tag", "2");
    let case_dup = valid_email().header("X-Tag", "1").header("x-tag", "2");
    let personalization_dup = Email::new()
        .from("tony.stark@example.com")
        .subject("Custom")
        .text_body("Hi")
        .provider_option(
            "personalizations",
            json!([{
                "to": [{"email": "steve.rogers@example.com"}],
                "headers": {"X-Tag": "1", "x-tag": "2"}
            }]),
        );

    for bad in [&exact_dup, &case_dup, &personalization_dup] {
        let err = mailer
            .deliver(bad)
            .await
            .expect_err("duplicate headers must fail before HTTP");
        assert!(
            matches!(err, MailError::UnsupportedFeature(ref msg) if msg.contains("SendGrid") && msg.contains("duplicate header")),
            "unexpected error: {err:?}"
        );
    }

    for bad in [&exact_dup, &case_dup] {
        let err = mailer
            .deliver_many(&[valid.clone(), bad.clone()])
            .await
            .expect_err("duplicate header on email 2 must fail before sending email 1");
        assert!(matches!(err, MailError::UnsupportedFeature(_)));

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
async fn compression_with_gzip_and_explicit_enum_sets_content_encoding_header() {
    use missive::providers::SendGridCompression;

    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(header("Content-Type", "application/json"))
        .and(header("Content-Encoding", "gzip"))
        .respond_with(success_response())
        .expect(2)
        .mount(&server)
        .await;

    let with_gzip = SendGridMailer::new("SG.test-api-key")
        .base_url(server.uri())
        .with_gzip();
    with_gzip.deliver(&valid_email()).await.unwrap();

    let explicit_gzip = SendGridMailer::new("SG.test-api-key")
        .base_url(server.uri())
        .compression(SendGridCompression::Gzip);
    explicit_gzip.deliver(&valid_email()).await.unwrap();

    let uncompressed_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/mail/send"))
        .and(header("Content-Type", "application/json"))
        .and(body_json(json!({
            "from": {"email": "tony.stark@example.com"},
            "personalizations": [{"to": [{"email": "steve.rogers@example.com"}]}],
            "content": [
                {"type": "text/plain", "value": "Hello"},
                {"type": "text/html", "value": "<h1>Hello</h1>"}
            ],
            "subject": "Hello, Avengers!"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&uncompressed_server)
        .await;

    let disabled = SendGridMailer::new("SG.test-api-key")
        .base_url(uncompressed_server.uri())
        .with_gzip()
        .compression(SendGridCompression::None);
    disabled.deliver(&valid_email()).await.unwrap();
}
