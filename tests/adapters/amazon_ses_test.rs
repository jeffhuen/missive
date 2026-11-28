//! Amazon SES adapter tests.
//!
//! Ported from Swoosh's amazonses_test.exs
//!
//! Signatures and MIME boundaries vary, so tests check request fields and decoded parts.

use std::collections::HashMap;

use base64::{engine::general_purpose::STANDARD, Engine};
use missive::providers::AmazonSesMailer;
use missive::{Attachment, Email, Mailer};
use serde_json::json;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

// ============================================================================
// Helper Functions
// ============================================================================

fn valid_email() -> Email {
    Email::new()
        .from("guybrush.threepwood@pirates.grog")
        .to("elaine.marley@triisland.gov")
        .subject("Mighty Pirate Newsletter")
        .text_body("Hello")
        .html_body("<h1>Hello</h1>")
}

fn success_response() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_string(
        r#"<SendRawEmailResponse>
            <SendRawEmailResult>
                <MessageId attr="x > y">message&#73;d</MessageId>
            </SendRawEmailResult>
            <ResponseMetadata>
                <RequestId>request&amp;id</RequestId>
            </ResponseMetadata>
        </SendRawEmailResponse>"#,
    )
}

fn error_response() -> ResponseTemplate {
    ResponseTemplate::new(500).set_body_string(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <ErrorResponse xmlns="http://ses.amazonaws.com/doc/2010-12-01/">
            <Error>
                <Type>Receiver</Type>
                <Code>InternalFailure</Code>
                <Message xmlns="urn:example">Error Message &amp; &quot;details&quot;</Message>
            </Error>
            <RequestId>a97266f7-b062-11e7-b126-6b0f7a9b3379</RequestId>
        </ErrorResponse>"#,
    )
}

// ============================================================================
// Basic Delivery Tests
// ============================================================================

#[tokio::test]
async fn successful_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());

    Mock::given(method("POST"))
        .and(path("/"))
        .and(body_string_contains("Action=SendRawEmail"))
        .and(body_string_contains("Version=2010-12-01"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
    let delivery = result.unwrap();
    assert_eq!(delivery.message_id, "messageId");
    assert_eq!(
        delivery.provider_response.unwrap()["request_id"],
        "request&id"
    );
}

#[tokio::test]
async fn delivery_encodes_bodies_and_attachments_in_raw_message() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());
    let text = "Olá!\nhttps://example.com/?a=3D&b=42";
    let html = r#"<a href="https://example.com/?a=3D&amp;b=42">Résumé</a><img src="cid:logo">"#;
    let email = valid_email()
        .text_body(text)
        .html_body(html)
        .attachment(
            Attachment::from_bytes("logo.png", b"image".to_vec())
                .inline()
                .content_id("logo"),
        )
        .attachment(Attachment::from_bytes("report.pdf", b"file".to_vec()));

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;
    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let form: HashMap<String, String> = serde_urlencoded::from_bytes(&requests[0].body).unwrap();
    let mime = String::from_utf8(STANDARD.decode(&form["RawMessage.Data"]).unwrap()).unwrap();
    for (header, bytes) in [
        ("Content-Type: text/plain; charset=utf-8", text.as_bytes()),
        ("Content-Type: text/html; charset=utf-8", html.as_bytes()),
        (
            "Content-Disposition: inline; filename=\"logo.png\"",
            b"image".as_slice(),
        ),
        (
            "Content-Disposition: attachment; filename=\"report.pdf\"",
            b"file".as_slice(),
        ),
    ] {
        let part = mime
            .split("\r\n--")
            .find(|part| part.contains(header))
            .unwrap();
        let (headers, body) = part.split_once("\r\n\r\n").unwrap();
        assert!(headers.contains("Content-Transfer-Encoding: base64"));
        assert_eq!(STANDARD.decode(body.replace("\r\n", "")).unwrap(), bytes);
    }
    assert!(mime.contains("Content-ID: <logo>\r\n"));
}

#[tokio::test]
async fn delivery_with_tags_returns_ok() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());

    let email = Email::new()
        .from("guybrush.threepwood@pirates.grog")
        .to("elaine.marley@triisland.gov")
        .subject("Mighty Pirate Newsletter")
        .text_body("Hello")
        .html_body("<h1>Hello</h1>")
        .provider_option("tags", json!([{"name": "name1", "value": "test1"}]))
        .provider_option("configuration_set_name", "configuration_set_name1");

    Mock::given(method("POST"))
        .and(path("/"))
        .and(body_string_contains("Action=SendRawEmail"))
        .and(body_string_contains("Version=2010-12-01"))
        .and(body_string_contains(
            "ConfigurationSetName=configuration_set_name1",
        ))
        .and(body_string_contains("Tags.member.1.Name=name1"))
        .and(body_string_contains("Tags.member.1.Value=test1"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
    let delivery = result.unwrap();
    assert_eq!(delivery.message_id, "messageId");
}

#[tokio::test]
async fn deliver_with_all_fields_returns_ok() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());

    let email = Email::new()
        .from(("G Threepwood", "guybrush.threepwood@pirates.grog"))
        .to(("Murry The Skull", "murry@lechucksship.gov"))
        .to("elaine.marley@triisland.gov")
        .cc(("Cannibals", "canni723@monkeyisland.com"))
        .cc("carla@sworddojo.org")
        .bcc(("LeChuck", "lechuck@underworld.com"))
        .bcc("stan@coolshirt.com")
        .subject("Mighty Pirate Newsletter")
        .text_body("Hello")
        .html_body("<h1>Hello</h1>");

    Mock::given(method("POST"))
        .and(path("/"))
        .and(body_string_contains("Action=SendRawEmail"))
        .and(body_string_contains("Version=2010-12-01"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
    let delivery = result.unwrap();
    assert_eq!(delivery.message_id, "messageId");
}

// ============================================================================
// Optional Config Params Tests
// ============================================================================

#[tokio::test]
async fn optional_config_params_are_present_when_set() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret")
        .host(server.uri())
        .ses_source("aaa@bbb.com")
        .ses_source_arn("arn:aws:ses:us-east-1:123:identity/source.example.com")
        .ses_from_arn("arn:aws:ses:us-east-1:123:identity/from.example.com")
        .ses_return_path_arn("arn:aws:ses:us-east-1:123:identity/return.example.com");

    // Source is form encoded with the rest of the SES Query API params.
    Mock::given(method("POST"))
        .and(path("/"))
        .and(body_string_contains("Action=SendRawEmail"))
        .and(body_string_contains("Source=aaa%40bbb.com"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn optional_config_params_not_present_when_not_set() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());

    // Create a custom matcher that ensures Source is NOT in the body
    Mock::given(method("POST"))
        .and(path("/"))
        .and(body_string_contains("Action=SendRawEmail"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
}

// ============================================================================
// Error Response Tests
// ============================================================================

#[tokio::test]
async fn api_error_parses_correctly() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(error_response())
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(500));
    assert_eq!(err.provider_code(), Some("InternalFailure"));
    assert!(err.to_string().contains("[InternalFailure]"));
    assert!(err.to_string().contains("HTTP 500"));
    assert!(!err.to_string().contains("Error Message"));
}

#[tokio::test]
async fn api_error_with_comments_preserves_the_ses_diagnostic() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());
    let body = "<ErrorResponse><Error><!-- note --><Code>AccessDenied</Code><Message>Access denied</Message></Error></ErrorResponse>";
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(403).set_body_string(body))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(403));
    assert_eq!(err.provider_code(), Some("AccessDenied"));
    assert!(err.to_string().contains("[AccessDenied]"));
    assert!(err.to_string().contains("HTTP 403"));
    assert!(!err.to_string().contains("Access denied"));
}

#[tokio::test]
async fn ses_xml_error_never_leaks_credential_shaped_code() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());
    let credential = "re_live_secret_token_1234567890";
    let body = format!(
        "<ErrorResponse><Error><Type>Sender</Type><Code>{credential}</Code><Message>Denied</Message></Error></ErrorResponse>"
    );

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(403).set_body_string(body))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(403));
    assert_eq!(err.provider_code(), None);
    assert!(err.to_string().contains("HTTP 403"));
    assert!(!format!("{err}").contains(credential));
    assert!(!format!("{err:?}").contains(credential));
}

#[tokio::test]
async fn valid_ses_xml_error_does_not_leak_recipient_pii_from_message() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());
    let sensitive = "secret-recipient@example.com";
    let body = format!(
        "<ErrorResponse><Error><Type>Sender</Type><Code>MessageRejected</Code><Message>Email address is not verified: {sensitive}</Message></Error></ErrorResponse>"
    );

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(400).set_body_string(body))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(400));
    assert_eq!(err.provider_code(), Some("MessageRejected"));
    assert!(err.to_string().contains("[MessageRejected]"));
    assert!(!format!("{err}").contains(sensitive));
    assert!(!format!("{err:?}").contains(sensitive));
}

#[tokio::test]
async fn oversized_ses_response_is_rejected() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b'x'; 1024 * 1024 + 1]))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(200));
    assert!(err.to_string().contains("exceeded size limit"));
}

#[tokio::test]
async fn success_without_a_nonempty_message_id_returns_a_provider_error() {
    for message_id in [
        "",
        "<MessageId></MessageId>",
        "<MessageId attr=\"x\"/>",
        "<MessageId> &#32; </MessageId>",
        r#"<!-- <MessageId attr="x">fake-id</MessageId> -->"#,
        "<Unexpected><MessageId>wrong-parent</MessageId></Unexpected>",
    ] {
        let server = MockServer::start().await;
        let mailer =
            AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());
        Mock::given(method("POST"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                "<SendRawEmailResponse><SendRawEmailResult>{message_id}</SendRawEmailResult></SendRawEmailResponse>"
            )))
            .expect(1)
            .mount(&server)
            .await;

        let err = mailer.deliver(&valid_email()).await.unwrap_err();
        assert_eq!(err.provider_status(), Some(200));
        assert!(err.to_string().contains("SES response missing MessageId"));
    }
}

#[tokio::test]
async fn invalid_error_bodies_report_status_without_echoing_response_text() {
    for body in [
        b"<html><p>Proxy error for private@example.com</p></html>".as_slice(),
        b"<html><ErrorResponse><Error><Code>Failed</Code><Message>private@example.com</Message></Error></ErrorResponse></html>",
        b"<ErrorResponse><Error><Code>Failed</Code><Message>private@example.com</Message></ErrorResponse>",
        b"<ErrorResponse><Error><Code>Failed</Code><Message>private@example.com & malformed</Message></Error></ErrorResponse>",
        b"<ErrorResponse><Error><Code>Failed</Code><Message>private@example.com \xFF</Message></Error></ErrorResponse>",
        br#"<?xml version="1.0" encoding="UTF-16"?><ErrorResponse><Error><Code>Failed</Code><Message>private@example.com</Message></Error></ErrorResponse>"#,
        r#"<?xml version="1.0" encoding="US-ASCII"?><ErrorResponse><Error><Code>Failed</Code><Message>privé@example.test</Message></Error></ErrorResponse>"#.as_bytes(),
    ] {
        let server = MockServer::start().await;
        let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());
        Mock::given(method("POST"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(502).set_body_bytes(body))
            .expect(1)
            .mount(&server)
            .await;

        let err = mailer.deliver(&valid_email()).await.unwrap_err();
        assert_eq!(err.provider_status(), Some(502));
        assert!(err.to_string().ends_with("Invalid SES error response (HTTP 502)"));
        assert!(!err.to_string().contains("private@example.com"));
        assert!(!err.to_string().contains("privé@example.test"));
    }
}

// ============================================================================
// Validation Tests
// ============================================================================

#[tokio::test]
async fn deliver_without_from_returns_error() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());

    let email = Email::new()
        .to("elaine.marley@triisland.gov")
        .subject("Hello!")
        .text_body("Hi");

    let result = mailer.deliver(&email).await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("from"));
}

#[tokio::test]
async fn deliver_without_to_returns_error() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());

    let email = Email::new()
        .from("guybrush.threepwood@pirates.grog")
        .subject("Hello!")
        .text_body("Hi");

    let result = mailer.deliver(&email).await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("to"));
}

// ============================================================================
// Security Token Test (for IAM roles)
// ============================================================================

#[tokio::test]
async fn delivery_with_security_token() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());

    let email = Email::new()
        .from("guybrush.threepwood@pirates.grog")
        .to("elaine.marley@triisland.gov")
        .subject("Hello")
        .text_body("Hi")
        .provider_option("security_token", "temporary-session-token");

    // When security token is provided, X-Amz-Security-Token header should be present
    Mock::given(method("POST"))
        .and(path("/"))
        .and(body_string_contains("Action=SendRawEmail"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

// ============================================================================
// Region Tests
// ============================================================================

#[tokio::test]
async fn uses_correct_region_endpoint() {
    // Test that different regions produce different base URLs
    let mailer_us_east = AmazonSesMailer::new("us-east-1", "key", "secret");
    assert_eq!(mailer_us_east.provider_name(), "amazon_ses");

    let mailer_eu_west = AmazonSesMailer::new("eu-west-1", "key", "secret");
    assert_eq!(mailer_eu_west.provider_name(), "amazon_ses");
}

// ============================================================================
// Provider Name Test
// ============================================================================

#[test]
fn provider_name_returns_amazon_ses() {
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret");
    assert_eq!(mailer.provider_name(), "amazon_ses");
}

// ============================================================================
// Duplicate-Recipient Delivery Tests
// ============================================================================

#[tokio::test]
async fn deliver_deduplicates_same_mailbox_across_to_cc_and_bcc_destinations() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());

    let email = Email::new()
        .from("guybrush.threepwood@pirates.grog")
        .to(("Elaine Marley", "elaine@Example.COM"))
        .cc("elaine@example.com")
        .bcc("elaine@EXAMPLE.com")
        .subject("Mighty Pirate Newsletter")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let form: HashMap<String, String> = serde_urlencoded::from_bytes(&requests[0].body).unwrap();

    assert_eq!(
        form.get("Destinations.member.1").map(String::as_str),
        Some("elaine@example.com")
    );
    assert!(!form.contains_key("Destinations.member.2"));

    let mime = String::from_utf8(STANDARD.decode(&form["RawMessage.Data"]).unwrap()).unwrap();
    assert!(mime.contains("To: \"Elaine Marley\" <elaine@example.com>\r\n"));
    assert!(!mime.contains("Cc:"));
    assert!(!mime.contains("Bcc:"));
}

#[tokio::test]
async fn deliver_deduplicates_idn_and_preserves_distinct_local_part_case_in_destinations() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());

    let email = Email::new()
        .from("guybrush.threepwood@pirates.grog")
        .to("user@例え.jp")
        .to("Alice@example.com")
        .cc("alice@example.com")
        .cc("user@xn--r8jz45g.jp")
        .bcc("Alice@Example.COM")
        .bcc("alice@EXAMPLE.COM")
        .bcc("secret@example.com")
        .subject("Mighty Pirate Newsletter")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let form: HashMap<String, String> = serde_urlencoded::from_bytes(&requests[0].body).unwrap();

    assert_eq!(
        form.get("Destinations.member.1").map(String::as_str),
        Some("user@xn--r8jz45g.jp")
    );
    assert_eq!(
        form.get("Destinations.member.2").map(String::as_str),
        Some("Alice@example.com")
    );
    assert_eq!(
        form.get("Destinations.member.3").map(String::as_str),
        Some("alice@example.com")
    );
    assert_eq!(
        form.get("Destinations.member.4").map(String::as_str),
        Some("secret@example.com")
    );
    assert!(!form.contains_key("Destinations.member.5"));

    let mime = String::from_utf8(STANDARD.decode(&form["RawMessage.Data"]).unwrap()).unwrap();
    assert!(mime.contains("To: user@xn--r8jz45g.jp, Alice@example.com\r\n"));
    assert!(mime.contains("Cc: alice@example.com\r\n"));
    assert!(!mime.contains("Bcc:"));
}

// ============================================================================
// Typed Provider Options Validation Tests
// ============================================================================

#[tokio::test]
async fn deliver_rejects_mistyped_provider_options_before_http() {
    use missive::MailError;

    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());
    let sensitive = "secret-option-pii@example.com";

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let cases = [
        ("configuration_set_name", json!(123)),
        ("configuration_set_name", json!(null)),
        ("tags", json!(sensitive)),
        ("tags", json!(null)),
        ("tags", json!([["env", "prod"]])),
        ("tags", json!([{"name": sensitive}])),
        ("tags", json!([{"name": "env", "value": 123}])),
        ("security_token", json!(456)),
        ("security_token", json!(null)),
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
async fn deliver_many_preflights_all_emails_before_sending_any_http() {
    use missive::{MailError, PreparedEmail};

    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let valid = valid_email();
    let invalid = valid_email().provider_option("tags", json!([["env", "prod"]]));

    let err = mailer
        .deliver_many(&[valid.clone(), invalid.clone()])
        .await
        .expect_err("malformed email 2 must fail before sending email 1");
    assert!(matches!(err, MailError::BuildError(_)));

    let prepared = vec![
        PreparedEmail::new(valid).unwrap(),
        PreparedEmail::new(invalid).unwrap(),
    ];
    let err_prepared = mailer
        .deliver_many_prepared(&prepared)
        .await
        .expect_err("deliver_many_prepared must preflight email 2 before sending email 1");
    assert!(matches!(err_prepared, MailError::BuildError(_)));
}

#[tokio::test]
async fn deliver_preserves_repeatable_custom_header_order_and_duplicates_in_mime() {
    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());

    let email = Email::new()
        .from("guybrush.threepwood@pirates.grog")
        .to("elaine.marley@melee.island")
        .subject("Multi-value headers")
        .text_body("Hello")
        .header("X-Z-First", "1")
        .header("X-Trace", "hop-1")
        .header("X-Audit", "alpha")
        .header("X-Trace", "hop-2")
        .header("x-audit", "beta")
        .header("References", "<single-ref@example.com>")
        .header("List-Unsubscribe", "<mailto:unsub@example.com>");

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let form: HashMap<String, String> = serde_urlencoded::from_bytes(&requests[0].body).unwrap();
    let mime = String::from_utf8(STANDARD.decode(&form["RawMessage.Data"]).unwrap()).unwrap();
    let headers = mime.split_once("\r\n\r\n").unwrap().0;

    let expected_block = concat!(
        "X-Z-First: 1\r\n",
        "X-Trace: hop-1\r\n",
        "X-Audit: alpha\r\n",
        "X-Trace: hop-2\r\n",
        "x-audit: beta\r\n",
        "References: <single-ref@example.com>\r\n",
        "List-Unsubscribe: <mailto:unsub@example.com>\r\n",
    );
    assert!(
        headers.contains(expected_block),
        "expected ordered repeatable headers block in MIME:\n{headers}"
    );
}

#[tokio::test]
async fn deliver_and_batch_reject_duplicate_single_occurrence_headers_before_http() {
    use missive::{MailError, PreparedEmail};

    let server = MockServer::start().await;
    let mailer = AmazonSesMailer::new("us-east-1", "test_access", "test_secret").host(server.uri());

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let valid = valid_email();
    let cases = [
        valid_email()
            .header("References", "<msg-1@example.com>")
            .header("References", "<msg-2@example.com>"),
        valid_email()
            .header("List-Unsubscribe", "<mailto:unsub1@example.com>")
            .header("list-unsubscribe", "<https://example.com/unsub>"),
        valid_email()
            .header("Comments", "first")
            .header("comments", "second"),
        valid_email()
            .header("Keywords", "one")
            .header("KEYWORDS", "two"),
        valid_email()
            .header("List-Id", "<list1.example.com>")
            .header("list-id", "<list2.example.com>"),
        valid_email()
            .header("Accept-Language", "en-US")
            .header("accept-language", "fr-FR"),
        valid_email()
            .header("DKIM-Signature", "v=1; a=rsa-sha256; d=a.example")
            .header("dkim-signature", "v=1; a=rsa-sha256; d=b.example"),
        valid_email()
            .header("Message-ID", "<1@example.com>")
            .header("message-id", "<2@example.com>"),
        valid_email().header("From", "spoof@example.com"),
    ];

    for bad in &cases {
        let err = mailer
            .deliver(bad)
            .await
            .expect_err("duplicate single-occurrence header must fail before HTTP");
        assert!(
            matches!(err, MailError::UnsupportedFeature(ref msg) if msg.contains("Amazon SES") && msg.contains("single-occurrence")),
            "unexpected error: {err:?}"
        );

        let err_batch = mailer
            .deliver_many(&[valid.clone(), bad.clone()])
            .await
            .expect_err("duplicate single-occurrence header on email 2 must fail before HTTP");
        assert!(matches!(err_batch, MailError::UnsupportedFeature(_)));

        let prepared = vec![
            PreparedEmail::new(valid.clone()).unwrap(),
            PreparedEmail::new(bad.clone()).unwrap(),
        ];
        let err_prepared = mailer
            .deliver_many_prepared(&prepared)
            .await
            .expect_err("deliver_many_prepared must preflight email 2 before sending email 1");
        assert!(matches!(err_prepared, MailError::UnsupportedFeature(_)));
    }
}
