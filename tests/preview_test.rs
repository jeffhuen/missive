//! Framework-agnostic preview core tests.
//!
//! Tests the `missive::preview::core` helpers directly without an HTTP framework.
//! Standalone server HTTP tests live in `tests/preview_standalone_test.rs`.
//!
//! Run with: cargo test --features preview --test preview_test

use std::collections::HashMap;

use jiff::Timestamp;
use missive::preview::core::{
    self, AttachmentError, EmailListItem, EmailListResponse, PreviewConfig,
};
use missive::{Attachment, Email, MailError, MemoryStorage, Storage};

fn create_test_storage() -> MemoryStorage {
    let storage = MemoryStorage::new();

    let email1 = Email::new()
        .subject("Peace, love, not war")
        .from(("Admin", "admin@avengers.org"))
        .reply_to("maria.hill@avengers.org")
        .to("random@villain.me")
        .cc("ironman@avengers.org")
        .cc(("Thor", "thor@avengers.org"))
        .bcc("thanos@villain.me")
        .bcc(("Bob", "hahaha@minions.org"))
        .text_body("Lorem ipsum dolor sit amet")
        .html_body("<p>Lorem ipsum dolor sit amet</p>")
        .header("X-Magic-Number", "7")
        .provider_option(
            "template_model",
            serde_json::json!({"name": "Steve", "email": "steve@avengers.com"}),
        )
        .attachment(
            Attachment::from_bytes("file.png", b"fake png data".to_vec()).content_type("image/png"),
        );

    let email2 = Email::new()
        .subject("Avengers Assemble! 🦸‍♂️")
        .from("noreply@shield.gov")
        .to("avengers@shield.gov")
        .text_body("Lorem ipsum dolor sit amet")
        .html_body("<p>Lorem ipsum dolor sit amet</p>");

    storage.push(email1);
    storage.push(email2);

    storage
}

// ============================================================================
// Listing & JSON Serialization Tests
// ============================================================================

#[test]
fn list_emails_serializes_full_response_with_rfc3339_timestamps() {
    let storage = create_test_storage();
    let response = EmailListResponse {
        data: core::list_emails(&storage),
    };
    let json = serde_json::to_value(&response).unwrap();

    let data = json["data"].as_array().unwrap();
    assert_eq!(data.len(), 2);
    // Newest first
    assert_eq!(data[0]["subject"], "Avengers Assemble! 🦸‍♂️");
    assert_eq!(data[1]["subject"], "Peace, love, not war");

    let email1 = &data[1];
    assert_eq!(email1["from"], "\"Admin\" <admin@avengers.org>");
    assert_eq!(email1["reply_to"], "maria.hill@avengers.org");
    assert_eq!(email1["to"], serde_json::json!(["random@villain.me"]));
    assert_eq!(email1["cc"].as_array().unwrap().len(), 2);
    assert_eq!(email1["bcc"].as_array().unwrap().len(), 2);
    assert_eq!(
        email1["headers"],
        serde_json::json!([["X-Magic-Number", "7"]])
    );

    let sent_at = email1["sent_at"].as_str().unwrap();
    assert!(sent_at.parse::<Timestamp>().is_ok());

    let provider_options = email1["provider_options"].as_array().unwrap();
    assert_eq!(provider_options.len(), 1);
    assert_eq!(provider_options[0]["key"], "template_model");

    let attachments = email1["attachments"].as_array().unwrap();
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0]["index"], 0);
    assert_eq!(attachments[0]["filename"], "file.png");
    assert_eq!(attachments[0]["content_type"], "image/png");
    assert_eq!(attachments[0]["type"], "attachment");
    assert_eq!(attachments[0]["size"], b"fake png data".len());

    let email2 = &data[0];
    assert!(email2["cc"].as_array().unwrap().is_empty());
    assert!(email2["bcc"].as_array().unwrap().is_empty());
    assert!(email2["attachments"].as_array().unwrap().is_empty());
}

#[test]
fn list_emails_preserves_ordered_and_repeated_headers_on_emails_and_attachments() {
    let storage = MemoryStorage::new();
    let email = Email::new()
        .from("sender@example.com")
        .to("recipient@example.com")
        .subject("Ordered multi-value headers")
        .header("X-Z-First", "1")
        .header("X-Tag", "alpha")
        .header("X-Middle", "mid")
        .header("x-tag", "beta")
        .header("X-Tag", "gamma")
        .attachment(
            Attachment::from_bytes("report.txt", b"hello".to_vec())
                .header("X-Att-Z", "1")
                .header("X-Att-Tag", "one")
                .header("x-att-tag", "two"),
        );

    let id = storage.push(email);
    let item = core::get_email(&storage, &id).unwrap();
    let json = serde_json::to_value(&item).unwrap();

    assert_eq!(
        json["headers"],
        serde_json::json!([
            ["X-Z-First", "1"],
            ["X-Tag", "alpha"],
            ["X-Middle", "mid"],
            ["x-tag", "beta"],
            ["X-Tag", "gamma"],
        ])
    );
    assert_eq!(
        json["attachments"][0]["headers"],
        serde_json::json!([["X-Att-Z", "1"], ["X-Att-Tag", "one"], ["x-att-tag", "two"],])
    );
}

#[test]
fn list_emails_on_empty_storage_serializes_empty_data_array() {
    let storage = MemoryStorage::new();
    let response = EmailListResponse {
        data: core::list_emails(&storage),
    };
    let json = serde_json::to_value(&response).unwrap();

    assert!(json["data"].as_array().unwrap().is_empty());
}

#[test]
fn sensitive_provider_options_are_redacted_in_preview_serialization() {
    let storage = MemoryStorage::new();
    let ses_token = "IQoJb3JpZ2luX2VjEC_fake_aws_session_token_987654321";
    let bearer = "Bearer super-secret-header-value";
    let api_key = "re_live_fake_key_12345";
    let custom_secret = "webhook-signing-secret";
    let password = "smtp-secret-password";

    storage.push(
        Email::new()
            .subject("SES email")
            .provider_option("security_token", ses_token)
            .provider_option("Authorization", bearer)
            .provider_option("API_KEY", api_key)
            .provider_option("webhook_secret", custom_secret)
            .provider_option("password", password)
            .provider_option("token", "raw-token-value")
            .provider_option("secret", "raw-secret-value")
            .provider_option("access_token", "raw-access-token")
            .provider_option("signing_key", "raw-signing-key")
            .provider_option("configuration_set_name", "my-config-set"),
    );

    let response = EmailListResponse {
        data: core::list_emails(&storage),
    };
    let serialized = serde_json::to_string(&response).unwrap();

    for leaked in [
        ses_token,
        bearer,
        api_key,
        custom_secret,
        password,
        "raw-token-value",
        "raw-secret-value",
        "raw-access-token",
        "raw-signing-key",
    ] {
        assert!(!serialized.contains(leaked));
    }

    let json: serde_json::Value = serde_json::from_str(&serialized).unwrap();
    let options = json["data"][0]["provider_options"].as_array().unwrap();
    let option_map: HashMap<&str, &str> = options
        .iter()
        .map(|entry| {
            (
                entry["key"].as_str().unwrap(),
                entry["value"].as_str().unwrap(),
            )
        })
        .collect();

    assert_eq!(option_map["security_token"], "[REDACTED]");
    assert_eq!(option_map["Authorization"], "[REDACTED]");
    assert_eq!(option_map["API_KEY"], "[REDACTED]");
    assert_eq!(option_map["webhook_secret"], "[REDACTED]");
    assert_eq!(option_map["password"], "[REDACTED]");
    assert_eq!(option_map["token"], "[REDACTED]");
    assert_eq!(option_map["secret"], "[REDACTED]");
    assert_eq!(option_map["access_token"], "[REDACTED]");
    assert_eq!(option_map["signing_key"], "[REDACTED]");
    assert_eq!(option_map["configuration_set_name"], "\"my-config-set\"");
}

// ============================================================================
// Index Rendering & CSP Nonce Tests
// ============================================================================

#[test]
fn render_index_renders_emails_escapes_html_and_sandboxes_iframe() {
    let storage = create_test_storage();
    storage.push(
        Email::new()
            .from(("<script>alert(1)</script>", "xss@example.com"))
            .subject("<b>Urgent</b> & 'quoted'"),
    );

    let emails = core::list_emails(&storage);
    let html = core::render_index(&emails, None, None);

    assert!(html.contains("Peace, love, not war"));
    assert!(html.contains("Avengers Assemble!"));
    assert!(html.contains("3 messages"));
    assert!(html.contains("&lt;b&gt;Urgent&lt;/b&gt; &amp; &#x27;quoted&#x27;"));
    assert!(!html.contains("<b>Urgent</b>"));
    assert!(html.contains(r#"<iframe src="${htmlUrl}" sandbox=""></iframe>"#));
    assert!(!html.contains("allow-same-origin"));
    assert!(!html.contains("allow-scripts"));
}

#[test]
fn render_index_escapes_malicious_email_id_and_guards_fetch_and_detail_urls() {
    let malicious_id = "../admin\" onclick=\"x\"><script>alert(1)</script>'";
    let item = EmailListItem {
        id: malicious_id.to_string(),
        subject: "Untrusted ID".to_string(),
        from: Some("sender@example.com".to_string()),
        to: vec!["recipient@example.com".to_string()],
        cc: Vec::new(),
        bcc: Vec::new(),
        reply_to: None,
        sent_at: None,
        text_body: None,
        html_body: None,
        headers: Vec::new(),
        provider_options: Vec::new(),
        attachments: Vec::new(),
    };

    let html = core::render_index(&[item], None, None);

    assert!(html.contains(
        r#"data-id="../admin&quot; onclick=&quot;x&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;&#x27;""#
    ));
    assert!(!html.contains("<script>alert(1)</script>"));
    assert!(!html.contains("onclick=\"selectEmail("));
    assert!(html.contains("addEventListener('click'"));
    assert!(html.contains("function isValidEmailId(id)"));
    assert!(html.contains("function isValidAttachmentIndex(index)"));
    assert!(html.contains("if (!isValidEmailId(id))"));
    assert!(html.contains("fetch(`${basePath}/${encodeURIComponent(id)}`)"));
    assert!(html.contains("if (!email || !isValidEmailId(email.id))"));
    assert!(html.contains("const htmlUrl = escapeHtml(`${basePath}/${encodedId}/html`);"));
    assert!(html.contains(
        "const attachmentUrl = escapeHtml(`${basePath}/${encodedId}/attachments/${att.index}`);"
    ));
    assert!(!html.contains("fetch(`${basePath}/${id}`)"));
    assert!(!html.contains("src=\"${basePath}/${emailId}/html\""));
    assert!(!html.contains("href=\"${basePath}/${email.id}/attachments/${att.index}\""));
}

#[test]
fn render_index_empty_and_singular_message_counts() {
    let empty_html = core::render_index(&[], None, None);
    assert!(empty_html.contains("No emails yet"));
    assert!(empty_html.contains("0 messages"));

    let storage = MemoryStorage::new();
    storage.push(Email::new().subject("Solo"));
    let single_html = core::render_index(&core::list_emails(&storage), None, None);
    assert!(!single_html.contains("No emails yet"));
    assert!(single_html.contains("1 message<"));
}

#[test]
fn render_index_applies_and_escapes_csp_nonces() {
    let config = PreviewConfig {
        script_nonce: Some("script\"nonce<1>".to_string()),
        style_nonce: Some("style'nonce&2".to_string()),
    };

    let html = core::render_index(
        &[],
        config.script_nonce.as_deref(),
        config.style_nonce.as_deref(),
    );

    assert!(html.contains(r#"<style nonce="style&#x27;nonce&amp;2">"#));
    assert!(html.contains(r#"<script nonce="script&quot;nonce&lt;1&gt;">"#));
}

// ============================================================================
// Retrieval, Deletion & Clearing Tests
// ============================================================================

#[test]
fn get_delete_and_clear_emails_manage_storage() {
    let storage = create_test_storage();
    let all = core::list_emails(&storage);
    let first_id = all[0].id.clone();
    let second_id = all[1].id.clone();

    let fetched = core::get_email(&storage, &first_id).unwrap();
    assert_eq!(fetched.subject, all[0].subject);
    assert!(core::get_email(&storage, "nonexistent-id").is_none());

    assert!(core::delete_email(&storage, &first_id));
    assert!(!core::delete_email(&storage, &first_id));
    assert!(core::get_email(&storage, &first_id).is_none());
    assert!(core::get_email(&storage, &second_id).is_some());

    core::clear_emails(&storage);
    assert!(core::list_emails(&storage).is_empty());
}

// ============================================================================
// HTML Body & CID Inline Rewriting Tests
// ============================================================================

#[test]
fn get_email_html_rewrites_cid_references_for_content_id_and_filename() {
    let storage = MemoryStorage::new();
    let email = Email::new()
        .subject("Inline images")
        .html_body(
            r#"<img src="cid:company-logo"><img src="cid:badge.png"><img src="cid:unknown">"#,
        )
        .attachment(
            Attachment::from_bytes("logo.png", vec![1, 2, 3])
                .inline()
                .content_id("company-logo"),
        )
        .attachment(Attachment::from_bytes("badge.png", vec![4, 5, 6]).inline());

    let id = storage.push(email);
    let html = core::get_email_html(&storage, &id).unwrap();

    assert_eq!(
        html,
        format!(
            r#"<img src="{id}/attachments/0"><img src="{id}/attachments/1"><img src="cid:unknown">"#
        )
    );
}

#[test]
fn get_email_html_returns_none_for_missing_email_or_text_only_email() {
    let storage = MemoryStorage::new();
    let text_only_id = storage.push(Email::new().subject("Text").text_body("Plain only"));

    assert!(core::get_email_html(&storage, &text_only_id).is_none());
    assert!(core::get_email_html(&storage, "nonexistent-id").is_none());
}

// ============================================================================
// Attachment Retrieval, Safe Media Type & Content-Disposition Escaping Tests
// ============================================================================

#[test]
fn content_disposition_escapes_quotes_backslashes_and_strips_controls() {
    assert_eq!(
        core::content_disposition_attachment("draft\\report\"\r\n\0.txt"),
        r#"attachment; filename="draft\\report\".txt""#
    );
    assert_eq!(
        core::content_disposition_attachment("file.png"),
        r#"attachment; filename="file.png""#
    );
}

#[test]
fn safe_content_type_falls_back_on_control_characters_empty_or_non_ascii() {
    assert_eq!(core::safe_content_type("image/png"), "image/png");
    assert_eq!(
        core::safe_content_type("text/plain; charset=utf-8"),
        "text/plain; charset=utf-8"
    );
    assert_eq!(
        core::safe_content_type("text/plain\r\nX-Injected: yes"),
        "application/octet-stream"
    );
    assert_eq!(
        core::safe_content_type("text/plain\r\n"),
        "application/octet-stream"
    );
    assert_eq!(
        core::safe_content_type("text/plain\0"),
        "application/octet-stream"
    );
    assert_eq!(core::safe_content_type(""), "application/octet-stream");
    assert_eq!(
        core::safe_content_type("text/pláin"),
        "application/octet-stream"
    );

    let storage = MemoryStorage::new();
    let id = storage.push(
        Email::new().attachment(
            Attachment::from_bytes("evil.txt", b"data".to_vec())
                .content_type("text/plain\r\nSet-Cookie: a=b"),
        ),
    );
    let attachment = core::get_attachment(&storage, &id, 0).unwrap();
    assert_eq!(attachment.safe_content_type(), "application/octet-stream");
}

#[test]
fn get_attachment_returns_data_and_distinguishes_missing_from_unreadable() {
    let storage = MemoryStorage::new();
    let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::write(&path, b"lazy attachment").unwrap();
    let lazy = Attachment::from_path_lazy(&path).unwrap();
    std::fs::remove_file(&path).unwrap();

    let id = storage.push(
        Email::new()
            .attachment(
                Attachment::from_bytes("file.png", b"fake png data".to_vec())
                    .content_type("image/png"),
            )
            .attachment(lazy),
    );

    let attachment = core::get_attachment(&storage, &id, 0).unwrap();
    assert_eq!(attachment.filename, "file.png");
    assert_eq!(attachment.content_type, "image/png");
    assert_eq!(attachment.safe_content_type(), "image/png");
    assert_eq!(attachment.data, b"fake png data");

    assert!(matches!(
        core::get_attachment(&storage, &id, 1),
        Err(AttachmentError::Read(MailError::AttachmentFileNotFound(_)))
    ));
    assert!(matches!(
        core::get_attachment(&storage, &id, 99),
        Err(AttachmentError::NotFound)
    ));
    assert!(matches!(
        core::get_attachment(&storage, "missing-email", 0),
        Err(AttachmentError::NotFound)
    ));
}
