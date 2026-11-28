//! Mailjet adapter tests.
//!
//! Ported from Swoosh's mailjet_test.exs

use base64::Engine;
use missive::providers::MailjetMailer;
use missive::{Email, MailError, Mailer};
use serde_json::json;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

// ============================================================================
// Helper Functions
// ============================================================================

fn valid_email() -> Email {
    Email::new()
        .from("sender@example.com")
        .to("receiver@example.com")
        .subject("Hello, world!")
}

fn success_response() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "Messages": [
            {
                "Status": "success",
                "CustomID": "",
                "To": [
                    {
                        "Email": "receiver@example.com",
                        "MessageUUID": "12345-12345-12345",
                        "MessageID": 123456789,
                        "MessageHref": "https://api.mailjet.com/v3/REST/message/123456789"
                    }
                ],
                "Cc": [],
                "Bcc": []
            }
        ]
    }))
}

// ============================================================================
// Basic Delivery Tests
// ============================================================================

#[tokio::test]
async fn successful_delivery_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email = valid_email().html_body("<h1>Hello</h1>").text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/send"))
        .and(header("Content-Type", "application/json"))
        .and(body_json(json!({
            "Messages": [
                {
                    "From": {"Email": "sender@example.com", "Name": ""},
                    "To": [{"Email": "receiver@example.com", "Name": ""}],
                    "Subject": "Hello, world!",
                    "TextPart": "Hello",
                    "HTMLPart": "<h1>Hello</h1>"
                }
            ]
        })))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
    let delivery = result.unwrap();
    assert_eq!(delivery.message_id, "123456789");
}

#[tokio::test]
async fn sends_valid_auth_header() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    // Base64 of "public_key:private_key"
    let expected_auth = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode("public_key:private_key")
    );

    Mock::given(method("POST"))
        .and(path("/send"))
        .and(header("Authorization", expected_auth.as_str()))
        .respond_with(success_response())
        .expect(1)
        .mount(&server)
        .await;

    let _ = mailer.deliver(&valid_email().text_body("Hello")).await;
}

// ============================================================================
// Provider Options Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_template_id_and_variables_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email = valid_email()
        .provider_option("template_id", 123)
        .provider_option("template_error_deliver", true)
        .provider_option("template_error_reporting", "developer@example.com")
        .provider_option(
            "variables",
            json!({
                "firstname": "Pan",
                "lastname": "Michal"
            }),
        );

    Mock::given(method("POST"))
        .and(path("/send"))
        .and(body_json(json!({
            "Messages": [
                {
                    "From": {"Email": "sender@example.com", "Name": ""},
                    "To": [{"Email": "receiver@example.com", "Name": ""}],
                    "Subject": "Hello, world!",
                    "TemplateID": 123,
                    "TemplateLanguage": true,
                    "TemplateErrorDeliver": true,
                    "TemplateErrorReporting": {"Email": "developer@example.com", "Name": ""},
                    "Variables": {"firstname": "Pan", "lastname": "Michal"}
                }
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
async fn deliver_with_custom_id_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email = valid_email()
        .text_body("Hello")
        .html_body("<h1>Hello</h1>")
        .provider_option("custom_id", "my-great-custom-id");

    Mock::given(method("POST"))
        .and(path("/send"))
        .and(body_json(json!({
            "Messages": [
                {
                    "From": {"Email": "sender@example.com", "Name": ""},
                    "To": [{"Email": "receiver@example.com", "Name": ""}],
                    "Subject": "Hello, world!",
                    "TextPart": "Hello",
                    "HTMLPart": "<h1>Hello</h1>",
                    "CustomID": "my-great-custom-id"
                }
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
async fn deliver_with_binary_event_payload_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email = valid_email()
        .text_body("Hello")
        .provider_option("event_payload", "Eticket,1234,row,15,seat,B");

    Mock::given(method("POST"))
        .and(path("/send"))
        .and(body_json(json!({
            "Messages": [
                {
                    "From": {"Email": "sender@example.com", "Name": ""},
                    "To": [{"Email": "receiver@example.com", "Name": ""}],
                    "Subject": "Hello, world!",
                    "TextPart": "Hello",
                    "EventPayload": "Eticket,1234,row,15,seat,B"
                }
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
async fn deliver_with_tracking_options_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email = valid_email()
        .text_body("Hello")
        .provider_option("track_opens", false)
        .provider_option("track_clicks", false)
        .provider_option("url_tags", "utm_source=transactional&utm_medium=email");

    Mock::given(method("POST"))
        .and(path("/send"))
        .and(body_json(json!({
            "Messages": [
                {
                    "From": {"Email": "sender@example.com", "Name": ""},
                    "To": [{"Email": "receiver@example.com", "Name": ""}],
                    "Subject": "Hello, world!",
                    "TextPart": "Hello",
                    "TrackOpens": false,
                    "TrackClicks": false,
                    "URLTags": "utm_source=transactional&utm_medium=email"
                }
            ]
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
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "Messages": [
                {
                    "Status": "error",
                    "Errors": [
                        {
                            "ErrorIdentifier": "error id",
                            "ErrorCode": "mj-0004",
                            "StatusCode": 400,
                            "ErrorMessage": "Type mismatch. Expected type \"array of emails\".",
                            "ErrorRelatedTo": ["HTMLPart", "TemplateID"]
                        }
                    ]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email().text_body("Hello")).await;
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert_eq!(err.provider_status(), Some(400));
    assert_eq!(err.provider_code(), Some("mj-0004"));
    assert!(err.to_string().contains("mj-0004"));
}

#[tokio::test]
async fn deliver_with_global_400_error() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "ErrorIdentifier": "error id",
            "ErrorCode": "mj-0002",
            "StatusCode": 400,
            "ErrorMessage": "Malformed JSON, please review the syntax and properties types.",
            "Messages": []
        })))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email().text_body("Hello")).await;
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert_eq!(err.provider_status(), Some(400));
    assert_eq!(err.provider_code(), Some("mj-0002"));
    assert!(err.to_string().contains("mj-0002"));
}

// ============================================================================
// Validation Tests
// ============================================================================

#[tokio::test]
async fn deliver_without_from_returns_error() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email = Email::new()
        .to("receiver@example.com")
        .subject("Hello!")
        .text_body("Hi");

    let result = mailer.deliver(&email).await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("from"));
}

#[tokio::test]
async fn deliver_without_to_returns_error() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email = Email::new()
        .from("sender@example.com")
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
    let mailer = MailjetMailer::new("public_key", "private_key");
    let result = mailer.deliver_many(&[]).await;
    assert!(result.is_ok());
    assert!(result.unwrap().is_empty());
}

#[tokio::test]
async fn deliver_many_with_two_emails_returns_ok() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email1 = Email::new()
        .from("sender@example.com")
        .to("receiver1@example.com")
        .subject("Hello 1");

    let email2 = Email::new()
        .from("sender@example.com")
        .to("receiver2@example.com")
        .subject("Hello 2")
        .provider_option("template_id", 123)
        .provider_option("template_error_deliver", true)
        .provider_option("template_error_reporting", "developer@example.com")
        .provider_option(
            "variables",
            json!({
                "firstname": "Pan",
                "lastname": "Michal"
            }),
        );

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Messages": [
                {
                    "Status": "success",
                    "To": [{"MessageID": 123456789}]
                },
                {
                    "Status": "success",
                    "To": [{"MessageID": 23456789}]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver_many(&[email1, email2]).await;
    assert!(result.is_ok());
    let results = result.unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].message_id, "123456789");
    assert_eq!(results[1].message_id, "23456789");
}

#[tokio::test]
async fn deliver_many_with_partial_failure_returns_batch_failure() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email1 = Email::new()
        .from("sender@example.com")
        .to("receiver1@example.com")
        .subject("Hello 1")
        .text_body("Hi 1");

    let email2 = Email::new()
        .from("sender@example.com")
        .to("bad@example.com")
        .subject("Hello 2")
        .text_body("Hi 2");

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Messages": [
                {
                    "Status": "success",
                    "To": [{"MessageID": 123456789}]
                },
                {
                    "Status": "error",
                    "Errors": [
                        {
                            "ErrorCode": "mj-0013",
                            "ErrorMessage": "\"bad@example.com\" is an invalid email address."
                        }
                    ]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[email1, email2])
        .await
        .expect_err("partial batch failure must return BatchFailure");
    assert_eq!(err.kind(), "batch_failure");
    assert_eq!(
        err.to_string(),
        "batch delivery failed (mailjet): 1 of 2 messages failed"
    );

    match err {
        MailError::BatchFailure {
            provider,
            failed,
            total,
            results,
            ..
        } => {
            assert_eq!(provider, "mailjet");
            assert_eq!(failed, 1);
            assert_eq!(total, 2);
            assert_eq!(results.len(), 2);

            let first = results[0].as_ref().expect("first message should succeed");
            assert_eq!(first.message_id, "123456789");

            let second_err = results[1]
                .as_ref()
                .expect_err("second message should fail without fabricating a UUID");
            assert_eq!(second_err.provider_status(), Some(200));
            let display = format!("{second_err}");
            let debug = format!("{second_err:?}");
            assert!(display.contains("mj-0013"), "display was: {display}");
            assert!(
                !display.contains("bad@example.com"),
                "error message leaked recipient PII: {display}"
            );
            assert!(
                !debug.contains("bad@example.com"),
                "error debug leaked recipient PII: {debug}"
            );
        }
        other => panic!("expected MailError::BatchFailure, got {other:?}"),
    }
}

#[tokio::test]
async fn deliver_many_with_all_failures_on_200_returns_batch_failure() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email1 = Email::new()
        .from("sender@example.com")
        .to("bad1@example.com")
        .subject("Hello 1");

    let email2 = Email::new()
        .from("sender@example.com")
        .to("bad2@example.com")
        .subject("Hello 2");

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Messages": [
                {
                    "Status": "error",
                    "Errors": [
                        {
                            "ErrorCode": "mj-0013",
                            "ErrorMessage": "Recipient rejected"
                        }
                    ]
                },
                {
                    "Status": "error",
                    "Errors": [
                        {
                            "ErrorCode": "mj-0014",
                            "ErrorMessage": "Sender blocked"
                        }
                    ]
                }
            ]
        })))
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
            assert_eq!(provider, "mailjet");
            assert_eq!(failed, 2);
            assert_eq!(total, 2);
            assert!(results[0].is_err());
            assert!(results[1].is_err());
        }
        other => panic!("expected MailError::BatchFailure, got {other:?}"),
    }
}

#[tokio::test]
async fn deliver_many_with_missing_message_id_returns_batch_failure() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email1 = Email::new()
        .from("sender@example.com")
        .to("receiver1@example.com")
        .subject("Hello 1");

    let email2 = Email::new()
        .from("sender@example.com")
        .to("receiver2@example.com")
        .subject("Hello 2");

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Messages": [
                {
                    "Status": "success",
                    "To": [{"MessageID": 123456789}]
                },
                {
                    "Status": "success",
                    "To": [{}]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[email1, email2])
        .await
        .expect_err("missing MessageID must fail instead of fabricating a UUID");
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
                results[0].as_ref().expect("first succeeded").message_id,
                "123456789"
            );
            let second_err = results[1]
                .as_ref()
                .expect_err("second must fail on missing MessageID");
            assert_eq!(second_err.provider_status(), Some(200));
            assert!(second_err.to_string().contains("MessageID"));
        }
        other => panic!("expected MailError::BatchFailure, got {other:?}"),
    }
}

#[tokio::test]
async fn deliver_many_with_length_mismatch_returns_provider_error() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email1 = Email::new()
        .from("sender@example.com")
        .to("receiver1@example.com")
        .subject("Hello 1");

    let email2 = Email::new()
        .from("sender@example.com")
        .to("receiver2@example.com")
        .subject("Hello 2");

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Messages": [
                {
                    "Status": "success",
                    "To": [{"MessageID": 123456789}]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[email1, email2])
        .await
        .expect_err("batch response length mismatch must fail");
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(200));
    assert!(err.to_string().contains("length mismatch"));
}

#[tokio::test]
async fn deliver_with_missing_message_id_returns_error() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Messages": [
                {
                    "Status": "success",
                    "To": [{}]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver(&valid_email().text_body("Hello"))
        .await
        .expect_err("missing MessageID must return error instead of fabricating UUID");
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(200));
    assert!(err.to_string().contains("MessageID"));
}

#[tokio::test]
async fn deliver_with_empty_messages_returns_error() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Messages": []
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver(&valid_email().text_body("Hello"))
        .await
        .expect_err("empty Messages array on 200 OK must return error");
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(200));
}

#[tokio::test]
async fn deliver_with_200_error_status_and_no_errors_array_returns_error() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Messages": [
                {
                    "Status": "error"
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver(&valid_email().text_body("Hello"))
        .await
        .expect_err("non-success status without Errors array must fail");
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(200));
}

#[tokio::test]
async fn deliver_with_overlong_messages_array_returns_error() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Messages": [
                {
                    "Status": "success",
                    "To": [{"MessageID": 123456789}]
                },
                {
                    "Status": "error",
                    "Errors": [
                        {
                            "ErrorCode": "mj-0013",
                            "ErrorMessage": "Extra rejected item"
                        }
                    ]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver(&valid_email().text_body("Hello"))
        .await
        .expect_err("overlong Messages array on single send must return error");
    assert_eq!(err.kind(), "provider_error");
    assert_eq!(err.provider_status(), Some(200));
    assert!(err.to_string().contains("expected 1, got 2"));
}

#[tokio::test]
async fn deliver_errors_do_not_leak_brace_local_part_email() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());
    let sensitive = "alex{team}@example.com";

    let email = Email::new()
        .from("sender@example.com")
        .to(sensitive)
        .subject("Hello")
        .text_body("Hi");

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "Messages": [
                {
                    "Status": "error",
                    "Errors": [
                        {
                            "ErrorCode": "mj-0013",
                            "ErrorMessage": format!("\"{sensitive}\" is an invalid email address.")
                        }
                    ]
                }
            ]
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;

    let err_400 = mailer
        .deliver(&email)
        .await
        .expect_err("400 response must fail");
    assert!(format!("{err_400}").contains("mj-0013"));
    assert!(
        !format!("{err_400}").contains(sensitive),
        "400 Display leaked brace-local-part email: {err_400}"
    );
    assert!(
        !format!("{err_400:?}").contains(sensitive),
        "400 Debug leaked brace-local-part email: {err_400:?}"
    );

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Messages": [
                {
                    "Status": "success",
                    "To": [{"MessageID": 123456789}]
                },
                {
                    "Status": "error",
                    "Errors": [
                        {
                            "ErrorCode": "mj-0013",
                            "ErrorMessage": format!("\"{sensitive}\" is an invalid email address.")
                        }
                    ]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err_batch = mailer
        .deliver_many(&[valid_email().text_body("Hi"), email])
        .await
        .expect_err("partial batch failure must fail");
    assert!(
        !format!("{err_batch}").contains(sensitive),
        "Batch Display leaked brace-local-part email: {err_batch}"
    );
    assert!(
        !format!("{err_batch:?}").contains(sensitive),
        "Batch Debug leaked brace-local-part email: {err_batch:?}"
    );
}

#[tokio::test]
async fn deliver_many_with_http_400_per_message_results_returns_batch_failure() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email1 = Email::new()
        .from("sender@example.com")
        .to("receiver1@example.com")
        .subject("Hello 1")
        .text_body("Hi 1");

    let email2 = Email::new()
        .from("sender@example.com")
        .to("bad@example.com")
        .subject("Hello 2")
        .text_body("Hi 2");

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "Messages": [
                {
                    "Status": "success",
                    "To": [{"MessageID": 123456789}]
                },
                {
                    "Status": "error",
                    "Errors": [
                        {
                            "ErrorIdentifier": "error id",
                            "ErrorCode": "mj-0013",
                            "StatusCode": 400,
                            "ErrorMessage": "\"bad@example.com\" is an invalid email address."
                        }
                    ]
                }
            ]
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver_many(&[email1.clone(), email2.clone()])
        .await
        .expect_err("HTTP 400 with per-message Messages must return BatchFailure");
    assert_eq!(err.kind(), "batch_failure");
    let results = err
        .batch_results()
        .expect("BatchFailure must expose per-message batch_results()");
    assert_eq!(results.len(), 2);
    assert_eq!(
        results[0].as_ref().expect("item 0 succeeded").message_id,
        "123456789"
    );
    let item1_err = results[1].as_ref().expect_err("item 1 failed");
    assert_eq!(item1_err.provider_status(), Some(400));
    assert!(item1_err.to_string().contains("mj-0013"));
    assert!(!format!("{err}").contains("bad@example.com"));
    assert!(!format!("{err:?}").contains("bad@example.com"));

    // Contradictory HTTP 400 where every item claims success must still return ProviderError, never Ok.
    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "ErrorCode": "mj-0002",
            "Messages": [
                {
                    "Status": "success",
                    "To": [{"MessageID": 123456789}]
                },
                {
                    "Status": "success",
                    "To": [{"MessageID": 234567890}]
                }
            ]
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;

    let err_all_ok_400 = mailer
        .deliver_many(&[email1.clone(), email2.clone()])
        .await
        .expect_err("HTTP 400 must never return Ok even if items claim success");
    assert_eq!(err_all_ok_400.kind(), "provider_error");
    assert_eq!(err_all_ok_400.provider_status(), Some(400));

    // HTTP 400 with empty Messages array stays a request-level ProviderError.
    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "ErrorCode": "mj-0002",
            "Messages": []
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err_global = mailer
        .deliver_many(&[email1, email2])
        .await
        .expect_err("HTTP 400 with empty Messages must return ProviderError");
    assert_eq!(err_global.kind(), "provider_error");
    assert_eq!(err_global.provider_status(), Some(400));
    assert!(err_global.to_string().contains("mj-0002"));
}

#[tokio::test]
async fn deliver_with_malformed_200_json_does_not_leak_typed_field_email() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());
    let sensitive = "alex{team}@example.com";

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Messages": [
                {
                    "Status": "success",
                    "To": [{"MessageID": sensitive}]
                }
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver(&valid_email().text_body("Hello"))
        .await
        .expect_err("malformed typed field on 200 OK must return error");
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
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());
    let sensitive = "secret-recipient@example.com";

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(
            ResponseTemplate::new(502)
                .set_body_string(format!("<html>Bad Gateway for {sensitive}</html>")),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;

    let html_err = mailer
        .deliver(&valid_email().text_body("Hello"))
        .await
        .unwrap_err();
    assert_eq!(html_err.provider_status(), Some(502));
    assert_eq!(html_err.provider_code(), None);
    assert!(html_err.to_string().contains("HTTP 502"));
    assert!(!html_err.to_string().contains("Unknown error"));
    assert!(!format!("{html_err}").contains(sensitive));
    assert!(!format!("{html_err:?}").contains(sensitive));

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b'x'; 1024 * 1024 + 1]))
        .expect(1)
        .mount(&server)
        .await;

    let big_err = mailer
        .deliver(&valid_email().text_body("Hello"))
        .await
        .unwrap_err();
    assert_eq!(big_err.provider_status(), Some(200));
    assert!(big_err.to_string().contains("exceeded size limit"));
}

#[tokio::test]
async fn deliver_never_leaks_credential_shaped_error_code() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());
    let credential = "re_live_secret_token_1234567890";

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "ErrorCode": credential,
            "ErrorIdentifier": credential,
            "Messages": []
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer
        .deliver(&valid_email().text_body("Hello"))
        .await
        .unwrap_err();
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
fn provider_name_returns_mailjet() {
    let mailer = MailjetMailer::new("public_key", "private_key");
    assert_eq!(mailer.provider_name(), "mailjet");
}

// ============================================================================
// Typed Provider Options Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_object_event_payload_serializes_to_json_string() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email = valid_email()
        .text_body("Hello")
        .provider_option("event_payload", json!({"order_id": 42}));

    Mock::given(method("POST"))
        .and(path("/send"))
        .and(body_json(json!({
            "Messages": [
                {
                    "From": {"Email": "sender@example.com", "Name": ""},
                    "To": [{"Email": "receiver@example.com", "Name": ""}],
                    "Subject": "Hello, world!",
                    "TextPart": "Hello",
                    "EventPayload": "{\"order_id\":42}"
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
async fn deliver_rejects_mistyped_provider_options_before_http() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());
    let sensitive = "secret-option-pii@example.com";

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(success_response())
        .expect(0)
        .mount(&server)
        .await;

    let cases = [
        ("template_id", json!(sensitive)),
        ("template_id", json!(null)),
        ("template_error_deliver", json!(sensitive)),
        ("template_error_deliver", json!(null)),
        ("template_error_reporting", json!(123)),
        ("template_error_reporting", json!(null)),
        ("variables", json!(sensitive)),
        ("variables", json!(null)),
        ("custom_id", json!(123)),
        ("custom_id", json!(null)),
        ("event_payload", json!(123)),
        ("event_payload", json!([sensitive])),
        ("event_payload", json!(true)),
        ("event_payload", json!(null)),
        ("track_opens", json!(sensitive)),
        ("track_opens", json!(null)),
        ("track_clicks", json!(1)),
        ("track_clicks", json!(null)),
        ("url_tags", json!(123)),
        ("url_tags", json!(null)),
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

// ============================================================================
// Duplicate-Recipient Delivery Tests
// ============================================================================

#[tokio::test]
async fn deliver_deduplicates_recipients_with_to_cc_bcc_precedence() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email = Email::new()
        .from("sender@example.com")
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
        .subject("Hello, world!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/send"))
        .and(body_json(json!({
            "Messages": [
                {
                    "From": {"Email": "sender@example.com", "Name": ""},
                    "To": [
                        {"Email": "steve@example.com", "Name": "Steve Primary"},
                        {"Email": "Steve@example.com", "Name": ""},
                        {"Email": "user@xn--r8jz45g.jp", "Name": ""}
                    ],
                    "Cc": [
                        {"Email": "bruce@example.com", "Name": "Bruce CC"}
                    ],
                    "Bcc": [
                        {"Email": "natasha@example.com", "Name": ""}
                    ],
                    "Subject": "Hello, world!",
                    "TextPart": "Hello"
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
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email1 = Email::new()
        .from("sender@example.com")
        .to("steve@example.com")
        .cc("steve@Example.COM")
        .bcc("steve@EXAMPLE.com")
        .subject("Batch 1")
        .text_body("Hi 1");

    let email2 = Email::new()
        .from("sender@example.com")
        .to("user@例え.jp")
        .to("Alice@example.com")
        .cc("alice@example.com")
        .bcc("user@xn--r8jz45g.jp")
        .subject("Batch 2")
        .text_body("Hi 2");

    Mock::given(method("POST"))
        .and(path("/send"))
        .and(body_json(json!({
            "Messages": [
                {
                    "From": {"Email": "sender@example.com", "Name": ""},
                    "To": [{"Email": "steve@example.com", "Name": ""}],
                    "Subject": "Batch 1",
                    "TextPart": "Hi 1"
                },
                {
                    "From": {"Email": "sender@example.com", "Name": ""},
                    "To": [
                        {"Email": "user@xn--r8jz45g.jp", "Name": ""},
                        {"Email": "Alice@example.com", "Name": ""}
                    ],
                    "Cc": [{"Email": "alice@example.com", "Name": ""}],
                    "Subject": "Batch 2",
                    "TextPart": "Hi 2"
                }
            ]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "Messages": [
                {"Status": "success", "To": [{"MessageID": 1001}]},
                {"Status": "success", "To": [{"MessageID": 1002}]}
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let results = mailer.deliver_many(&[email1, email2]).await.unwrap();
    assert_eq!(results.len(), 2);
}

#[tokio::test]
async fn deliver_and_batch_serialize_headers_in_deterministic_insertion_order() {
    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    let email = valid_email()
        .text_body("Hello")
        .header("X-Z-First", "1")
        .header("X-A-Second", "2")
        .header("X-M-Third", "3");

    Mock::given(method("POST"))
        .and(path("/send"))
        .respond_with(success_response())
        .expect(2)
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
            raw.contains(r#""Headers":{"X-Z-First":"1","X-A-Second":"2","X-M-Third":"3"}"#),
            "expected deterministic JSON object header order, got:\n{raw}"
        );
    }
}

#[tokio::test]
async fn deliver_and_batch_reject_duplicate_headers_before_http() {
    use missive::PreparedEmail;

    let server = MockServer::start().await;
    let mailer = MailjetMailer::new("public_key", "private_key").base_url(server.uri());

    Mock::given(method("POST"))
        .and(path("/send"))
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
            matches!(err, MailError::UnsupportedFeature(ref msg) if msg.contains("Mailjet") && msg.contains("duplicate header")),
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
