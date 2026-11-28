//! Integration tests for public field accessors.

use missive::{Address, Attachment, AttachmentType, Email, PreparedEmail};

#[test]
fn address_exposes_read_only_accessors() {
    let address = Address::with_name("Alice", "alice@example.com");

    assert_eq!(address.email(), "alice@example.com");
    assert_eq!(address.display_name(), Some("Alice"));
}

#[test]
fn attachment_exposes_read_only_accessors() {
    let attachment = Attachment::from_bytes("report.pdf", b"PDF".to_vec())
        .content_type("application/pdf")
        .inline()
        .content_id("report")
        .header("X-Attachment-Id", "123");

    assert_eq!(attachment.filename(), "report.pdf");
    assert_eq!(attachment.mime_type(), "application/pdf");
    assert_eq!(attachment.data(), b"PDF");
    assert_eq!(attachment.path(), None);
    assert_eq!(attachment.disposition(), AttachmentType::Inline);
    assert_eq!(attachment.inline_content_id(), Some("report"));
    assert_eq!(
        attachment.headers(),
        &[("X-Attachment-Id".to_string(), "123".to_string())]
    );
}

#[test]
fn email_exposes_read_only_accessors() {
    let email = Email::new()
        .from(("Alice", "alice@example.com"))
        .to("bob@example.com")
        .cc("carol@example.com")
        .bcc("dave@example.com")
        .reply_to("reply@example.com")
        .subject("Welcome")
        .text_body("hello")
        .html_body("<p>hello</p>")
        .attachment(Attachment::from_bytes("report.pdf", b"PDF".to_vec()))
        .header("X-Test", "1")
        .assign("user_id", 42)
        .put_private("trace_id", "abc")
        .provider_option("tag", "welcome");

    assert_eq!(email.from_address().unwrap().email(), "alice@example.com");
    assert_eq!(email.to_addresses()[0].email(), "bob@example.com");
    assert_eq!(email.cc_addresses()[0].email(), "carol@example.com");
    assert_eq!(email.bcc_addresses()[0].email(), "dave@example.com");
    assert_eq!(email.reply_to_addresses()[0].email(), "reply@example.com");
    assert_eq!(email.subject_line(), "Welcome");
    assert_eq!(email.text_body_content(), Some("hello"));
    assert_eq!(email.html_body_content(), Some("<p>hello</p>"));
    assert_eq!(email.attachments()[0].filename(), "report.pdf");
    assert_eq!(email.headers(), &[("X-Test".to_string(), "1".to_string())]);
    assert_eq!(email.header_value("x-test"), Some("1"));
    assert_eq!(email.header_values("X-TEST").collect::<Vec<_>>(), vec!["1"]);
    assert_eq!(
        email.assigns().get("user_id").and_then(|v| v.as_i64()),
        Some(42)
    );
    assert_eq!(
        email.private().get("trace_id").and_then(|v| v.as_str()),
        Some("abc")
    );
    assert_eq!(
        email.provider_options().get("tag").and_then(|v| v.as_str()),
        Some("welcome")
    );
}

#[test]
fn prepared_email_exposes_direct_read_only_accessors() {
    let email = Email::new()
        .from(("Alice", "alice@example.com"))
        .to("bob@example.com")
        .cc("carol@example.com")
        .bcc("dave@example.com")
        .reply_to("reply@example.com")
        .subject("Welcome")
        .text_body("hello")
        .html_body("<p>hello</p>")
        .attachment(Attachment::from_bytes("report.pdf", b"PDF".to_vec()))
        .attachment(Attachment::from_bytes("logo.png", b"PNG".to_vec()).inline())
        .header("X-Test", "1")
        .header("x-test", "2")
        .assign("user_id", 42)
        .put_private("trace_id", "abc")
        .provider_option("tag", "welcome");

    let prepared = PreparedEmail::new(email).unwrap();

    assert_eq!(
        prepared.from_address().map(Address::email),
        Some("alice@example.com")
    );
    assert_eq!(prepared.to_addresses()[0].email(), "bob@example.com");
    assert_eq!(prepared.cc_addresses()[0].email(), "carol@example.com");
    assert_eq!(prepared.bcc_addresses()[0].email(), "dave@example.com");
    assert_eq!(
        prepared.reply_to_addresses()[0].email(),
        "reply@example.com"
    );
    assert_eq!(prepared.subject_line(), "Welcome");
    assert_eq!(prepared.text_body_content(), Some("hello"));
    assert_eq!(prepared.html_body_content(), Some("<p>hello</p>"));
    assert!(prepared.has_attachments());
    assert_eq!(prepared.attachments().len(), 2);
    assert_eq!(prepared.regular_attachments().len(), 1);
    assert_eq!(prepared.inline_attachments().len(), 1);
    assert_eq!(
        prepared.headers(),
        &[
            ("X-Test".to_string(), "1".to_string()),
            ("x-test".to_string(), "2".to_string()),
        ]
    );
    assert_eq!(prepared.header_value("X-TEST"), Some("1"));
    assert_eq!(
        prepared.header_values("X-TEST").collect::<Vec<_>>(),
        vec!["1", "2"]
    );
    assert_eq!(
        prepared.assigns().get("user_id").and_then(|v| v.as_i64()),
        Some(42)
    );
    assert_eq!(
        prepared.private().get("trace_id").and_then(|v| v.as_str()),
        Some("abc")
    );
    assert_eq!(
        prepared
            .provider_options()
            .get("tag")
            .and_then(|v| v.as_str()),
        Some("welcome")
    );
    assert_eq!(prepared.all_recipients().len(), 3);
    assert_eq!(prepared.unique_recipients().len(), 3);
    assert_eq!(prepared.as_email().subject_line(), "Welcome");
    assert_eq!(prepared.into_inner().subject_line(), "Welcome");
}
