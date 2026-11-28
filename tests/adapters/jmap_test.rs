//! JMAP adapter tests.

use missive::providers::JmapMailer;
use missive::{Email, MailError, Mailer};
use serde_json::{Value, json};
use wiremock::matchers::{body_string_contains, header, method, path};
use wiremock::{Mock, MockBuilder, MockServer, Request, ResponseTemplate};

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

fn session_response(api_url: &str) -> serde_json::Value {
    json!({
        "capabilities": {
            "urn:ietf:params:jmap:core": {},
            "urn:ietf:params:jmap:mail": {},
            "urn:ietf:params:jmap:submission": {}
        },
        "accounts": {
            "u123456": {
                "name": "test@example.com",
                "isPersonal": true,
                "isReadOnly": false,
                "accountCapabilities": {
                    "urn:ietf:params:jmap:core": {},
                    "urn:ietf:params:jmap:mail": {},
                    "urn:ietf:params:jmap:submission": {}
                }
            }
        },
        "primaryAccounts": {
            "urn:ietf:params:jmap:mail": "u123456",
            "urn:ietf:params:jmap:submission": "u123456"
        },
        "username": "test@example.com",
        "apiUrl": api_url,
        "downloadUrl": format!("{}/download/{{accountId}}/{{blobId}}/{{name}}", api_url),
        "uploadUrl": format!("{}/upload/{{accountId}}", api_url),
        "eventSourceUrl": format!("{}/eventsource", api_url),
        "state": "abc123"
    })
}

fn success_response() -> serde_json::Value {
    json!({
        "methodResponses": [
            ["Email/set", {
                "accountId": "u123456",
                "oldState": "1",
                "newState": "2",
                "created": {
                    "draft": {
                        "id": "M123456",
                        "blobId": "B123456",
                        "threadId": "T123456",
                        "size": 1024
                    }
                }
            }, "e0"],
            ["EmailSubmission/set", {
                "accountId": "u123456",
                "oldState": "1",
                "newState": "2",
                "created": {
                    "sub": {
                        "id": "ES123456",
                        "emailId": "M123456",
                        "threadId": "T123456",
                        "sendAt": "2024-01-01T00:00:00Z"
                    }
                }
            }, "s0"]
        ],
        "sessionState": "abc123"
    })
}

// ============================================================================
// Basic Delivery Tests
// ============================================================================

#[tokio::test]
async fn successful_delivery_returns_ok() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    // Use test_session to bypass session discovery
    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    Mock::given(method("POST"))
        .and(path("/api"))
        .and(header("Content-Type", "application/json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_response()))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
    let delivery = result.unwrap();
    assert_eq!(delivery.message_id, "ES123456");
}

#[tokio::test]
async fn text_only_delivery_returns_ok() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_response()))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn html_only_delivery_returns_ok() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello, Avengers!")
        .html_body("<h1>Hello</h1>");

    Mock::given(method("POST"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_response()))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&email).await;
    assert!(result.is_ok());
}

// ============================================================================
// Session Discovery Tests
// ============================================================================

async fn mock_session(server: &MockServer, state: &str) {
    let mut session = session_response(&format!("{}/api", server.uri()));
    session["state"] = json!(state);
    Mock::given(method("GET"))
        .and(path("/.well-known/jmap"))
        .respond_with(ResponseTemplate::new(200).set_body_json(session))
        .expect(1)
        .mount(server)
        .await;
}

fn api_method(name: &'static str) -> MockBuilder {
    Mock::given(method("POST"))
        .and(path("/api"))
        .and(move |request: &Request| {
            request
                .body_json::<Value>()
                .is_ok_and(|body| body["methodCalls"][0][0] == name)
        })
}

async fn mock_id_lookups(server: &MockServer, state: &str, identity_id: &str, mailbox_id: &str) {
    api_method("Identity/get")
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "methodResponses": [
                ["Identity/get", {"list": [{"id": identity_id}]}, "i0"]
            ],
            "sessionState": state
        })))
        .expect(1)
        .mount(server)
        .await;

    api_method("Mailbox/get")
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "methodResponses": [
                ["Mailbox/get", {"list": [
                    {"id": "mb-inbox", "role": "inbox"},
                    {"id": mailbox_id, "role": "drafts"}
                ]}, "m0"]
            ],
            "sessionState": state
        })))
        .expect(1)
        .mount(server)
        .await;
}

fn submission_call(identity_id: &str, mailbox_id: &str) -> MockBuilder {
    api_method("Email/set")
        .and(body_string_contains(r#""EmailSubmission/set""#))
        .and(body_string_contains(format!(
            r#""identityId":"{identity_id}""#
        )))
        .and(body_string_contains(format!(
            r#""mailboxIds":{{"{mailbox_id}":true}}"#
        )))
}

#[tokio::test]
async fn session_discovery_caches_identity_and_drafts_mailbox() {
    let server = MockServer::start().await;
    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .build()
        .unwrap();

    mock_session(&server, "abc123").await;
    mock_id_lookups(&server, "abc123", "identity", "mb-drafts").await;
    submission_call("identity", "mb-drafts")
        .respond_with(ResponseTemplate::new(200).set_body_json(success_response()))
        .expect(2)
        .mount(&server)
        .await;

    for _ in 0..2 {
        let result = mailer.deliver(&valid_email()).await.unwrap();
        assert_eq!(result.message_id, "ES123456");
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 5);
}

#[tokio::test]
async fn changed_session_state_refreshes_both_ids() {
    let server = MockServer::start().await;
    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .build()
        .unwrap();

    for (state, identity_id, mailbox_id) in [
        ("abc123", "old-identity", "old-drafts"),
        ("changed", "new-identity", "new-drafts"),
    ] {
        mock_session(&server, state).await;
        mock_id_lookups(&server, state, identity_id, mailbox_id).await;
        let mut response = success_response();
        response["sessionState"] = json!("changed");
        submission_call(identity_id, mailbox_id)
            .respond_with(ResponseTemplate::new(200).set_body_json(response))
            .expect(1)
            .mount(&server)
            .await;

        mailer.deliver(&valid_email()).await.unwrap();
        server.verify().await;
        server.reset().await;
    }
}

#[tokio::test]
async fn rejected_cached_ids_refresh_without_session_state_change() {
    for (rejections, error_type, new_identity, new_drafts) in [
        (
            json!([["Email/set", {"notCreated": {"draft": {
                "type": "invalidProperties", "properties": ["mailboxIds"]
            }}}, "e0"]]),
            "invalidProperties",
            "identity",
            "new-drafts",
        ),
        (
            json!([["error", {"type": "invalidArguments", "properties": ["identityId"]}, "s0"]]),
            "invalidArguments",
            "new-identity",
            "old-drafts",
        ),
        (
            json!([
                ["error", {"type": "serverFail", "description": "Draft creation failed"}, "e0"],
                ["EmailSubmission/set", {"notCreated": {"sub": {
                    "type": "invalidProperties", "properties": ["emailId"],
                    "description": "Unresolved #draft"
                }}}, "s0"]
            ]),
            "serverFail",
            "identity",
            "new-drafts",
        ),
    ] {
        let server = MockServer::start().await;
        let mailer = JmapMailer::new(&server.uri())
            .credentials("user", "pass")
            .build()
            .unwrap();

        mock_session(&server, "abc123").await;
        mock_id_lookups(&server, "abc123", "identity", "old-drafts").await;
        let warmup = submission_call("identity", "old-drafts")
            .respond_with(ResponseTemplate::new(200).set_body_json(success_response()))
            .expect(1)
            .mount_as_scoped(&server)
            .await;
        mailer.deliver(&valid_email()).await.unwrap();
        drop(warmup);

        submission_call("identity", "old-drafts")
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "methodResponses": rejections,
                "sessionState": "abc123"
            })))
            .expect(1)
            .mount(&server)
            .await;
        let error = mailer.deliver(&valid_email()).await.unwrap_err();
        assert!(
            matches!(
                &error,
                MailError::ProviderError {
                    provider: "jmap",
                    status: None,
                    message,
                    ..
                } if message.starts_with(error_type)
            ),
            "expected {error_type}, got {error}"
        );
        assert_eq!(error.provider_code(), Some(error_type));
        server.verify().await;
        assert_eq!(server.received_requests().await.unwrap().len(), 5);
        server.reset().await;

        mock_session(&server, "abc123").await;
        mock_id_lookups(&server, "abc123", new_identity, new_drafts).await;
        submission_call(new_identity, new_drafts)
            .respond_with(ResponseTemplate::new(200).set_body_json(success_response()))
            .expect(1)
            .mount(&server)
            .await;

        let delivery = mailer.deliver(&valid_email()).await.unwrap();
        assert_eq!(delivery.message_id, "ES123456");
        assert_eq!(server.received_requests().await.unwrap().len(), 4);
    }
}

// ============================================================================
// All Fields Tests
// ============================================================================

#[tokio::test]
async fn deliver_with_all_fields_returns_ok() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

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
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_response()))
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
async fn identity_get_failures_stop_delivery() {
    for (response, expected_status, expected_message) in [
        (
            ResponseTemplate::new(503),
            Some(503),
            "Failed to fetch identities",
        ),
        (
            ResponseTemplate::new(200).set_body_json(json!({
                "methodResponses": [["error", {"type": "accountNotFound"}, "i0"]]
            })),
            None,
            "accountNotFound",
        ),
        (
            ResponseTemplate::new(200).set_body_json(json!({
                "methodResponses": [["Identity/get", {"list": []}, "i0"]]
            })),
            None,
            "Identity/get returned no identity",
        ),
    ] {
        let server = MockServer::start().await;
        let mailer = JmapMailer::new(&server.uri())
            .credentials("user", "pass")
            .build()
            .unwrap();

        mock_session(&server, "abc123").await;
        api_method("Identity/get")
            .respond_with(response)
            .expect(1)
            .mount(&server)
            .await;

        let error = mailer.deliver(&valid_email()).await.unwrap_err();
        assert!(
            matches!(
                &error,
                MailError::ProviderError {
                    provider: "jmap",
                    status,
                    message,
                    ..
                } if *status == expected_status && message.contains(expected_message)
            ),
            "{error:?}"
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }
}

#[tokio::test]
async fn submission_requires_a_created_id() {
    for (submission, expected_message) in [
        (
            json!({"created": {"sub": {"emailId": "M123456"}}}),
            "no created submission ID",
        ),
        (
            json!({"notCreated": {"sub": {"type": "forbiddenToSend"}}}),
            "forbiddenToSend",
        ),
    ] {
        let server = MockServer::start().await;
        let api_url = format!("{}/api", server.uri());
        let mailer = JmapMailer::new(&server.uri())
            .credentials("user", "pass")
            .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
            .build()
            .unwrap();

        let mut response = success_response();
        response["methodResponses"][1][1] = submission;
        api_method("Email/set")
            .respond_with(ResponseTemplate::new(200).set_body_json(response))
            .expect(1)
            .mount(&server)
            .await;

        let error = mailer.deliver(&valid_email()).await.unwrap_err();
        assert!(
            matches!(
                &error,
                MailError::ProviderError {
                    provider: "jmap",
                    status: None,
                    message,
                    ..
                } if message.contains(expected_message)
            ),
            "{error:?}"
        );
    }
}

#[tokio::test]
async fn deliver_with_jmap_error_response() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    Mock::given(method("POST"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "methodResponses": [
                ["error", {
                    "type": "invalidArguments",
                    "description": "Missing required field: from"
                }, "e0"]
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(err.to_string().contains("invalidArguments"));
}

#[tokio::test]
async fn deliver_with_email_not_created_error() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    Mock::given(method("POST"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "methodResponses": [
                ["Email/set", {
                    "accountId": "u123456",
                    "oldState": "1",
                    "newState": "1",
                    "notCreated": {
                        "draft": {
                            "type": "invalidProperties",
                            "description": "Invalid email format"
                        }
                    }
                }, "e0"]
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(err.to_string().contains("invalidProperties"));
}

#[tokio::test]
async fn deliver_with_http_error() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    Mock::given(method("POST"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(500).set_body_string("Internal Server Error"))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(500));
    assert!(err.to_string().contains("HTTP 500"));
    assert!(!err.to_string().contains("Internal Server Error"));
}

#[tokio::test]
async fn deliver_with_401_unauthorized() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    Mock::given(method("POST"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(401).set_body_string("Unauthorized"))
        .expect(1)
        .mount(&server)
        .await;

    let err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(err.provider_status(), Some(401));
    assert!(err.to_string().contains("HTTP 401"));
    assert!(!err.to_string().contains("Unauthorized"));
}

#[tokio::test]
async fn deliver_with_pii_http_and_method_errors_never_leaks_pii() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());
    let sensitive = "secret-recipient@example.com";

    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    // 1. Non-JSON 502 HTML proxy response containing PII
    Mock::given(method("POST"))
        .and(path("/api"))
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

    // 2. HTTP 400 RFC 7807 Problem Details JSON containing PII in detail
    Mock::given(method("POST"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "type": "urn:ietf:params:jmap:error:limit",
            "status": 400,
            "detail": format!("Recipient limit exceeded for {sensitive}")
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;

    let problem_err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(problem_err.provider_status(), Some(400));
    assert_eq!(
        problem_err.provider_code(),
        Some("urn:ietf:params:jmap:error:limit")
    );
    assert!(!format!("{problem_err}").contains(sensitive));
    assert!(!format!("{problem_err:?}").contains(sensitive));

    // 3. HTTP 200 JMAP method-level notCreated error containing PII in description
    Mock::given(method("POST"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "methodResponses": [
                ["Email/set", {
                    "accountId": "u123456",
                    "notCreated": {
                        "draft": {
                            "type": "invalidProperties",
                            "description": format!("Invalid recipient {sensitive}")
                        }
                    }
                }, "e0"]
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let method_err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(method_err.provider_status(), None);
    assert_eq!(method_err.provider_code(), Some("invalidProperties"));
    assert!(!format!("{method_err}").contains(sensitive));
    assert!(!format!("{method_err:?}").contains(sensitive));
}

#[tokio::test]
async fn deliver_rejects_oversized_response_body() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    Mock::given(method("POST"))
        .and(path("/api"))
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
    let api_url = format!("{}/api", server.uri());
    let credential = "re_live_secret_token_1234567890";

    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    // 1. HTTP Problem Details with credential-shaped URN suffix
    Mock::given(method("POST"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "type": format!("urn:ietf:params:jmap:error:{credential}"),
            "status": 400
        })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;

    let http_err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(http_err.provider_status(), Some(400));
    assert_eq!(http_err.provider_code(), None);
    assert!(!format!("{http_err}").contains(credential));
    assert!(!format!("{http_err:?}").contains(credential));

    // 2. Method-level error with credential-shaped type
    Mock::given(method("POST"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "methodResponses": [
                ["error", {"type": credential, "description": credential}, "e0"]
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let method_err = mailer.deliver(&valid_email()).await.unwrap_err();
    assert_eq!(method_err.provider_status(), None);
    assert_eq!(method_err.provider_code(), None);
    assert!(!format!("{method_err}").contains(credential));
    assert!(!format!("{method_err:?}").contains(credential));
}

// ============================================================================
// Validation Tests
// ============================================================================

#[tokio::test]
async fn deliver_without_from_returns_error() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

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
    let api_url = format!("{}/api", server.uri());

    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    let email = Email::new()
        .from("tony.stark@example.com")
        .subject("Hello!")
        .text_body("Hi");

    let result = mailer.deliver(&email).await;
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("to"));
}

// ============================================================================
// Authentication Tests
// ============================================================================

#[test]
fn builder_rejects_missing_or_empty_authentication() {
    let builder = || JmapMailer::new("https://jmap.example.com");
    for invalid in [
        builder(),
        builder().bearer_token(""),
        builder().bearer_token("  "),
        builder().credentials("", "pass"),
        builder().credentials("user", ""),
    ] {
        assert!(matches!(invalid.build(), Err(MailError::Configuration(_))));
    }
}

#[tokio::test]
async fn basic_auth_sends_authorization_header() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    let mailer = JmapMailer::new(&server.uri())
        .credentials("testuser", "testpass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    // Basic auth header for "testuser:testpass" is "dGVzdHVzZXI6dGVzdHBhc3M="
    Mock::given(method("POST"))
        .and(path("/api"))
        .and(header("Authorization", "Basic dGVzdHVzZXI6dGVzdHBhc3M="))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_response()))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
}

#[tokio::test]
async fn bearer_auth_sends_authorization_header() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    let mailer = JmapMailer::new(&server.uri())
        .bearer_token("my-oauth-token")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    Mock::given(method("POST"))
        .and(path("/api"))
        .and(header("Authorization", "Bearer my-oauth-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_response()))
        .expect(1)
        .mount(&server)
        .await;

    let result = mailer.deliver(&valid_email()).await;
    assert!(result.is_ok());
}

// ============================================================================
// Request Body Verification Tests
// ============================================================================

#[tokio::test]
async fn request_body_contains_mailbox_id() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    // Verify the request body contains mailboxIds with our drafts mailbox
    Mock::given(method("POST"))
        .and(path("/api"))
        .and(body_string_contains(r#""mailboxIds":{"mb-drafts":true}"#))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_response()))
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
fn provider_name_returns_jmap() {
    let mailer = JmapMailer::new("https://jmap.example.com")
        .credentials("user", "pass")
        .build()
        .unwrap();
    assert_eq!(mailer.provider_name(), "jmap");
}

// ============================================================================
// Duplicate-Recipient Delivery Tests
// ============================================================================

#[tokio::test]
async fn deliver_deduplicates_recipients_with_to_cc_bcc_precedence() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    let email = Email::new()
        .from("tony.stark@example.com")
        .to(("Steve Primary", "steve@Example.COM"))
        .to("Steve@example.com")
        .to("user@例え.jp")
        .cc("steve@example.com")
        .cc("bruce@example.com")
        .bcc("bruce@Example.COM")
        .bcc("user@xn--r8jz45g.jp")
        .subject("Hello, Avengers!")
        .text_body("Hello");

    Mock::given(method("POST"))
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_response()))
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let payload: Value = requests[0].body_json().unwrap();
    let draft = &payload["methodCalls"][0][1]["create"]["draft"];

    assert_eq!(
        draft["to"],
        json!([
            {"name": "Steve Primary", "email": "steve@example.com"},
            {"name": null, "email": "Steve@example.com"},
            {"name": null, "email": "user@xn--r8jz45g.jp"}
        ])
    );
    assert_eq!(
        draft["cc"],
        json!([{"name": null, "email": "bruce@example.com"}])
    );
    assert!(draft.get("bcc").is_none());
}

#[tokio::test]
async fn deliver_emits_rfc8621_header_properties_and_omits_forbidden_headers_array() {
    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    let mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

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
        .and(path("/api"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_response()))
        .expect(1)
        .mount(&server)
        .await;

    mailer.deliver(&email).await.unwrap();

    let requests = server.received_requests().await.unwrap();
    let payload: Value = requests[0].body_json().unwrap();
    let draft = &payload["methodCalls"][0][1]["create"]["draft"];

    // RFC 8621 section 4.6 forbids the `headers` property in Email/set.create.
    assert!(
        draft.get("headers").is_none(),
        "forbidden `headers` property must be absent: {draft}"
    );
    assert_eq!(draft["header:X-Z-First"], json!("1"));
    assert_eq!(draft["header:X-Middle"], json!("mid"));
    assert_eq!(draft["header:X-Tag:all"], json!(["alpha", "beta", "gamma"]));
    assert!(draft.get("header:X-Tag").is_none());
    assert!(draft.get("header:x-tag").is_none());
    assert!(draft.get("header:x-tag:all").is_none());
}

#[tokio::test]
async fn deliver_and_batch_reject_content_and_colliding_structured_headers_before_http() {
    use missive::PreparedEmail;

    let server = MockServer::start().await;
    let api_url = format!("{}/api", server.uri());

    // Use a mailer WITHOUT a cached test_session so even session discovery
    // must not fire on rejected headers.
    let uncached_mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .build()
        .unwrap();
    let cached_mailer = JmapMailer::new(&server.uri())
        .credentials("user", "pass")
        .test_session_with_mailbox(&api_url, "u123456", "mb-drafts")
        .build()
        .unwrap();

    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_response()))
        .expect(0)
        .mount(&server)
        .await;

    let valid = valid_email();
    let content_cases = [
        valid_email().header("Content-Language", "en"),
        valid_email().header("content-type", "text/plain"),
        valid_email().header("Content-Transfer-Encoding", "8bit"),
    ];
    let collision_cases = [
        valid_email()
            .subject("subject")
            .header("Subject", "override"),
        valid_email().header("from", "other@example.com"),
        valid_email().header("To", "other@example.com"),
        valid_email()
            .cc("cc@example.com")
            .header("cc", "other@example.com"),
        valid_email()
            .bcc("bcc@example.com")
            .header("Bcc", "other@example.com"),
        valid_email()
            .reply_to("reply@example.com")
            .header("Reply-To", "other@example.com"),
    ];
    let duplicate_singleton_cases = [
        valid_email()
            .header("Sender", "sender1@example.com")
            .header("sender", "sender2@example.com"),
        valid_email()
            .header("Message-ID", "<1@example.com>")
            .header("message-id", "<2@example.com>"),
        valid_email()
            .header("References", "<a@example.com>")
            .header("references", "<b@example.com>"),
        valid_email()
            .header("In-Reply-To", "<a@example.com>")
            .header("in-reply-to", "<b@example.com>"),
        valid_email()
            .header("Date", "Mon, 1 Jan 2024 00:00:00 +0000")
            .header("date", "Tue, 2 Jan 2024 00:00:00 +0000"),
        valid_email()
            .header("MIME-Version", "1.0")
            .header("mime-version", "1.0"),
        valid_email()
            .header("Cc", "cc1@example.com")
            .header("cc", "cc2@example.com"),
        valid_email()
            .header("Bcc", "bcc1@example.com")
            .header("bcc", "bcc2@example.com"),
        valid_email()
            .header("Reply-To", "r1@example.com")
            .header("reply-to", "r2@example.com"),
    ];

    for (cases, expected_msg) in [
        (&content_cases[..], "Content-*"),
        (&collision_cases[..], "collides with structured"),
        (
            &duplicate_singleton_cases[..],
            "duplicate single-occurrence",
        ),
    ] {
        for bad in cases {
            for mailer in [&uncached_mailer, &cached_mailer] {
                let err = mailer
                    .deliver(bad)
                    .await
                    .expect_err("forbidden JMAP custom header must fail before HTTP");
                assert!(
                    matches!(err, MailError::UnsupportedFeature(ref msg) if msg.contains(expected_msg)),
                    "unexpected error: {err:?}"
                );

                let err_batch = mailer
                    .deliver_many(&[valid.clone(), bad.clone()])
                    .await
                    .expect_err("forbidden JMAP custom header on email 2 must fail before HTTP");
                assert!(
                    matches!(err_batch, MailError::UnsupportedFeature(ref msg) if msg.contains(expected_msg)),
                    "unexpected batch error: {err_batch:?}"
                );

                let prepared = vec![
                    PreparedEmail::new(valid.clone()).unwrap(),
                    PreparedEmail::new(bad.clone()).unwrap(),
                ];
                let err_prepared = mailer
                    .deliver_many_prepared(&prepared)
                    .await
                    .expect_err("deliver_many_prepared must preflight email 2 before HTTP");
                assert!(
                    matches!(err_prepared, MailError::UnsupportedFeature(ref msg) if msg.contains(expected_msg)),
                    "unexpected prepared batch error: {err_prepared:?}"
                );
            }
        }
    }
}
