//! SocketLabs adapter tests.
//!
//! Ported from Swoosh's socket_labs_test.exs

use missive::providers::SocketLabsMailer;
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
        "ErrorCode": "Success",
        "MessageResults": [
            {
                "Index": 0,
                "ErrorCode": "Success",
                "AddressResult": [
                    {
                        "EmailAddress": "tony.stark@example.com",
                        "Accepted": true,
                        "ErrorCode": "Success"
                    }
                ]
            }
        ],
        "TransactionReceipt": "receipt-12345"
    }))
}

// ============================================================================
// Basic Delivery Tests
// ============================================================================

#[tokio::test]
async fn successful_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(header("Content-Type", "application/json"))
        .and(body_string_contains("\"serverId\":1234"))
        .and(header("Authorization", "Bearer some_key"))
        .and(body_string_contains("\"Subject\":\"Hello, Avengers!\""))
        .and(body_string_contains(
            "\"emailAddress\":\"tony.stark@example.com\"",
        ))
        .and(body_string_contains(
            "\"emailAddress\":\"steve.rogers@example.com\"",
        ))
        .and(body_string_contains("\"HtmlBody\":\"<h1>Hello</h1>\""))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
    let delivery = result.unwrap();
    assert_eq!(delivery.message_id, "receipt-12345");
}

#[tokio::test]
async fn text_only_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"Subject\":\"Hello, Avengers!\""))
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
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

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
        // Check for friendlyName in from
        .and(body_string_contains("\"friendlyName\":\"T Stark\""))
        // Check for CC
        .and(body_string_contains("\"CC\""))
        // Check for BCC
        .and(body_string_contains("\"BCC\""))
        // Check for ReplyTo
        .and(body_string_contains("\"ReplyTo\""))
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
async fn deliver_with_api_template_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to("avengers@example.com")
        .subject("Hello!")
        .provider_option("api_template", "12345");

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"ApiTemplate\":\"12345\""))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_message_id_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to("avengers@example.com")
        .subject("Hello!")
        .provider_option("message_id", "12345");

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"MessageId\":\"12345\""))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_mailing_id_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to("avengers@example.com")
        .subject("Hello!")
        .provider_option("mailing_id", "12345");

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"MailingId\":\"12345\""))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_charset_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to("avengers@example.com")
        .subject("Hello!")
        .provider_option("charset", "UTF-8");

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"Charset\":\"UTF-8\""))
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
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to("avengers@example.com")
        .subject("Hello!")
        .text_body("Hi")
        .header("Header1", "1234567890")
        .header("Header2", "12345");

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"CustomHeaders\""))
        .and(body_string_contains("\"Name\":\"Header1\""))
        .and(body_string_contains("\"Value\":\"1234567890\""))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_amp_body_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to("avengers@example.com")
        .subject("Hello!")
        .html_body("<html>Fallback</html>")
        .provider_option(
            "amp_body",
            "<html amp4email><body>Dynamic AMP content</body></html>",
        );

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"AmpBody\":\"<html amp4email>"))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn deliver_with_merge_data_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to("avengers@example.com")
        .subject("Hello!")
        .provider_option(
            "merge_data",
            json!({
                "PerMessage": [
                    {"per_message1": "value1", "per_message2": "value2"}
                ],
                "Global": {
                    "global1": "value1",
                    "global2": "value2"
                }
            }),
        );

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"MergeData\""))
        .and(body_string_contains("\"Global\""))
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
async fn deliver_with_error_response() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": "AuthenticationFailed",
            "MessageResults": [],
            "TransactionReceipt": null
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(200));
    assert_eq!(err.provider_code(), Some("AuthenticationFailed"));
    assert!(err.to_string().contains("AuthenticationFailed"));
}

#[tokio::test]
async fn deliver_with_500_response() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "ErrorCode": "InternalError",
            "MessageResults": [],
            "TransactionReceipt": null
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
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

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
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email = Email::new()
        .from("steve.rogers@example.com")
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
    let mailer = SocketLabsMailer::new("1234", "some_key");
    let result = mailer.deliver_many(&[]).await;
    assert!(result.is_ok());
    assert!(result.unwrap().is_empty());
}

#[tokio::test]
async fn deliver_many_with_multiple_emails_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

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
        .and(path("/email"))
        .and(body_string_contains("\"serverId\":1234"))
        // Check that both messages are in the request
        .and(body_string_contains("tony.stark@example.com"))
        .and(body_string_contains("natasha.romanova@example.com"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": "Success",
            "MessageResults": [
                {
                    "Index": 0,
                    "ErrorCode": "Success",
                    "AddressResult": [
                        {"EmailAddress": "tony.stark@example.com", "Accepted": true, "ErrorCode": "Success"}
                    ]
                },
                {
                    "Index": 1,
                    "ErrorCode": "Success",
                    "AddressResult": [
                        {"EmailAddress": "natasha.romanova@example.com", "Accepted": true, "ErrorCode": "Success"}
                    ]
                }
            ],
            "TransactionReceipt": "batch-receipt-123"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver_many(&[email1, email2]).await;
    assert!(result.is_ok());
    let results = result.unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].message_id, "batch-receipt-123-0");
    assert_eq!(results[1].message_id, "batch-receipt-123-1");
}

#[tokio::test]
async fn deliver_many_with_omitted_message_results_on_success_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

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
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": "Success",
            "MessageResults": [],
            "TransactionReceipt": "batch-receipt-456"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let results = mailer
        .deliver_many(&[email1, email2])
        .await
        .expect("Success with transaction receipt and empty MessageResults should succeed");
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].message_id, "batch-receipt-456-0");
    assert_eq!(results[1].message_id, "batch-receipt-456-1");
}

#[tokio::test]
async fn deliver_many_with_warning_partial_failure_returns_batch_failure() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email1 = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello Tony!")
        .text_body("Hi Tony");

    let email2 = Email::new()
        .from("steve.rogers@example.com")
        .to("bad@example.com")
        .subject("Hello Bad!")
        .text_body("Hi Bad");

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": "Warning",
            "MessageResults": [
                {
                    "Index": 1,
                    "ErrorCode": "InvalidRecipients",
                    "AddressResult": [
                        {
                            "EmailAddress": "bad@example.com",
                            "Accepted": false,
                            "ErrorCode": "InvalidAddress"
                        }
                    ]
                },
                {
                    "Index": 0,
                    "ErrorCode": "Success",
                    "AddressResult": [
                        {
                            "EmailAddress": "tony.stark@example.com",
                            "Accepted": true,
                            "ErrorCode": "Success"
                        }
                    ]
                }
            ],
            "TransactionReceipt": "batch-receipt-123"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[email1, email2])
        .await
        .expect_err("Warning partial batch failure must return BatchFailure");
    assert_eq!(err.kind(), "batch_failure");
    assert_eq!(
        err.to_string(),
        "batch delivery failed (socketlabs): 1 of 2 messages failed"
    );
    let debug_repr = format!("{err:?}");
    assert!(
        !debug_repr.contains("bad@example.com"),
        "BatchFailure debug leaked failed recipient PII: {debug_repr}"
    );
    assert!(
        !debug_repr.contains("tony.stark@example.com"),
        "BatchFailure debug leaked recipient PII: {debug_repr}"
    );

    match err {
        MailError::BatchFailure {
            provider,
            failed,
            total,
            results,
            ..
        } => {
            assert_eq!(provider, "socketlabs");
            assert_eq!(failed, 1);
            assert_eq!(total, 2);
            assert_eq!(results.len(), 2);

            let first = results[0].as_ref().expect("index 0 should succeed");
            assert_eq!(first.message_id, "batch-receipt-123-0");

            let second_err = results[1].as_ref().expect_err("index 1 should fail");
            assert_eq!(second_err.provider_status(), Some(200));
            let display = second_err.to_string();
            assert!(
                display.contains("InvalidRecipients"),
                "display was: {display}"
            );
            assert!(display.contains("InvalidAddress"), "display was: {display}");
            assert!(
                !display.contains("bad@example.com"),
                "error display leaked recipient PII: {display}"
            );
        }
        other => panic!("expected MailError::BatchFailure, got {other:?}"),
    }
}

#[tokio::test]
async fn deliver_many_with_success_root_and_failed_address_results_returns_batch_failure() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email1 = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello 1")
        .text_body("Hi 1");

    let email2 = Email::new()
        .from("steve.rogers@example.com")
        .to("secret@example.com")
        .subject("Hello 2")
        .text_body("Hi 2");

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": "Success",
            "MessageResults": [
                {
                    "Index": 0,
                    "ErrorCode": "Success",
                    "AddressResults": [
                        {
                            "EmailAddress": "tony.stark@example.com",
                            "Accepted": true,
                            "ErrorCode": "Success"
                        }
                    ]
                },
                {
                    "Index": 1,
                    "ErrorCode": "Success",
                    "AddressResults": [
                        {
                            "EmailAddress": "secret@example.com",
                            "Accepted": false,
                            "ErrorCode": "InvalidAddress"
                        }
                    ]
                }
            ],
            "TransactionReceipt": "batch-receipt-789"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[email1, email2])
        .await
        .expect_err("failed AddressResults under Success root must return BatchFailure");
    assert_eq!(err.kind(), "batch_failure");
    match err {
        MailError::BatchFailure {
            failed,
            total,
            results,
            ..
        } => {
            assert_eq!(failed, 1);
            assert_eq!(total, 2);
            assert_eq!(
                results[0].as_ref().expect("index 0 succeeded").message_id,
                "batch-receipt-789-0"
            );
            let second_err = results[1]
                .as_ref()
                .expect_err("index 1 should fail on rejected AddressResults");
            let display = second_err.to_string();
            assert!(display.contains("InvalidAddress"), "display was: {display}");
            assert!(
                !display.contains("secret@example.com"),
                "error display leaked recipient PII: {display}"
            );
        }
        other => panic!("expected MailError::BatchFailure, got {other:?}"),
    }
}

#[tokio::test]
async fn deliver_many_with_all_failures_returns_batch_failure() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email1 = Email::new()
        .from("steve.rogers@example.com")
        .to("bad1@example.com")
        .subject("Hello 1")
        .text_body("Hi 1");

    let email2 = Email::new()
        .from("steve.rogers@example.com")
        .to("bad2@example.com")
        .subject("Hello 2")
        .text_body("Hi 2");

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": "Warning",
            "MessageResults": [
                {
                    "Index": 0,
                    "ErrorCode": "InvalidRecipients"
                },
                {
                    "Index": 1,
                    "ErrorCode": "EmptySubject"
                }
            ],
            "TransactionReceipt": null
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[email1, email2])
        .await
        .expect_err("all-failure batch with MessageResults must return BatchFailure");
    assert_eq!(err.kind(), "batch_failure");
    match err {
        MailError::BatchFailure {
            provider,
            failed,
            total,
            results,
            ..
        } => {
            assert_eq!(provider, "socketlabs");
            assert_eq!(failed, 2);
            assert_eq!(total, 2);
            assert!(results[0].is_err());
            assert!(results[1].is_err());
        }
        other => panic!("expected MailError::BatchFailure, got {other:?}"),
    }
}

#[tokio::test]
async fn deliver_many_with_top_level_failure_and_empty_results_returns_provider_error() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email1 = valid_email();
    let email2 = valid_email();

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": "AuthenticationFailed",
            "MessageResults": [],
            "TransactionReceipt": null
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[email1, email2])
        .await
        .expect_err("top-level batch error must return ProviderError");
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(200));
    assert!(err.to_string().contains("AuthenticationFailed"));
}

#[tokio::test]
async fn deliver_many_with_duplicate_index_returns_provider_error() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email1 = valid_email();
    let email2 = valid_email();

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": "Success",
            "MessageResults": [
                {"Index": 0, "ErrorCode": "Success"},
                {"Index": 0, "ErrorCode": "Success"}
            ],
            "TransactionReceipt": "batch-receipt-dup"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[email1, email2])
        .await
        .expect_err("duplicate MessageResults index must return ProviderError");
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(200));
    assert!(err.to_string().contains("duplicate"));
}

#[tokio::test]
async fn deliver_many_with_out_of_bounds_index_returns_provider_error() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email1 = valid_email();
    let email2 = valid_email();

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": "Warning",
            "MessageResults": [
                {"Index": 0, "ErrorCode": "Success"},
                {"Index": 5, "ErrorCode": "InvalidRecipients"}
            ],
            "TransactionReceipt": "batch-receipt-oob"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[email1, email2])
        .await
        .expect_err("out-of-bounds MessageResults index must return ProviderError");
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(200));
    assert!(err.to_string().contains("invalid message result index"));
}

#[tokio::test]
async fn deliver_many_with_http_400_camel_case_warning_returns_batch_failure() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email1 = Email::new()
        .from("steve.rogers@example.com")
        .to("tony.stark@example.com")
        .subject("Hello 1")
        .text_body("Hi 1");

    let email2 = Email::new()
        .from("steve.rogers@example.com")
        .to("bad@example.com")
        .subject("Hello 2")
        .text_body("Hi 2");

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errorCode": "Warning",
            "messageResults": [
                {
                    "index": 1,
                    "errorCode": "InvalidRecipients",
                    "addressResults": [
                        {
                            "emailAddress": "bad@example.com",
                            "accepted": false,
                            "errorCode": "InvalidAddress"
                        }
                    ]
                },
                {
                    "index": 0,
                    "errorCode": "Success",
                    "addressResults": [
                        {
                            "emailAddress": "tony.stark@example.com",
                            "accepted": true,
                            "errorCode": "Success"
                        }
                    ]
                }
            ],
            "transactionReceipt": "camel-receipt-400"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[email1, email2])
        .await
        .expect_err("HTTP 400 Warning with camelCase messageResults must return BatchFailure");
    assert_eq!(err.kind(), "batch_failure");
    let display_top = format!("{err}");
    let debug_top = format!("{err:?}");
    assert!(!display_top.contains("bad@example.com"));
    assert!(!debug_top.contains("bad@example.com"));

    match err {
        MailError::BatchFailure {
            provider,
            failed,
            total,
            results,
            ..
        } => {
            assert_eq!(provider, "socketlabs");
            assert_eq!(failed, 1);
            assert_eq!(total, 2);
            assert_eq!(results.len(), 2);

            let first = results[0].as_ref().expect("index 0 should succeed");
            assert_eq!(first.message_id, "camel-receipt-400-0");

            let second_err = results[1].as_ref().expect_err("index 1 should fail");
            assert_eq!(second_err.provider_status(), Some(400));
            let display = second_err.to_string();
            assert!(display.contains("InvalidRecipients"), "display: {display}");
            assert!(display.contains("InvalidAddress"), "display: {display}");
        }
        other => panic!("expected MailError::BatchFailure, got {other:?}"),
    }
}

#[tokio::test]
async fn deliver_many_with_http_400_request_failure_without_results_returns_provider_error() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errorCode": "EmptyToAddress",
            "messageResults": [],
            "transactionReceipt": null
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[valid_email(), valid_email()])
        .await
        .expect_err("HTTP 400 without messageResults must return ProviderError");
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(400));
    assert!(err.to_string().contains("EmptyToAddress"));
}

#[tokio::test]
async fn deliver_with_null_and_absent_transaction_receipt_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": "Success",
            "MessageResults": [],
            "TransactionReceipt": null
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;

    let delivery = mailer
        .deliver(&valid_email())
        .await
        .expect("Success with null TransactionReceipt must succeed");
    assert_eq!(delivery.message_id, "");

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "errorCode": "Success",
            "messageResults": []
        })))
        .expect(1)
        .mount(&server)
        .await;

    let delivery = mailer
        .deliver(&valid_email())
        .await
        .expect("Success with absent transactionReceipt must succeed");
    assert_eq!(delivery.message_id, "");
}

#[tokio::test]
async fn deliver_many_with_null_transaction_receipt_preserves_successes() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": "Success",
            "MessageResults": [],
            "TransactionReceipt": null
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;

    let all_ok = mailer
        .deliver_many(&[valid_email(), valid_email()])
        .await
        .expect("Success batch with null TransactionReceipt must succeed");
    assert_eq!(all_ok.len(), 2);
    assert_eq!(all_ok[0].message_id, "");
    assert_eq!(all_ok[1].message_id, "");

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errorCode": "Warning",
            "messageResults": [
                {
                    "index": 0,
                    "errorCode": "Success"
                },
                {
                    "index": 1,
                    "errorCode": "InvalidRecipients"
                }
            ],
            "transactionReceipt": null
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[valid_email(), valid_email()])
        .await
        .expect_err("mixed batch with null transactionReceipt must return BatchFailure");
    assert_eq!(err.kind(), "batch_failure");
    match err {
        MailError::BatchFailure {
            failed,
            total,
            results,
            ..
        } => {
            assert_eq!(failed, 1);
            assert_eq!(total, 2);
            let ok = results[0]
                .as_ref()
                .expect("confirmed success without receipt must be preserved");
            assert_eq!(ok.message_id, "");
            assert_eq!(
                results[1]
                    .as_ref()
                    .expect_err("second failed")
                    .provider_status(),
                Some(400)
            );
        }
        other => panic!("expected MailError::BatchFailure, got {other:?}"),
    }
}

#[tokio::test]
async fn deliver_errors_do_not_leak_brace_local_part_email() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());
    let sensitive = "alex{team}@example.com";

    let email_with_braces = Email::new()
        .from("steve.rogers@example.com")
        .to(sensitive)
        .subject("Hello")
        .text_body("Hi");

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "errorCode": "Warning",
            "messageResults": [
                {
                    "index": 0,
                    "errorCode": format!("Rejected {sensitive}"),
                    "addressResults": [
                        {
                            "emailAddress": sensitive,
                            "accepted": false,
                            "errorCode": format!("Invalid address {sensitive}")
                        }
                    ]
                }
            ],
            "transactionReceipt": null
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver(&email_with_braces)
        .await
        .expect_err("400 error must fail");
    let display = format!("{err}");
    let debug = format!("{err:?}");
    assert!(
        !display.contains(sensitive),
        "Display leaked brace-local-part email: {display}"
    );
    assert!(
        !debug.contains(sensitive),
        "Debug leaked brace-local-part email: {debug}"
    );
}

#[tokio::test]
async fn deliver_with_malformed_200_json_does_not_leak_typed_field_email() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());
    let sensitive = "alex{team}@example.com";

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": "Success",
            "MessageResults": [
                {
                    "Index": sensitive,
                    "ErrorCode": "Success"
                }
            ],
            "TransactionReceipt": "receipt-123"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver(&valid_email())
        .await
        .expect_err("malformed typed Index string on 200 OK must return error");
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
}

#[tokio::test]
async fn deliver_with_502_html_and_oversized_response_is_bounded_and_redacted() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());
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

#[tokio::test]
async fn deliver_never_leaks_credential_shaped_error_code() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());
    let credential = "re_live_secret_token_1234567890";

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "ErrorCode": credential,
            "MessageResults": [
                {
                    "Index": 0,
                    "ErrorCode": credential,
                    "AddressResults": [
                        {
                            "EmailAddress": "tony.stark@example.com",
                            "Accepted": false,
                            "ErrorCode": credential
                        }
                    ]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(400));
    assert_eq!(err.provider_code(), None);
    assert!(!format!("{err}").contains(credential));
    assert!(!format!("{err:?}").contains(credential));
}

// ============================================================================
// Provider Name Test
// ============================================================================

#[test]
fn provider_name_returns_socketlabs() {
    let mailer = SocketLabsMailer::new("1234", "some_key");
    assert_eq!(mailer.provider_name(), "socketlabs");
}

// ============================================================================
// Typed Provider Options Tests
// ============================================================================

#[tokio::test]
async fn deliver_and_batch_reject_mistyped_provider_options_before_http() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());
    let sensitive = "secret-option-pii@example.com";

    Mock::given(method("POST"))
        .and(path("/email"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let cases = [
        ("api_template", json!(12345)),
        ("api_template", json!(null)),
        ("message_id", json!(12345)),
        ("message_id", json!(null)),
        ("mailing_id", json!(true)),
        ("mailing_id", json!(null)),
        ("charset", json!(8)),
        ("charset", json!(null)),
        ("amp_body", json!(["bad"])),
        ("amp_body", json!(null)),
        ("merge_data", json!(sensitive)),
        ("merge_data", json!(["bad"])),
        ("merge_data", json!({"PerMessage": [false]})),
        ("merge_data", json!({"PerMessage": [[false]]})),
        (
            "merge_data",
            json!({"PerMessage": [[{"Field": "k", "Value": 123}]]}),
        ),
        ("merge_data", json!({"Global": [false]})),
        ("merge_data", json!({"Global": false})),
        ("merge_data", json!({"UnknownKey": {}})),
        ("merge_data", json!(null)),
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
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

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
            "serverId": 1234,
            "Messages": [
                {
                    "From": {"emailAddress": "steve.rogers@example.com"},
                    "To": [
                        {"emailAddress": "tony@example.com", "friendlyName": "Tony Primary"},
                        {"emailAddress": "Tony@example.com"},
                        {"emailAddress": "user@xn--r8jz45g.jp"}
                    ],
                    "CC": [
                        {"emailAddress": "bruce@example.com", "friendlyName": "Bruce CC"}
                    ],
                    "BCC": [
                        {"emailAddress": "natasha@example.com"}
                    ],
                    "Subject": "Hello, Avengers!",
                    "TextBody": "Hello"
                }
            ]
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
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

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
        .and(path("/email"))
        .and(body_json(json!({
            "serverId": 1234,
            "Messages": [
                {
                    "From": {"emailAddress": "steve.rogers@example.com"},
                    "To": [{"emailAddress": "tony@example.com"}],
                    "Subject": "Batch 1",
                    "TextBody": "Hi 1"
                },
                {
                    "From": {"emailAddress": "steve.rogers@example.com"},
                    "To": [
                        {"emailAddress": "user@xn--r8jz45g.jp"},
                        {"emailAddress": "Alice@example.com"}
                    ],
                    "CC": [{"emailAddress": "alice@example.com"}],
                    "Subject": "Batch 2",
                    "TextBody": "Hi 2"
                }
            ]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ErrorCode": "Success",
            "MessageResults": [
                {"Index": 0, "ErrorCode": "Success"},
                {"Index": 1, "ErrorCode": "Success"}
            ],
            "TransactionReceipt": "batch-dedup-123"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let results = mailer.deliver_many(&[email1, email2]).await.unwrap();
    assert_eq!(results.len(), 2);
}

#[tokio::test]
async fn deliver_with_api_v1_merge_data_field_value_arrays_returns_ok() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email = valid_email().provider_option(
        "merge_data",
        json!({
            "PerMessage": [[{"Field": "name", "Value": "Tony"}]],
            "Global": [{"Field": "company", "Value": "Stark"}]
        }),
    );

    Mock::given(method("POST"))
        .and(path("/email"))
        .and(body_string_contains("\"Field\":\"name\""))
        .and(body_string_contains("\"Field\":\"company\""))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();
}

#[tokio::test]
async fn deliver_preserves_custom_header_order_and_duplicate_headers() {
    let server = MockServer::start().await;
    let mailer = SocketLabsMailer::new("1234", "some_key").base_url(server.uri());

    let email = Email::new()
        .from(("T Stark", "tony.stark@example.com"))
        .to("avengers@example.com")
        .subject("Multi-value headers")
        .text_body("Hi")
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
        body["Messages"][0]["CustomHeaders"],
        json!([
            {"Name": "X-Z-First", "Value": "1"},
            {"Name": "X-Tag", "Value": "alpha"},
            {"Name": "X-Middle", "Value": "mid"},
            {"Name": "x-tag", "Value": "beta"},
            {"Name": "X-Tag", "Value": "gamma"},
        ])
    );
}
