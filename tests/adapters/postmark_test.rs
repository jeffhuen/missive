//! Postmark adapter tests.
//!
//! Ported from Swoosh's postmark_test.exs

use missive::providers::PostmarkMailer;
use missive::{Email, MailError, Mailer};
use serde_json::json;
use wiremock::matchers::{body_json, body_string_contains, header, method, path};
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
        "ErrorCode": 0,
        "Message": "OK",
        "MessageID": "b7bc2f4a-e38e-4336-af7d-e6c392c2f817",
        "SubmittedAt": "2010-11-26T12:01:05.1794748-05:00",
        "To": "tony.stark@example.com"
    }))
}

// ============================================================================
// Basic Delivery Tests
// ============================================================================

#[tokio::test]
async fn successful_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    // Postmark uses PascalCase for keys
    Mock::given(method("POST"))
        .and(path("/email"))
        .and(header("X-Postmark-Server-Token", "jarvis"))
        .and(header("Content-Type", "application/json"))
        .and(body_string_contains("\"Subject\":\"Hello, Avengers!\""))
        .and(body_string_contains("\"To\":\"tony.stark@example.com\""))
        .and(body_string_contains(
            "\"From\":\"steve.rogers@example.com\"",
        ))
        .and(body_string_contains("\"HtmlBody\":\"<h1>Hello</h1>\""))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
    let delivery = result.unwrap();
    assert_eq!(delivery.message_id, "b7bc2f4a-e38e-4336-af7d-e6c392c2f817");
}

#[tokio::test]
async fn text_only_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"Subject\":\"Hello, Avengers!\""))
        .and(body_string_contains("\"To\":\"tony.stark@example.com\""))
        .and(body_string_contains(
            "\"From\":\"steve.rogers@example.com\"",
        ))
        .and(body_string_contains("\"TextBody\":\"Hello\""))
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
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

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
        .and(path("/email"))
        .and(body_string_contains("\"Subject\":\"Hello, Avengers!\""))
        .and(body_string_contains("\"HtmlBody\":\"<h1>Hello</h1>\""))
        .and(body_string_contains("\"TextBody\":\"Hello\""))
        .and(body_string_contains(
            "\"ReplyTo\":\"iron.stark@example.com\"",
        ))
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
async fn deliver_with_tag_returns_ok() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option("tag", "top-secret");

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"Subject\":\"Hello!\""))
        .and(body_string_contains("\"Tag\":\"top-secret\""))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_track_opens_returns_ok() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option("track_opens", false);

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"Subject\":\"Hello!\""))
        .and(body_string_contains("\"TrackOpens\":false"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_track_links_returns_ok() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option("track_links", "HtmlAndText");

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"Subject\":\"Hello!\""))
        .and(body_string_contains("\"TrackLinks\":\"HtmlAndText\""))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_message_stream_returns_ok() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("avengers@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>")
        .text_body("Hello")
        .provider_option("message_stream", "test-stream-name");

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"Subject\":\"Hello, Avengers!\""))
        .and(body_string_contains(
            "\"MessageStream\":\"test-stream-name\"",
        ))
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
async fn deliver_with_422_response() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(422).set_body_json(json!({
            "ErrorCode": 400,
            "Message": "The provided authorization grant is invalid, expired, or revoked"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn deliver_with_500_response() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "ErrorCode": 500,
            "Message": "Internal error"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_err());
}

// ============================================================================
// Validation Tests
// ============================================================================

#[tokio::test]
async fn deliver_without_from_returns_error() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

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
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .subject("Hello!")
        .text_body("Hi");

    let result = mailer.deliver(&email).await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("to"));
}

// ============================================================================
// Template Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_template_id_returns_ok() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello!")
        .provider_option("template_id", 1234)
        .provider_option(
            "template_model",
            json!({
                "name": "Tony",
                "company": "Stark Industries"
            }),
        );

    Mock::given(method("POST"))
        .and(path("/email/withTemplate"))
        .and(body_string_contains("\"TemplateId\":1234"))
        .and(body_string_contains("\"TemplateModel\""))
        .and(body_string_contains("\"name\":\"Tony\""))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_template_alias_returns_ok() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello!")
        .provider_option("template_alias", "welcome-email")
        .provider_option(
            "template_model",
            json!({
                "name": "Tony"
            }),
        );

    Mock::given(method("POST"))
        .and(path("/email/withTemplate"))
        .and(body_string_contains("\"TemplateAlias\":\"welcome-email\""))
        .and(body_string_contains("\"TemplateModel\""))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

// ============================================================================
// Additional Provider Options Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_metadata_returns_ok() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .provider_option(
            "metadata",
            json!({
                "user_id": "123",
                "campaign": "welcome"
            }),
        );

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"Metadata\""))
        .and(body_string_contains("\"user_id\":\"123\""))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_inline_css_returns_ok() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello!")
        .html_body("<style>.test{color:red}</style><p class='test'>Hello</p>")
        .provider_option("inline_css", true);

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"InlineCss\":true"))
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
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hello")
        .header("X-Custom-Header", "CustomValue");

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"Headers\""))
        .and(body_string_contains("\"Name\":\"X-Custom-Header\""))
        .and(body_string_contains("\"Value\":\"CustomValue\""))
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
    let mailer = PostmarkMailer::new("jarvis");
    let result = mailer.deliver_many(&[]).await;
    assert!(result.is_ok());
    assert!(result.unwrap().is_empty());
}

#[tokio::test]
async fn deliver_many_with_regular_emails_returns_ok() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email1 = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello Tony!")
        .text_body("Hi Tony");

    let email2 = Email::new()
        .from("steve.rogers@example.com")
        .to("natasha.romanova@example.com")
        .subject("Hello Natasha!")
        .text_body("Hi Natasha");

    Mock::given(method("POST"))
        .and(path("/email/batch"))
        .and(header("X-Postmark-Server-Token", "jarvis"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "ErrorCode": 0,
                "Message": "OK",
                "MessageID": "msg-id-1",
                "SubmittedAt": "2010-11-26T12:01:05Z",
                "To": "tony.stark@example.com"
            },
            {
                "ErrorCode": 0,
                "Message": "OK",
                "MessageID": "msg-id-2",
                "SubmittedAt": "2010-11-26T12:01:05Z",
                "To": "natasha.romanova@example.com"
            }
        ])))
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

#[tokio::test]
async fn deliver_many_with_template_emails_returns_ok() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email1 = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello!")
        .provider_option("template_id", 1234)
        .provider_option("template_model", json!({"name": "Tony"}));

    let email2 = Email::new()
        .from("steve.rogers@example.com")
        .to("natasha.romanova@example.com")
        .subject("Hello!")
        .provider_option("template_id", 1234)
        .provider_option("template_model", json!({"name": "Natasha"}));

    Mock::given(method("POST"))
        .and(path("/email/batchWithTemplates"))
        .and(header("X-Postmark-Server-Token", "jarvis"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "ErrorCode": 0,
                "Message": "OK",
                "MessageID": "template-msg-1",
                "SubmittedAt": "2010-11-26T12:01:05Z",
                "To": "tony.stark@example.com"
            },
            {
                "ErrorCode": 0,
                "Message": "OK",
                "MessageID": "template-msg-2",
                "SubmittedAt": "2010-11-26T12:01:05Z",
                "To": "natasha.romanova@example.com"
            }
        ])))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver_many(&[email1, email2]).await;
    assert!(result.is_ok());
    let results = result.unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].message_id, "template-msg-1");
    assert_eq!(results[1].message_id, "template-msg-2");
}

#[tokio::test]
async fn deliver_with_200_nonzero_error_code_returns_error() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": 406,
            "Message": "Found inactive address: tony.stark@example.com.",
            "MessageID": "",
            "SubmittedAt": "",
            "To": "tony.stark@example.com"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver(&valid_email())
        .await
        .expect_err("non-zero Postmark ErrorCode on 200 OK must fail");
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(200));
    assert_eq!(err.provider_code(), Some("406"));
    let display = format!("{err}");
    let debug = format!("{err:?}");
    assert!(display.contains("[406]"), "display was: {display}");
    assert!(
        !display.contains("tony.stark@example.com"),
        "error message leaked recipient PII: {display}"
    );
    assert!(
        !debug.contains("tony.stark@example.com"),
        "error debug leaked recipient PII: {debug}"
    );
}

#[tokio::test]
async fn deliver_with_200_empty_message_id_returns_error() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": 0,
            "Message": "OK",
            "MessageID": "   ",
            "SubmittedAt": "2010-11-26T12:01:05Z",
            "To": "tony.stark@example.com"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver(&valid_email())
        .await
        .expect_err("empty Postmark MessageID on 200 OK must fail");
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(200));
}

#[tokio::test]
async fn deliver_many_with_partial_failure_returns_batch_failure() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email1 = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hi");

    let email2 = Email::new()
        .from("steve.rogers@example.com")
        .to("invalid@example.com")
        .subject("Hello!")
        .text_body("Hi");

    Mock::given(method("POST"))
        .and(path("/email/batch"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "ErrorCode": 0,
                "Message": "OK",
                "MessageID": "msg-id-1",
                "SubmittedAt": "2010-11-26T12:01:05Z",
                "To": "tony.stark@example.com"
            },
            {
                "ErrorCode": 406,
                "Message": "Inactive recipient: invalid@example.com.",
                "MessageID": "",
                "SubmittedAt": "",
                "To": "invalid@example.com"
            }
        ])))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[email1, email2])
        .await
        .expect_err("partial batch failure must return Err(BatchFailure)");
    assert_eq!(err.kind(), "batch_failure");
    assert_eq!(
        err.to_string(),
        "batch delivery failed (postmark): 1 of 2 messages failed"
    );

    match err {
        MailError::BatchFailure {
            provider,
            failed,
            total,
            results,
            ..
        } => {
            assert_eq!(provider, "postmark");
            assert_eq!(failed, 1);
            assert_eq!(total, 2);
            assert_eq!(results.len(), 2);

            let first = results[0].as_ref().expect("first message should succeed");
            assert_eq!(first.message_id, "msg-id-1");

            let second_err = results[1].as_ref().expect_err("second message should fail");
            assert_eq!(second_err.provider_status(), Some(200));
            let display = format!("{second_err}");
            let debug = format!("{second_err:?}");
            assert!(display.contains("[406]"), "display was: {display}");
            assert!(
                !display.contains("invalid@example.com"),
                "error message leaked recipient PII: {display}"
            );
            assert!(
                !debug.contains("invalid@example.com"),
                "error debug leaked recipient PII: {debug}"
            );
        }
        other => panic!("expected MailError::BatchFailure, got {other:?}"),
    }
}

#[tokio::test]
async fn deliver_many_with_all_failures_on_200_returns_batch_failure() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email1 = Email::new()
        .from("steve.rogers@example.com")
        .to("bad1@example.com")
        .subject("Hello!")
        .text_body("Hi");

    let email2 = Email::new()
        .from("steve.rogers@example.com")
        .to("bad2@example.com")
        .subject("Hello!")
        .text_body("Hi");

    Mock::given(method("POST"))
        .and(path("/email/batch"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "ErrorCode": 406,
                "Message": "Inactive recipient",
                "MessageID": "",
                "SubmittedAt": "",
                "To": "bad1@example.com"
            },
            {
                "ErrorCode": 0,
                "Message": "OK",
                "MessageID": "",
                "SubmittedAt": "",
                "To": "bad2@example.com"
            }
        ])))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[email1, email2])
        .await
        .expect_err("all-failure 200 OK batch must return BatchFailure");
    assert_eq!(err.kind(), "batch_failure");
    match err {
        MailError::BatchFailure {
            provider,
            failed,
            total,
            results,
            ..
        } => {
            assert_eq!(provider, "postmark");
            assert_eq!(failed, 2);
            assert_eq!(total, 2);
            assert!(results[0].is_err());
            assert!(results[1].is_err());
        }
        other => panic!("expected MailError::BatchFailure, got {other:?}"),
    }
}

#[tokio::test]
async fn deliver_many_with_length_mismatch_returns_provider_error() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email1 = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hi");

    let email2 = Email::new()
        .from("steve.rogers@example.com")
        .to("natasha.romanova@example.com")
        .subject("Hello!")
        .text_body("Hi");

    Mock::given(method("POST"))
        .and(path("/email/batch"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "ErrorCode": 0,
                "Message": "OK",
                "MessageID": "msg-id-1",
                "SubmittedAt": "2010-11-26T12:01:05Z",
                "To": "tony.stark@example.com"
            }
        ])))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[email1, email2])
        .await
        .expect_err("response length mismatch must return error");
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(200));
    assert!(err.to_string().contains("length mismatch"));
}

#[tokio::test]
async fn deliver_many_with_null_message_id_and_missing_error_code_preserves_sibling_success() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email1 = valid_email();
    let email2 = valid_email();
    let email3 = valid_email();

    Mock::given(method("POST"))
        .and(path("/email/batch"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "ErrorCode": 0,
                "Message": "OK",
                "MessageID": "msg-id-1",
                "SubmittedAt": "2010-11-26T12:01:05Z",
                "To": "tony.stark@example.com"
            },
            {
                "ErrorCode": 406,
                "Message": "Inactive recipient",
                "MessageID": null,
                "SubmittedAt": null,
                "To": "inactive@example.com"
            },
            {
                "Message": "OK",
                "MessageID": "msg-id-3",
                "SubmittedAt": "2010-11-26T12:01:05Z",
                "To": "missing-code@example.com"
            }
        ])))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[email1, email2, email3])
        .await
        .expect_err(
            "batch with null MessageID error and missing ErrorCode must return BatchFailure",
        );
    assert_eq!(err.kind(), "batch_failure");

    match err {
        MailError::BatchFailure {
            provider,
            failed,
            total,
            results,
            ..
        } => {
            assert_eq!(provider, "postmark");
            assert_eq!(failed, 2);
            assert_eq!(total, 3);
            assert_eq!(results.len(), 3);

            assert_eq!(
                results[0]
                    .as_ref()
                    .expect("item 0 should succeed")
                    .message_id,
                "msg-id-1"
            );

            let item1_err = results[1]
                .as_ref()
                .expect_err("item 1 with ErrorCode 406 and null MessageID must fail");
            assert_eq!(item1_err.provider_status(), Some(200));
            assert!(item1_err.to_string().contains("[406]"));

            let item2_err = results[2]
                .as_ref()
                .expect_err("item 2 with missing ErrorCode must NOT be accepted as success");
            assert_eq!(item2_err.provider_status(), Some(200));
            assert!(item2_err.to_string().contains("missing error code"));
        }
        other => panic!("expected MailError::BatchFailure, got {other:?}"),
    }
}

#[tokio::test]
async fn deliver_with_200_missing_error_code_returns_error() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Message": "OK",
            "MessageID": "b7bc2f4a-e38e-4336-af7d-e6c392c2f817",
            "SubmittedAt": "2010-11-26T12:01:05Z"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver(&valid_email())
        .await
        .expect_err("missing ErrorCode with non-empty MessageID must not be accepted as success");
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(200));
}

#[tokio::test]
async fn deliver_errors_do_not_leak_brace_local_part_email() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());
    let sensitive = "alex{team}@example.com";

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to(sensitive)
        .subject("Hello")
        .text_body("Hi");

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(422).set_body_json(json!({
            "ErrorCode": 406,
            "Message": format!("You tried to send to inactive recipient {sensitive}.")
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;

    let err_422 = mailer
        .deliver(&email)
        .await
        .expect_err("422 response must fail");
    assert!(format!("{err_422}").contains("[406]"));
    assert!(
        !format!("{err_422}").contains(sensitive),
        "422 Display leaked brace-local-part email: {err_422}"
    );
    assert!(
        !format!("{err_422:?}").contains(sensitive),
        "422 Debug leaked brace-local-part email: {err_422:?}"
    );

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": 406,
            "Message": format!("Found inactive address: {sensitive}."),
            "MessageID": null
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err_200 = mailer
        .deliver(&email)
        .await
        .expect_err("200 non-zero ErrorCode must fail");
    assert!(format!("{err_200}").contains("[406]"));
    assert!(
        !format!("{err_200}").contains(sensitive),
        "200 Display leaked brace-local-part email: {err_200}"
    );
    assert!(
        !format!("{err_200:?}").contains(sensitive),
        "200 Debug leaked brace-local-part email: {err_200:?}"
    );
}

#[tokio::test]
async fn deliver_with_malformed_200_json_does_not_leak_typed_field_email() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());
    let sensitive = "alex{team}@example.com";

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": sensitive,
            "MessageID": "b7bc2f4a-e38e-4336-af7d-e6c392c2f817"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver(&valid_email())
        .await
        .expect_err("malformed ErrorCode string on 200 OK must return error");
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(200));
    assert!(err.to_string().contains("invalid JSON response"));
    assert!(
        !format!("{err}").contains(sensitive),
        "Display leaked typed-field email: {err}"
    );
    assert!(
        !format!("{err:?}").contains(sensitive),
        "Debug leaked typed-field email: {err:?}"
    );

    Mock::given(method("POST"))
        .and(path("/email/batch"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "ErrorCode": sensitive,
                "MessageID": "msg-1"
            }
        ])))
        .expect(1)
        .mount(&server)
        .await;

    let batch_err = mailer
        .deliver_many(&[valid_email()])
        .await
        .expect_err("malformed batch ErrorCode string on 200 OK must return error");
    assert_eq!(batch_err.kind(), "provider_error");
    assert_eq!(batch_err.provider_status(), Some(200));
    assert!(batch_err.to_string().contains("invalid JSON response"));
    assert!(
        !format!("{batch_err}").contains(sensitive),
        "Batch Display leaked typed-field email: {batch_err}"
    );
    assert!(
        !format!("{batch_err:?}").contains(sensitive),
        "Batch Debug leaked typed-field email: {batch_err:?}"
    );
}

#[tokio::test]
async fn deliver_with_502_html_and_oversized_response_is_bounded_and_redacted() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());
    let sensitive = "secret-recipient@example.com";

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(
            ResponseTemplate::new(502)
                .set_body_string(format!("<html>Bad Gateway for {sensitive}</html>")),
        )
        .up_to_n_times(1)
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

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b'x'; 1024 * 1024 + 1]))
        .expect(1)
        .mount(&server)
        .await;

    let big_err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(big_err.provider_status(), Some(200));
    assert!(big_err.to_string().contains("exceeded size limit"));
}

// ============================================================================
// Provider Name Test
// ============================================================================

#[test]
fn provider_name_returns_postmark() {
    let mailer = PostmarkMailer::new("jarvis");
    assert_eq!(mailer.provider_name(), "postmark");
}

// ============================================================================
// Typed Provider Options Tests
// ============================================================================

#[tokio::test]
async fn deliver_and_batch_reject_mistyped_provider_options_before_http() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());
    let sensitive = "secret-option-pii@example.com";

    Mock::given(method("POST"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let cases = [
        ("message_stream", json!(123)),
        ("message_stream", json!(null)),
        ("tag", json!(123)),
        ("tag", json!(null)),
        ("track_opens", json!(sensitive)),
        ("track_opens", json!(null)),
        ("track_links", json!(true)),
        ("track_links", json!(null)),
        ("metadata", json!(sensitive)),
        ("metadata", json!(["bad"])),
        ("metadata", json!({"campaign": false})),
        ("metadata", json!({"campaign": null})),
        ("metadata", json!({"count": 42})),
        ("metadata", json!(null)),
        ("inline_css", json!(sensitive)),
        ("inline_css", json!(null)),
        ("template_id", json!(sensitive)),
        ("template_id", json!(null)),
        ("template_alias", json!(123)),
        ("template_alias", json!(null)),
        ("template_model", json!(sensitive)),
        ("template_model", json!(null)),
    ];

    for (key, bad_value) in cases {
        let email = valid_email().provider_option(key, bad_value.clone());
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

        let batch_err = mailer
            .deliver_many(&[valid_email(), email])
            .await
            .expect_err("mistyped provider option in batch must fail before HTTP");
        assert!(
            matches!(batch_err, MailError::BuildError(_)),
            "expected batch BuildError for `{key}`, got {batch_err:?}"
        );
        assert!(batch_err.to_string().contains(key));
    }
}

// ============================================================================
// Duplicate-Recipient Delivery Tests
// ============================================================================

#[tokio::test]
async fn deliver_deduplicates_recipients_with_to_cc_bcc_precedence() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to(("Tony Primary", "tony@Example.COM"))
        .to("tony@example.com")
        .to("Tony@example.com")
        .to("user@例え.jp")
        .cc("tony@EXAMPLE.com")
        .cc(("Bruce CC", "bruce@example.com"))
        .cc("bruce@Example.COM")
        .bcc("tony@example.com")
        .bcc("bruce@EXAMPLE.com")
        .bcc("user@xn--r8jz45g.jp")
        .bcc("natasha@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_json(json!({
            "From": "steve.rogers@example.com",
            "To": "\"Tony Primary\" <tony@example.com>, Tony@example.com, user@xn--r8jz45g.jp",
            "Cc": "\"Bruce CC\" <bruce@example.com>",
            "Bcc": "natasha@example.com",
            "Subject": "Hello, Avengers!",
            "TextBody": "Hello"
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();
}

#[tokio::test]
async fn deliver_many_deduplicates_recipients_and_omits_empty_cc_bcc() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email1 = Email::new()
        .from("steve.rogers@example.com")
        .to("tony@example.com")
        .cc("tony@Example.COM")
        .bcc("tony@EXAMPLE.com")
        .subject("Batch 1")
        .text_body("Hi 1");

    let email2 = Email::new()
        .from("steve.rogers@example.com")
        .to("user@例え.jp")
        .to("Alice@example.com")
        .cc("alice@example.com")
        .bcc("user@xn--r8jz45g.jp")
        .subject("Batch 2")
        .text_body("Hi 2");

    Mock::given(method("POST"))
        .and(path("/email/batch"))
        .and(body_json(json!([
            {
                "From": "steve.rogers@example.com",
                "To": "tony@example.com",
                "Subject": "Batch 1",
                "TextBody": "Hi 1"
            },
            {
                "From": "steve.rogers@example.com",
                "To": "user@xn--r8jz45g.jp, Alice@example.com",
                "Cc": "alice@example.com",
                "Subject": "Batch 2",
                "TextBody": "Hi 2"
            }
        ])))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "ErrorCode": 0,
                "Message": "OK",
                "MessageID": "msg-1",
                "SubmittedAt": "2010-11-26T12:01:05Z",
                "To": "tony@example.com"
            },
            {
                "ErrorCode": 0,
                "Message": "OK",
                "MessageID": "msg-2",
                "SubmittedAt": "2010-11-26T12:01:05Z",
                "To": "user@xn--r8jz45g.jp"
            }
        ])))
        .expect(1)
        .mount(&server)
        .await;

    let results = mailer.deliver_many(&[email1, email2]).await.unwrap();
    assert_eq!(results.len(), 2);
}

#[tokio::test]
async fn deliver_preserves_custom_header_order_and_duplicate_headers() {
    let server = MockServer::start().await;
    let mailer = PostmarkMailer::new("jarvis").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Multi-value headers")
        .text_body("Hello")
        .header("X-Z-First", "1")
        .header("X-Tag", "alpha")
        .header("X-Middle", "mid")
        .header("x-tag", "beta")
        .header("X-Tag", "gamma");

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let body: serde_json::Value = requests[0].body_json().unwrap();
    assert_eq!(
        body["Headers"],
        json!([
            {"Name": "X-Z-First", "Value": "1"},
            {"Name": "X-Tag", "Value": "alpha"},
            {"Name": "X-Middle", "Value": "mid"},
            {"Name": "x-tag", "Value": "beta"},
            {"Name": "X-Tag", "Value": "gamma"},
        ])
    );
}
