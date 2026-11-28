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
    assert!(MailError::provider("postmark", "boom")
        .batch_results()
        .is_none());
}
