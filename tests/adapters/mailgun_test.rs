//! Mailgun adapter tests.
//!
//! Ported from Swoosh's mailgun_test.exs

use missive::providers::MailgunMailer;
use missive::{Email, Mailer};
use serde_json::json;
use wiremock::matchers::{header, method, path};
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
}

fn success_response() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "message": "Queued. Thank you.",
        "id": "<20111114174239.25659.5817@samples.mailgun.org>"
    }))
}

// ============================================================================
// Basic Delivery Tests
// ============================================================================

#[tokio::test]
async fn successful_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());

    // Mailgun uses Basic auth with "api:key" format
    let expected_auth = format!(
        "Basic {}",
        base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            "api:fake-api-key"
        )
    );

    Mock::given(method("POST"))
        .and(path("/avengers.com/messages"))
        .and(header("Authorization", expected_auth.as_str()))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
    let delivery = result.unwrap();
    assert_eq!(
        delivery.message_id,
        "<20111114174239.25659.5817@samples.mailgun.org>"
    );
}

#[tokio::test]
async fn deliver_with_all_fields_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to(("Steve Rogers", "steve.rogers@example.com"))
        .to("wasp.avengers@example.com")
        .reply_to("office.avengers@example.com")
        .cc(("Bruce Banner", "hulk.smash@example.com"))
        .cc("thor.odinson@example.com")
        .bcc(("Clinton Francis Barton", "hawk.eye@example.com"))
        .bcc("beast.avengers@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/avengers.com/messages"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
    let delivery = result.unwrap();
    assert_eq!(
        delivery.message_id,
        "<20111114174239.25659.5817@samples.mailgun.org>"
    );
}

// ============================================================================
// Provider Options Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_custom_vars_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());

    let custom_vars = json!({
        "my_var": [{"my_message_id": 123}],
        "my_other_var": {"my_other_id": 1, "stuff": 2}
    });

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .provider_option("custom_vars", custom_vars);

    Mock::given(method("POST"))
        .and(path("/avengers.com/messages"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_sending_options_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .provider_option("sending_options", json!({"dkim": "yes", "tracking": "no"}));

    Mock::given(method("POST"))
        .and(path("/avengers.com/messages"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_template_options_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .provider_option("template_name", "avengers-templates")
        .provider_option(
            "template_options",
            json!({
                "version": "initial",
                "text": "yes",
                "variables": {"a": 1}
            }),
        );

    Mock::given(method("POST"))
        .and(path("/avengers.com/messages"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_recipient_vars_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());

    let recipient_vars = json!({
        "steve.rogers@example.com": {"var1": 123},
        "juan.diaz@example.com": {"var1": 456}
    });

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .to("juan.diaz@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .provider_option("recipient_vars", recipient_vars);

    Mock::given(method("POST"))
        .and(path("/avengers.com/messages"))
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
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .provider_option("tags", json!(["worldwide-peace", "unity"]));

    Mock::given(method("POST"))
        .and(path("/avengers.com/messages"))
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
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .header("In-Reply-To", "<1234@example.com>")
        .header("X-Accept-Language", "en")
        .header("X-Mailer", "missive");

    Mock::given(method("POST"))
        .and(path("/avengers.com/messages"))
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
async fn deliver_with_401_response() {
    let server = MockServer::start().await;
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/avengers.com/messages"))
        .respond_with(ResponseTemplate::new(401).set_body_string("Forbidden"))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(401));
    assert!(err.to_string().contains("HTTP 401"));
    assert!(!err.to_string().contains("Forbidden"));
}

#[tokio::test]
async fn deliver_with_500_response() {
    let server = MockServer::start().await;
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/avengers.com/messages"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "errors": ["The provided authorization grant is invalid, expired, or revoked"],
            "message": "error"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(500));
    assert!(err.to_string().contains("HTTP 500"));
}

#[tokio::test]
async fn deliver_with_pii_json_and_502_html_never_leaks_pii() {
    let server = MockServer::start().await;
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());
    let sensitive = "secret-recipient@example.com";

    Mock::given(method("POST"))
        .and(path("/avengers.com/messages"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "message": format!("'to' parameter is not a valid address: {sensitive}")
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
        .and(path("/avengers.com/messages"))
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
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/avengers.com/messages"))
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
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());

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
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hi");

    let result = mailer.deliver(&email).await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("to"));
}

// ============================================================================
// EU Base URL Test
// ============================================================================

#[tokio::test]
async fn deliver_with_eu_base_url_returns_ok() {
    let server = MockServer::start().await;
    // Simulate EU endpoint by using custom base_url
    let mailer = MailgunMailer::new("fake-api-key", "avengers.eu").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/avengers.eu/messages"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
}

// ============================================================================
// Provider Name Test
// ============================================================================

#[test]
fn provider_name_returns_mailgun() {
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com");
    assert_eq!(mailer.provider_name(), "mailgun");
}

// ============================================================================
// Duplicate-Recipient Delivery Tests
// ============================================================================

#[tokio::test]
async fn deliver_deduplicates_recipients_in_multipart_form_with_precedence() {
    let server = MockServer::start().await;
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());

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
        .and(path("/avengers.com/messages"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let body = String::from_utf8_lossy(&requests[0].body);

    assert!(body.contains("name=\"to\"\r\n\r\nsteve@example.com, user@xn--r8jz45g.jp\r\n"));
    assert!(body.contains("name=\"cc\"\r\n\r\nbruce@example.com\r\n"));
    assert!(!body.contains("name=\"bcc\""));
}

// ============================================================================
// Typed Provider Options & URL Path Encoding Tests
// ============================================================================

#[tokio::test]
async fn deliver_rejects_mistyped_provider_options_before_http() {
    use missive::MailError;

    let server = MockServer::start().await;
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());
    let sensitive = "secret-option-pii@example.com";

    Mock::given(method("POST"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let cases = [
        ("custom_vars", json!(sensitive)),
        ("custom_vars", json!(null)),
        ("recipient_vars", json!(["bad"])),
        ("recipient_vars", json!({"user@example.com": false})),
        ("recipient_vars", json!({"user@example.com": null})),
        ("recipient_vars", json!(null)),
        ("sending_options", json!(sensitive)),
        ("sending_options", json!({"dkim": null})),
        ("sending_options", json!({"dkim": {"nested": true}})),
        ("sending_options", json!({"dkim": ["yes"]})),
        ("sending_options", json!(null)),
        ("tags", json!(sensitive)),
        ("tags", json!(["ok", 42])),
        ("tags", json!(null)),
        ("template_name", json!(123)),
        ("template_name", json!(null)),
        ("template_options", json!(sensitive)),
        ("template_options", json!({"version": false})),
        ("template_options", json!({"version": 123})),
        ("template_options", json!({"version": {"nested": 1}})),
        ("template_options", json!({"variables": false})),
        ("template_options", json!(null)),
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
async fn deliver_rejects_invalid_domain_path_segments_before_http() {
    use missive::MailError;

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    for invalid_domain in [
        "", "   ", ".", "..", "../evil", "a/b", "a\\b", "a?x=1", "a#frag", "a b", "a\nb", "a\x00b",
        "a\x7fb",
    ] {
        let mailer = MailgunMailer::new("fake-api-key", invalid_domain).base_url(server.uri());
        let err = mailer
            .deliver(&valid_email())
            .await
            .expect_err("invalid domain path segment must fail before HTTP");
        assert!(
            matches!(err, MailError::Configuration(_)),
            "expected Configuration error for {invalid_domain:?}, got {err:?}"
        );
        assert!(!err.to_string().contains("evil"));
        assert!(!err.to_string().contains("frag"));
    }
}

#[tokio::test]
async fn deliver_percent_encodes_domain_segment_and_trims_trailing_slash() {
    let server = MockServer::start().await;
    let mailer = MailgunMailer::new("fake-api-key", "mg+test@1.avengers.com")
        .base_url(format!("{}/", server.uri()));

    Mock::given(method("POST"))
        .and(path("/mg%2Btest%401.avengers.com/messages"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok(), "expected Ok, got: {result:?}");
}

#[tokio::test]
async fn deliver_many_preflights_all_emails_and_domain_before_sending_any_http() {
    use missive::{MailError, PreparedEmail};

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());
    let valid = valid_email();
    let invalid =
        valid_email().provider_option("recipient_vars", json!({"user@example.com": false}));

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

    let bad_domain_mailer = MailgunMailer::new("fake-api-key", "../evil").base_url(server.uri());
    let err_domain = bad_domain_mailer
        .deliver_many_prepared(&[PreparedEmail::new(valid).unwrap()])
        .await
        .expect_err("invalid domain must fail batch preflight before HTTP");
    assert!(matches!(err_domain, MailError::Configuration(_)));
}

#[tokio::test]
async fn deliver_preserves_custom_header_order_and_duplicate_headers_in_multipart_form() {
    let server = MockServer::start().await;
    let mailer = MailgunMailer::new("fake-api-key", "avengers.com").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Multi-value headers")
        .text_body("Hello")
        .header("X-Z-First", "1")
        .header("X-Tag", "alpha")
        .header("X-Middle", "mid")
        .header("x-tag", "beta")
        .header("X-Tag", "gamma");

    Mock::given(method("POST"))
        .and(path("/avengers.com/messages"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let raw = String::from_utf8_lossy(&requests[0].body);

    let expected_parts = [
        "name=\"h:X-Z-First\"\r\n\r\n1\r\n",
        "name=\"h:X-Tag\"\r\n\r\nalpha\r\n",
        "name=\"h:X-Middle\"\r\n\r\nmid\r\n",
        "name=\"h:x-tag\"\r\n\r\nbeta\r\n",
        "name=\"h:X-Tag\"\r\n\r\ngamma\r\n",
    ];
    let mut cursor = 0;
    for part in expected_parts {
        let found = raw[cursor..]
            .find(part)
            .unwrap_or_else(|| panic!("missing multipart header part {part:?} in:\n{raw}"));
        cursor += found + part.len();
    }
}
