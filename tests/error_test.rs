//! Error type behavior tests.

use missive::{Attachment, DeliveryResult, MailError};
use serde_json::Value;
use std::error::Error as StdError;
use std::fs;

#[test]
fn json_errors_preserve_source_chain() {
    let serde_error = serde_json::from_str::<Value>("{").unwrap_err();
    let error = MailError::from(serde_error);

    let source = StdError::source(&error).expect("json source should be preserved");
    assert!(source.is::<serde_json::Error>());
}

#[test]
fn attachment_read_errors_preserve_io_source_chain() {
    let path = std::env::temp_dir().join(format!(
        "missive-unreadable-attachment-dir-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir(&path).unwrap();

    let error = Attachment::from_path(&path).unwrap_err();
    fs::remove_dir(&path).unwrap();

    let source = StdError::source(&error).expect("io source should be preserved");
    assert!(source.is::<std::io::Error>());
}

#[test]
fn mail_error_display_messages_start_lowercase() {
    assert_eq!(
        MailError::NotConfigured.to_string(),
        "email provider not configured"
    );
    assert_eq!(
        MailError::Configuration("SMTP_HOST not set".into()).to_string(),
        "configuration error: SMTP_HOST not set"
    );
    assert_eq!(
        MailError::provider("jmap", "invalidArguments").to_string(),
        "provider error (jmap): invalidArguments"
    );
    assert_eq!(
        MailError::batch_failure(
            "postmark",
            vec![
                Ok(DeliveryResult::new("msg-1")),
                Err(MailError::provider_with_status(
                    "postmark",
                    "[406] failed",
                    200
                )),
            ],
        )
        .to_string(),
        "batch delivery failed (postmark): 1 of 2 messages failed"
    );
}

#[test]
fn batch_failure_computes_counts_kind_and_results() {
    let error = MailError::batch_failure(
        "postmark",
        vec![
            Ok(DeliveryResult::new("msg-1")),
            Err(MailError::provider_with_status(
                "postmark",
                "[406] Inactive recipient",
                200,
            )),
            Err(MailError::provider_with_status(
                "postmark",
                "[400] Bad request",
                200,
            )),
        ],
    );

    assert_eq!(error.kind(), "batch_failure");
    assert_eq!(error.provider_status(), None);
    assert_eq!(
        error.to_string(),
        "batch delivery failed (postmark): 2 of 3 messages failed"
    );

    let batch_results = error
        .batch_results()
        .expect("BatchFailure should expose per-message results");
    assert_eq!(batch_results.len(), 3);
    assert_eq!(
        batch_results[0]
            .as_ref()
            .expect("first item succeeded")
            .message_id,
        "msg-1"
    );
    assert_eq!(
        batch_results[1]
            .as_ref()
            .expect_err("second item failed")
            .provider_status(),
        Some(200)
    );
    assert_eq!(
        batch_results[2]
            .as_ref()
            .expect_err("third item failed")
            .provider_status(),
        Some(200)
    );

    match error {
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
        }
        other => panic!("expected MailError::BatchFailure, got {other:?}"),
    }

    assert!(MailError::NotConfigured.batch_results().is_none());
    assert!(
        MailError::provider("postmark", "boom")
            .batch_results()
            .is_none()
    );
}

#[test]
fn provider_error_exposes_status_and_structured_code() {
    let plain = MailError::provider("jmap", "method error");
    assert_eq!(plain.kind(), "provider_error");
    assert_eq!(plain.provider_status(), None);
    assert_eq!(plain.provider_code(), None);

    let with_status =
        MailError::provider_with_status("mailgun", "request rejected (HTTP 429)", 429);
    assert_eq!(with_status.kind(), "provider_error");
    assert_eq!(with_status.provider_status(), Some(429));
    assert_eq!(with_status.provider_code(), None);

    let with_code = MailError::provider_with_code(
        "resend",
        "rate_limit_exceeded",
        "[rate_limit_exceeded] request rejected (HTTP 429)",
        Some(429),
    );
    assert_eq!(with_code.kind(), "provider_error");
    assert_eq!(with_code.provider_status(), Some(429));
    assert_eq!(with_code.provider_code(), Some("rate_limit_exceeded"));
    assert_eq!(
        with_code.to_string(),
        "provider error (resend): [rate_limit_exceeded] request rejected (HTTP 429)"
    );

    match with_code {
        MailError::ProviderError {
            provider,
            message,
            status,
            code,
            ..
        } => {
            assert_eq!(provider, "resend");
            assert_eq!(message, "[rate_limit_exceeded] request rejected (HTTP 429)");
            assert_eq!(status, Some(429));
            assert_eq!(code.as_deref(), Some("rate_limit_exceeded"));
        }
        other => panic!("expected MailError::ProviderError, got {other:?}"),
    }

    let jmap_method_err = MailError::provider_with_code(
        "jmap",
        "invalidArguments",
        "invalidArguments: method error",
        None,
    );
    assert_eq!(jmap_method_err.provider_status(), None);
    assert_eq!(jmap_method_err.provider_code(), Some("invalidArguments"));

    assert_eq!(MailError::NotConfigured.provider_status(), None);
    assert_eq!(MailError::NotConfigured.provider_code(), None);
}

#[cfg(all(
    feature = "resend",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
#[tokio::test]
async fn http_error_strips_url_credentials_and_preserves_source_chain() {
    use missive::{Email, MailerConfig, ResendConfig};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let url = format!("http://alice:super_secret_pw@127.0.0.1:{port}/v1?token=secret_q");
    let mailer = MailerConfig::Resend(ResendConfig::new("re_key").unwrap().with_base_url(url))
        .into_mailer()
        .unwrap();

    let email = Email::new()
        .from("sender@example.com")
        .to("recipient@example.com")
        .subject("HTTP error URL stripping")
        .text_body("Hello");

    let err = mailer
        .deliver(&email)
        .await
        .expect_err("delivery to closed loopback port must fail with HttpError");
    assert!(
        matches!(err, MailError::HttpError(_)),
        "expected MailError::HttpError, got {err:?}"
    );
    assert_eq!(err.kind(), "http_error");
    assert!(
        StdError::source(&err).is_some(),
        "HttpError must preserve reqwest::Error source chain"
    );

    let display = err.to_string();
    let debug = format!("{err:?}");
    for leaked in ["super_secret_pw", "secret_q", "alice"] {
        assert!(
            !display.contains(leaked),
            "HttpError Display leaked {leaked:?}: {display}"
        );
        assert!(
            !debug.contains(leaked),
            "HttpError Debug leaked {leaked:?}: {debug}"
        );
    }
}
