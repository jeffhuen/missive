//! Gmail adapter tests.
//!
//! Ported from Swoosh's gmail_test.exs

use missive::providers::GmailMailer;
use missive::{Attachment, Email, MailError, Mailer};
use serde_json::json;
use wiremock::matchers::{body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

// ============================================================================
// Helper Functions
// ============================================================================

fn valid_email() -> Email {
    Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
}

fn success_response() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "id": "msg-12345",
        "threadId": "thread-67890",
        "labelIds": ["SENT"]
    }))
}

// ============================================================================
// Basic Delivery Tests
// ============================================================================

#[tokio::test]
async fn successful_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("Content-Type", "message/rfc822"))
        .and(header("Authorization", "Bearer test_access_token"))
        // Check RFC 2822 message contains expected fields
        .and(body_string_contains("Subject: Hello, Avengers!"))
        .and(body_string_contains("To: tony.stark@example.com"))
        .and(body_string_contains("From: steve.rogers@example.com"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
    let delivery = result.unwrap();
    assert_eq!(delivery.message_id, "msg-12345");
}

#[tokio::test]
async fn text_only_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("Content-Type", "message/rfc822"))
        .and(body_string_contains("Subject: Hello, Avengers!"))
        .and(body_string_contains("Hello"))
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
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to("wasp.avengers@example.com")
        .to(("Steve Rogers", "steve.rogers@example.com"))
        .cc(("Bruce Banner", "hulk.smash@example.com"))
        .cc("thor.odinson@example.com")
        .bcc(("Clinton Francis Barton", "hawk.eye@example.com"))
        .bcc("beast.avengers@example.com")
        .reply_to("iron.stark@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("Content-Type", "message/rfc822"))
        // Check for Subject
        .and(body_string_contains("Subject: Hello, Avengers!"))
        // Check for From with name
        .and(body_string_contains("T Stark"))
        // Check for To addresses
        .and(body_string_contains("wasp.avengers@example.com"))
        .and(body_string_contains("steve.rogers@example.com"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

// ============================================================================
// Attachment Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_attachment_returns_ok() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    let attachment = Attachment::from_bytes("test.txt", b"Hello World".to_vec());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("With Attachment")
        .text_body("See attached")
        .attachment(attachment);

    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("Content-Type", "message/rfc822"))
        .and(body_string_contains("Subject: With Attachment"))
        .and(body_string_contains("test.txt"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_groups_inline_attachments_in_related() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("Content-Type", "message/rfc822"))
        .and(body_string_contains("Content-ID: <logo>\r\n"))
        .respond_with(success_response())
        .expect(2)
        .mount(&server)
        .await;

    let inline_only = valid_email()
        .html_body("<img src=\"cid:logo\">")
        .attachment(
            Attachment::from_bytes("café logo.png", vec![1, 2, 3])
                .inline()
                .content_id("<logo>"),
        );
    let mixed = inline_only
        .clone()
        .text_body("Logo")
        .attachment(Attachment::from_bytes("report.txt", b"Report".to_vec()));
    mailer.deliver(&inline_only).await.unwrap();
    mailer.deliver(&mixed).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let inline_raw = std::str::from_utf8(&requests[0].body).unwrap();
    let mixed_raw = std::str::from_utf8(&requests[1].body).unwrap();

    let (headers, body) = inline_raw.split_once("\r\n\r\n").unwrap();
    assert!(headers.contains("Content-Type: multipart/related;"));
    assert!(headers.contains("type=\"text/html\""));
    assert!(!inline_raw.contains("multipart/mixed"));
    assert!(body.contains("Content-Disposition: inline"));

    let (headers, body) = mixed_raw.split_once("\r\n\r\n").unwrap();
    assert!(headers.contains("Content-Type: multipart/mixed;"));
    let (_, related) = body.split_once("Content-Type: multipart/related;").unwrap();
    let (related_headers, _) = related.split_once("\r\n\r\n").unwrap();
    assert!(related_headers.contains("type=\"multipart/alternative\""));
    assert!(body.contains("Content-Disposition: attachment; filename=\"report.txt\""));
}

#[tokio::test]
async fn deliver_rejects_non_ascii_and_whitespace_content_ids_before_upload() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    Mock::given(method("POST"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    for filename in ["café.png", "logo image.png", "logo\timage.png"] {
        let email =
            valid_email().attachment(Attachment::from_bytes(filename, vec![1, 2, 3]).inline());
        assert!(matches!(
            mailer.deliver(&email).await,
            Err(MailError::BuildError(_))
        ));
    }
}

// ============================================================================
// Error Response Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_unauthorized_error() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("invalid_token").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": {
                "code": 401,
                "message": "Invalid Credentials",
                "status": "UNAUTHENTICATED"
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(401));
    assert_eq!(err.provider_code(), Some("UNAUTHENTICATED"));
    let display = err.to_string();
    assert!(display.contains("UNAUTHENTICATED"));
    assert!(display.contains("401"));
    assert!(!display.contains("Invalid Credentials"));
}

#[tokio::test]
async fn deliver_with_500_response() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "error": {
                "code": 500,
                "message": "Internal Server Error"
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(500));
    assert_eq!(err.provider_code(), Some("500"));
}

#[tokio::test]
async fn deliver_with_pii_json_and_502_html_never_leaks_pii() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());
    let sensitive = "secret-recipient@example.com";

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {
                "code": 400,
                "status": "INVALID_ARGUMENT",
                "message": format!("Invalid To header: {sensitive}")
            }
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;

    let json_err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(json_err.provider_status(), Some(400));
    assert_eq!(json_err.provider_code(), Some("INVALID_ARGUMENT"));
    assert!(!format!("{json_err}").contains(sensitive));
    assert!(!format!("{json_err:?}").contains(sensitive));

    Mock::given(method("POST"))
        .and(path("/"))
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
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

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
async fn deliver_never_leaks_credential_shaped_error_code() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());
    let credential = "re_live_secret_token_1234567890";

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": {
                "status": credential,
                "errors": [{"reason": credential}],
                "message": format!("Invalid token {credential}")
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
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    let email = Email::new()
        .to("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hi");

    let result = mailer.deliver(&email).await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("from"));
}

#[tokio::test]
async fn deliver_without_to_returns_error() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .subject("Hello!")
        .text_body("Hi");

    let result = mailer.deliver(&email).await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("to"));
}

// ============================================================================
// Response Data Tests
// ============================================================================

#[tokio::test]
async fn delivery_result_contains_thread_id() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "msg-abc123",
            "threadId": "thread-xyz789",
            "labelIds": ["SENT", "IMPORTANT"]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
    let delivery = result.unwrap();
    assert_eq!(delivery.message_id, "msg-abc123");

    // Check provider response contains thread info
    let response = delivery.provider_response.unwrap();
    assert_eq!(response["threadId"], "thread-xyz789");
    assert_eq!(response["labelIds"], json!(["SENT", "IMPORTANT"]));
}

// ============================================================================
// Provider Name Test
// ============================================================================

#[test]
fn provider_name_returns_gmail() {
    let mailer = GmailMailer::new("test_access_token");
    assert_eq!(mailer.provider_name(), "gmail");
}

// ============================================================================
// Duplicate-Recipient Delivery Tests
// ============================================================================

#[tokio::test]
async fn deliver_deduplicates_mime_recipient_headers_with_to_cc_bcc_precedence() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony@Example.COM")
        .to("tony@example.com")
        .cc("tony@EXAMPLE.com")
        .cc("bruce@example.com")
        .bcc("tony@example.com")
        .bcc("bruce@Example.COM")
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let raw = std::str::from_utf8(&requests[0].body).unwrap();
    let headers = raw.split_once("\r\n\r\n").unwrap().0;
    assert!(headers.contains("To: tony@example.com\r\n"));
    assert!(headers.contains("Cc: bruce@example.com\r\n"));
    assert!(!headers.contains("Bcc:"));
}

fn unfolded_headers(raw_body: &[u8]) -> String {
    let Ok(raw) = std::str::from_utf8(raw_body) else {
        panic!("expected UTF-8 raw MIME body");
    };
    let Some((headers, _)) = raw.split_once("\r\n\r\n") else {
        panic!("expected CRLF header/body separator in raw MIME body");
    };
    headers.replace("\r\n ", " ")
}

fn header_line<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    let prefix = format!("{name}:");
    headers.split("\r\n").find(|line| {
        line.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(&prefix))
    })
}

#[tokio::test]
async fn deliver_preserves_bcc_header_for_bcc_only_recipients() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .bcc(("Clinton Francis Barton", "hawk.eye@example.com"))
        .bcc("beast.avengers@example.com")
        .subject("Secret briefing")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("Content-Type", "message/rfc822"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let headers = unfolded_headers(&requests[0].body);
    assert_eq!(
        header_line(&headers, "To"),
        Some("To: tony.stark@example.com")
    );
    assert_eq!(header_line(&headers, "Cc"), None);
    assert_eq!(
        header_line(&headers, "Bcc"),
        Some("Bcc: \"Clinton Francis Barton\" <hawk.eye@example.com>, beast.avengers@example.com")
    );
}

#[tokio::test]
async fn deliver_preserves_deduplicated_bcc_header_with_to_cc_bcc_case_and_idn_rules() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony@Example.COM")
        .to("tony@example.com")
        .to("Tony@example.com")
        .to("user@例え.jp")
        .cc("tony@EXAMPLE.com")
        .cc("bruce@example.com")
        .cc("bruce@Example.COM")
        .bcc("tony@example.com")
        .bcc("bruce@EXAMPLE.com")
        .bcc("user@xn--r8jz45g.jp")
        .bcc("natasha@example.com")
        .bcc("natasha@Example.COM")
        .bcc("Natasha@example.com")
        .bcc("agent@例え.jp")
        .bcc("agent@xn--r8jz45g.jp")
        .subject("Deduplicated Bcc on Gmail")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("Content-Type", "message/rfc822"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let headers = unfolded_headers(&requests[0].body);
    assert_eq!(
        header_line(&headers, "To"),
        Some("To: tony@example.com, Tony@example.com, user@xn--r8jz45g.jp")
    );
    assert_eq!(header_line(&headers, "Cc"), Some("Cc: bruce@example.com"));
    assert_eq!(
        header_line(&headers, "Bcc"),
        Some("Bcc: natasha@example.com, Natasha@example.com, agent@xn--r8jz45g.jp")
    );
}

#[tokio::test]
async fn deliver_preserves_raw_bcc_header_override_for_mixed_and_lowercase_names() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("Content-Type", "message/rfc822"))
        .respond_with(success_response())
        .expect(3)
        .mount(&server)
        .await;

    for header_name in ["Bcc", "bcc"] {
        let email = Email::new()
            .from("steve.rogers@example.com")
            .to("tony@example.com")
            .cc("bruce@example.com")
            .bcc("ignored@example.com")
            .header(
                header_name,
                "tony@Example.COM, bruce@EXAMPLE.com, =?UTF-8?B?Sm9zw6k=?= <natasha@example.com>, natasha@Example.COM",
            )
            .subject("Raw Bcc override")
            .text_body("Hello");

        mailer.deliver(&email).await.unwrap();
    }

    let all_dup_raw_bcc = Email::new()
        .from("steve.rogers@example.com")
        .to("tony@example.com")
        .header("bcc", "tony@Example.COM")
        .subject("All-duplicate raw Bcc")
        .text_body("Hello");

    mailer.deliver(&all_dup_raw_bcc).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    for (idx, header_name) in ["Bcc", "bcc"].into_iter().enumerate() {
        let headers = unfolded_headers(&requests[idx].body);
        assert_eq!(
            header_line(&headers, "Bcc"),
            Some(format!("{header_name}: =?UTF-8?B?Sm9zw6k=?= <natasha@example.com>").as_str()),
            "failed for raw header {header_name:?}:\n{headers}"
        );
        assert!(!headers.contains("ignored@example.com"));
    }

    let all_dup_headers = unfolded_headers(&requests[2].body);
    assert_eq!(header_line(&all_dup_headers, "Bcc"), None);
}

#[tokio::test]
async fn deliver_encodes_raw_idn_bcc_header_as_punycode_addr_spec() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("Content-Type", "message/rfc822"))
        .respond_with(success_response())
        .expect(3)
        .mount(&server)
        .await;

    let raw_idn = Email::new()
        .from("steve.rogers@example.com")
        .to("tony@example.com")
        .header("Bcc", "agent@例え.jp")
        .subject("Raw IDN Bcc")
        .text_body("Hello");

    let trailing_space_raw_idn = Email::new()
        .from("steve.rogers@example.com")
        .to("tony@example.com")
        .header("Bcc", "agent@例え.jp ")
        .subject("Raw IDN Bcc with trailing space")
        .text_body("Hello");

    let dedup_raw_idn = Email::new()
        .from("steve.rogers@example.com")
        .to("tony@example.com")
        .header("bcc", "tony@Example.COM, agent@例え.jp")
        .subject("Deduplicated raw IDN Bcc")
        .text_body("Hello");

    mailer.deliver(&raw_idn).await.unwrap();
    mailer.deliver(&trailing_space_raw_idn).await.unwrap();
    mailer.deliver(&dedup_raw_idn).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    for request in &requests {
        let headers = unfolded_headers(&request.body);
        assert_eq!(
            header_line(&headers, "Bcc"),
            Some("Bcc: agent@xn--r8jz45g.jp"),
            "unexpected headers:\n{headers}"
        );
        assert!(
            !headers.contains("=?"),
            "addr-spec must not be RFC 2047 encoded:\n{headers}"
        );
    }
}

#[tokio::test]
async fn deliver_emits_custom_headers_in_deterministic_insertion_order() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony@example.com")
        .subject("Ordered headers")
        .text_body("Hello")
        .header("X-Z-First", "1")
        .header("X-A-Second", "2")
        .header("X-M-Third", "3");

    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("Content-Type", "message/rfc822"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let headers = unfolded_headers(&requests[0].body);
    let idx_z = headers.find("X-Z-First: 1\r\n").unwrap();
    let idx_a = headers.find("X-A-Second: 2\r\n").unwrap();
    let idx_m = headers.find("X-M-Third: 3\r\n").unwrap();
    assert!(
        idx_z < idx_a && idx_a < idx_m,
        "expected deterministic insertion order:\n{headers}"
    );
}

#[tokio::test]
async fn deliver_preserves_in_place_order_of_raw_recipient_header_overrides() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("ignored@example.com")
        .subject("In-place raw recipient override")
        .text_body("Hello")
        .header("X-First", "1")
        .header("To", "tony@example.com")
        .header("X-Last", "2");

    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("Content-Type", "message/rfc822"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let headers = unfolded_headers(&requests[0].body);
    let idx_first = headers.find("X-First: 1\r\n").unwrap();
    let idx_to = headers.find("To: tony@example.com\r\n").unwrap();
    let idx_last = headers.find("X-Last: 2\r\n").unwrap();
    assert!(
        idx_first < idx_to && idx_to < idx_last,
        "expected X-First, To, X-Last order in Gmail MIME:\n{headers}"
    );
}

#[tokio::test]
async fn deliver_preserves_in_place_order_of_non_ascii_raw_bcc_override() {
    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony@example.com")
        .subject("In-place non-ASCII raw Bcc")
        .text_body("Hello")
        .header("X-First", "1")
        .header("Bcc", "agent@例え.jp")
        .header("X-Last", "2");

    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("Content-Type", "message/rfc822"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let headers = unfolded_headers(&requests[0].body);
    let idx_first = headers.find("X-First: 1\r\n").unwrap();
    let idx_bcc = headers.find("Bcc: agent@xn--r8jz45g.jp\r\n").unwrap();
    let idx_last = headers.find("X-Last: 2\r\n").unwrap();
    assert!(
        idx_first < idx_bcc && idx_bcc < idx_last,
        "expected X-First < Punycode Bcc < X-Last order in Gmail MIME:\n{headers}"
    );
}

#[tokio::test]
async fn deliver_and_batch_reject_duplicate_headers_before_http() {
    use missive::{MailError, PreparedEmail};

    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let valid = Email::new()
        .from("steve.rogers@example.com")
        .to("tony@example.com")
        .subject("Valid")
        .text_body("Hello");
    let exact_dup = valid.clone().header("X-Tag", "1").header("X-Tag", "2");
    let case_dup = valid.clone().header("X-Tag", "1").header("x-tag", "2");
    let dup_raw_bcc = valid
        .clone()
        .header("Bcc", "a@example.com")
        .header("bcc", "b@example.com");

    for bad in [&exact_dup, &case_dup, &dup_raw_bcc] {
        let err = mailer
            .deliver(bad)
            .await
            .expect_err("duplicate headers must fail before HTTP");
        assert!(
            matches!(err, MailError::UnsupportedFeature(ref msg) if msg.contains("Gmail") && msg.contains("duplicate header")),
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

#[tokio::test]
async fn deliver_many_rejects_unparseable_non_ascii_raw_bcc_on_email_2_before_http() {
    use missive::{Attachment, MailError, PreparedEmail};

    let server = MockServer::start().await;
    let mailer = GmailMailer::new("test_access_token").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let valid = Email::new()
        .from("steve.rogers@example.com")
        .to("tony@example.com")
        .subject("Valid email 1")
        .text_body("Hello");

    let unparseable_non_ascii_bcc = valid.clone().header("Bcc", "not a mailbox ☃");
    let unrewritable_raw_cc = valid
        .clone()
        .header("Cc", "tony@example.com,\u{00a0}Bob <bob@example.com>");
    let invalid_inline_cid = valid.clone().attachment(
        Attachment::from_bytes("logo.png", vec![1, 2, 3])
            .inline()
            .content_id("bad cid"),
    );

    for bad in [
        &unparseable_non_ascii_bcc,
        &unrewritable_raw_cc,
        &invalid_inline_cid,
    ] {
        let err_batch = mailer
            .deliver_many(&[valid.clone(), bad.clone()])
            .await
            .expect_err("invalid batch email 2 must fail preflight before sending email 1");
        assert!(
            matches!(err_batch, MailError::BuildError(_)),
            "expected BuildError, got {err_batch:?}"
        );

        let prepared = vec![
            PreparedEmail::new(valid.clone()).unwrap(),
            PreparedEmail::new(bad.clone()).unwrap(),
        ];
        let err_prepared = mailer
            .deliver_many_prepared(&prepared)
            .await
            .expect_err("deliver_many_prepared must preflight email 2 before sending email 1");
        assert!(
            matches!(err_prepared, MailError::BuildError(_)),
            "expected BuildError, got {err_prepared:?}"
        );
    }
}
