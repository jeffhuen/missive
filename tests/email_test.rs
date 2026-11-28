//! Email struct tests.
//!
//! Ported from Swoosh's email_test.exs

use missive::{Address, Email};
use serde_json::json;

// ============================================================================
// Constructor Tests
// ============================================================================

#[test]
fn new_creates_empty_email() {
    let email = Email::new();
    assert!(email.from_address().is_none());
    assert!(email.to_addresses().is_empty());
    assert!(email.subject_line().is_empty());
    assert!(email.html_body_content().is_none());
    assert!(email.text_body_content().is_none());
}

// ============================================================================
// From Tests
// ============================================================================

#[test]
fn from_sets_sender_from_string() {
    let email = Email::new().from("tony.stark@example.com");
    let from = email.from_address().unwrap();
    assert_eq!(from.email(), "tony.stark@example.com");
    assert!(from.display_name().is_none());
}

#[test]
fn from_sets_sender_from_tuple() {
    let email = Email::new().from(("Steve Rogers", "steve.rogers@example.com"));
    let from = email.from_address().unwrap();
    assert_eq!(from.email(), "steve.rogers@example.com");
    assert_eq!(from.display_name(), Some("Steve Rogers"));
}

#[test]
fn from_replaces_previous_sender() {
    let email = Email::new()
        .from("tony.stark@example.com")
        .from(("Steve Rogers", "steve.rogers@example.com"));
    let from = email.from_address().unwrap();
    assert_eq!(from.email(), "steve.rogers@example.com");
}

// ============================================================================
// Subject Tests
// ============================================================================

#[test]
fn subject_sets_subject() {
    let email = Email::new().subject("Hello, Avengers!");
    assert_eq!(email.subject_line(), "Hello, Avengers!");
}

#[test]
fn subject_replaces_previous_subject() {
    let email = Email::new()
        .subject("Hello, Avengers!")
        .subject("Welcome, I am Jarvis");
    assert_eq!(email.subject_line(), "Welcome, I am Jarvis");
}

// ============================================================================
// Body Tests
// ============================================================================

#[test]
fn html_body_sets_html_body() {
    let email = Email::new().html_body("<h1>Hello, Avengers!</h1>");
    assert_eq!(email.html_body_content(), Some("<h1>Hello, Avengers!</h1>"));
}

#[test]
fn html_body_replaces_previous_html_body() {
    let email = Email::new()
        .html_body("<h1>Hello, Avengers!</h1>")
        .html_body("<h1>Welcome, I am Jarvis</h1>");
    assert_eq!(
        email.html_body_content(),
        Some("<h1>Welcome, I am Jarvis</h1>")
    );
}

#[test]
fn text_body_sets_text_body() {
    let email = Email::new().text_body("Hello, Avengers!");
    assert_eq!(email.text_body_content(), Some("Hello, Avengers!"));
}

#[test]
fn text_body_replaces_previous_text_body() {
    let email = Email::new()
        .text_body("Hello, Avengers!")
        .text_body("Welcome, I am Jarvis");
    assert_eq!(email.text_body_content(), Some("Welcome, I am Jarvis"));
}

// ============================================================================
// Reply-To Tests
// ============================================================================

#[test]
fn reply_to_sets_reply_to_from_string() {
    let email = Email::new().reply_to("welcome.avengers@example.com");
    assert_eq!(email.reply_to_addresses().len(), 1);
    assert_eq!(
        email.reply_to_addresses()[0].email(),
        "welcome.avengers@example.com"
    );
}

#[test]
fn reply_to_sets_reply_to_from_tuple() {
    let email = Email::new().reply_to(("Jarvis Assist", "help.jarvis@example.com"));
    assert_eq!(email.reply_to_addresses().len(), 1);
    assert_eq!(
        email.reply_to_addresses()[0].email(),
        "help.jarvis@example.com"
    );
    assert_eq!(
        email.reply_to_addresses()[0].display_name(),
        Some("Jarvis Assist")
    );
}

// ============================================================================
// To Tests
// ============================================================================

#[test]
fn to_adds_recipient() {
    let email = Email::new().to("tony.stark@example.com");
    assert_eq!(email.to_addresses().len(), 1);
    assert_eq!(email.to_addresses()[0].email(), "tony.stark@example.com");
}

#[test]
fn to_adds_multiple_recipients() {
    let email = Email::new()
        .to("tony.stark@example.com")
        .to(("Steve Rogers", "steve.rogers@example.com"));

    assert_eq!(email.to_addresses().len(), 2);
    assert_eq!(email.to_addresses()[0].email(), "tony.stark@example.com");
    assert_eq!(email.to_addresses()[1].email(), "steve.rogers@example.com");
    assert_eq!(email.to_addresses()[1].display_name(), Some("Steve Rogers"));
}

#[test]
fn to_adds_recipient_with_name() {
    let email = Email::new().to(("Thor Odinson", "thor.odinson@example.com"));
    assert_eq!(email.to_addresses()[0].email(), "thor.odinson@example.com");
    assert_eq!(email.to_addresses()[0].display_name(), Some("Thor Odinson"));
}

// ============================================================================
// CC Tests
// ============================================================================

#[test]
fn cc_adds_recipient() {
    let email = Email::new().cc("natasha.romanoff@example.com");
    assert_eq!(email.cc_addresses().len(), 1);
    assert_eq!(
        email.cc_addresses()[0].email(),
        "natasha.romanoff@example.com"
    );
}

#[test]
fn cc_adds_multiple_recipients() {
    let email = Email::new()
        .cc("natasha.romanoff@example.com")
        .cc(("Steve Rogers", "steve.rogers@example.com"));

    assert_eq!(email.cc_addresses().len(), 2);
    assert_eq!(
        email.cc_addresses()[0].email(),
        "natasha.romanoff@example.com"
    );
    assert_eq!(email.cc_addresses()[1].email(), "steve.rogers@example.com");
}

// ============================================================================
// BCC Tests
// ============================================================================

#[test]
fn bcc_adds_recipient() {
    let email = Email::new().bcc("loki.odinson@example.com");
    assert_eq!(email.bcc_addresses().len(), 1);
    assert_eq!(email.bcc_addresses()[0].email(), "loki.odinson@example.com");
}

#[test]
fn bcc_adds_multiple_recipients() {
    let email = Email::new()
        .bcc("loki.odinson@example.com")
        .bcc(("Bruce Banner", "hulk.smash@example.com"));

    assert_eq!(email.bcc_addresses().len(), 2);
    assert_eq!(email.bcc_addresses()[0].email(), "loki.odinson@example.com");
    assert_eq!(email.bcc_addresses()[1].email(), "hulk.smash@example.com");
}

// ============================================================================
// Header Tests
// ============================================================================

#[test]
fn header_adds_header() {
    let email = Email::new().header("X-Accept-Language", "en");
    assert_eq!(
        email.headers(),
        &[("X-Accept-Language".to_string(), "en".to_string())]
    );
    assert_eq!(email.header_value("x-accept-language"), Some("en"));
}

#[test]
fn header_adds_multiple_headers_in_insertion_order() {
    let email = Email::new()
        .header("X-Z-First", "1")
        .header("X-Accept-Language", "en")
        .header("X-Mailer", "missive");

    assert_eq!(
        email.headers(),
        &[
            ("X-Z-First".to_string(), "1".to_string()),
            ("X-Accept-Language".to_string(), "en".to_string()),
            ("X-Mailer".to_string(), "missive".to_string()),
        ]
    );
    assert_eq!(email.header_value("X-Accept-Language"), Some("en"));
    assert_eq!(email.header_value("X-Mailer"), Some("missive"));
}

#[test]
fn header_appends_duplicate_headers_preserving_case_and_order() {
    let email = Email::new()
        .header("Comments", "first comment")
        .header("X-Tag", "first")
        .header("comments", "second comment")
        .header("X-TAG", "second")
        .header("X-Tag", "third");

    assert_eq!(
        email.headers(),
        &[
            ("Comments".to_string(), "first comment".to_string()),
            ("X-Tag".to_string(), "first".to_string()),
            ("comments".to_string(), "second comment".to_string()),
            ("X-TAG".to_string(), "second".to_string()),
            ("X-Tag".to_string(), "third".to_string()),
        ]
    );
    assert_eq!(email.header_value("COMMENTS"), Some("first comment"));
    assert_eq!(
        email.header_values("comments").collect::<Vec<_>>(),
        vec!["first comment", "second comment"]
    );
    assert_eq!(email.header_value("x-tag"), Some("first"));
    assert_eq!(
        email.header_values("X-Tag").collect::<Vec<_>>(),
        vec!["first", "second", "third"]
    );
    assert_eq!(email.header_value("X-Missing"), None);
    assert!(email.header_values("X-Missing").next().is_none());
}

#[test]
fn replace_header_removes_case_insensitive_matches_and_appends() {
    let email = Email::new()
        .header("X-Mailer", "old-mailer")
        .header("X-Keep", "stay")
        .header("x-mailer", "older-mailer")
        .replace_header("X-Mailer", "missive");

    assert_eq!(
        email.headers(),
        &[
            ("X-Keep".to_string(), "stay".to_string()),
            ("X-Mailer".to_string(), "missive".to_string()),
        ]
    );
    assert_eq!(email.header_value("x-mailer"), Some("missive"));
    assert_eq!(
        email.header_values("X-Mailer").collect::<Vec<_>>(),
        vec!["missive"]
    );
}

#[test]
fn email_serde_preserves_duplicate_headers_and_defaults_when_omitted() {
    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .header("X-Z", "1")
        .header("X-Tag", "first")
        .header("x-tag", "second");

    let serialized = serde_json::to_string(&email).unwrap();
    let round_tripped: Email = serde_json::from_str(&serialized).unwrap();
    assert_eq!(round_tripped.headers(), email.headers());

    let mut value = serde_json::to_value(&email).unwrap();
    value.as_object_mut().unwrap().remove("headers");
    let without_headers: Email = serde_json::from_value(value).unwrap();
    assert!(without_headers.headers().is_empty());
}

// ============================================================================
// Private Data Tests
// ============================================================================

#[test]
fn put_private_adds_private_data() {
    let email = Email::new().put_private("phoenix_layout", json!(false));
    assert_eq!(email.private().get("phoenix_layout"), Some(&json!(false)));
}

#[test]
fn put_private_adds_multiple_private_data() {
    let email = Email::new()
        .put_private("key1", json!("value1"))
        .put_private("key2", json!(42));

    assert_eq!(email.private().get("key1"), Some(&json!("value1")));
    assert_eq!(email.private().get("key2"), Some(&json!(42)));
}

// ============================================================================
// Provider Options Tests
// ============================================================================

#[test]
fn provider_option_adds_option() {
    let email = Email::new().provider_option("tag", "welcome");
    assert_eq!(email.provider_options().get("tag"), Some(&json!("welcome")));
}

#[test]
fn provider_option_adds_complex_option() {
    let email = Email::new().provider_option(
        "tags",
        json!([{"name": "category", "value": "confirm_email"}]),
    );
    assert_eq!(
        email.provider_options().get("tags"),
        Some(&json!([{"name": "category", "value": "confirm_email"}]))
    );
}

// ============================================================================
// Assign Tests
// ============================================================================

#[test]
fn assign_adds_template_variable() {
    let email = Email::new()
        .assign("name", "Tony Stark")
        .assign("team", "Avengers");

    assert_eq!(email.assigns().get("name"), Some(&json!("Tony Stark")));
    assert_eq!(email.assigns().get("team"), Some(&json!("Avengers")));
}

// ============================================================================
// Validation Tests
// ============================================================================

#[test]
fn is_valid_returns_true_for_complete_email() {
    let email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello")
        .text_body("Hi there");

    assert!(email.is_valid());
}

#[test]
fn is_valid_returns_false_without_from() {
    let email = Email::new()
        .to("steve.rogers@example.com")
        .subject("Hello")
        .text_body("Hi there");

    assert!(!email.is_valid());
}

#[test]
fn is_valid_returns_false_without_to() {
    let email = Email::new()
        .from("tony.stark@example.com")
        .subject("Hello")
        .text_body("Hi there");

    assert!(!email.is_valid());
}

// ============================================================================
// Address Formatting Tests
// ============================================================================

#[test]
fn address_formatted_without_name() {
    let addr = Address::new("tony.stark@example.com");
    assert_eq!(addr.formatted(), "tony.stark@example.com");
}

#[test]
fn address_formatted_with_name() {
    let addr = Address::with_name("Tony Stark", "tony.stark@example.com");
    assert_eq!(addr.formatted(), "Tony Stark <tony.stark@example.com>");
}

#[test]
fn address_formatted_rfc5322_escapes_special_chars() {
    let addr = Address::with_name("Stark, Tony", "tony.stark@example.com");
    assert_eq!(
        addr.formatted_rfc5322(),
        "\"Stark, Tony\" <tony.stark@example.com>"
    );
}

// ============================================================================
// PreparedEmail Validation Boundary Tests
// ============================================================================

#[test]
fn address_try_from_and_from_str_validate_through_public_api() {
    use missive::MailError;

    let parsed: Address = "tony.stark@example.com".parse().unwrap();
    assert_eq!(parsed.email(), "tony.stark@example.com");

    let from_ref = Address::try_from("user@例え.jp").unwrap();
    assert_eq!(from_ref.to_ascii().unwrap(), "user@xn--r8jz45g.jp");

    let from_owned = Address::try_from("steve.rogers@example.com".to_string()).unwrap();
    assert_eq!(from_owned.email(), "steve.rogers@example.com");

    let err = Address::try_from("secret-user@").unwrap_err();
    assert!(matches!(err, MailError::InvalidAddress(_)));
    assert!(!err.to_string().contains("secret-user"));
}

#[test]
fn prepared_email_rejects_invalid_address_and_header_injection() {
    use missive::{Attachment, MailError, PreparedEmail};

    let invalid_addr = Email::new()
        .from("not-an-email")
        .to("steve.rogers@example.com");
    assert!(!invalid_addr.is_valid());
    assert!(matches!(
        PreparedEmail::new(invalid_addr),
        Err(MailError::InvalidAddress(_))
    ));

    let crlf_name = Email::new()
        .from(("Tony\r\nBcc: evil@example.com", "tony.stark@example.com"))
        .to("steve.rogers@example.com");
    assert!(!crlf_name.is_valid());
    assert!(matches!(
        PreparedEmail::new(crlf_name),
        Err(MailError::BuildError(_))
    ));

    let crlf_subject = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello\r\nBcc: evil@example.com");
    assert!(!crlf_subject.is_valid());
    assert!(matches!(
        PreparedEmail::new(crlf_subject),
        Err(MailError::BuildError(_))
    ));

    let bad_header = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .header("X-Bad\r\nHeader", "value");
    assert!(!bad_header.is_valid());
    assert!(matches!(
        PreparedEmail::new(bad_header),
        Err(MailError::BuildError(_))
    ));

    let bad_attachment = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .attachment(Attachment::from_bytes(
            "report.pdf\r\nEvil: 1",
            b"content".to_vec(),
        ));
    assert!(!bad_attachment.is_valid());
    assert!(matches!(
        PreparedEmail::new(bad_attachment),
        Err(MailError::BuildError(_))
    ));
}

#[test]
fn prepared_email_deserialization_rejects_crlf_headers_and_invalid_addresses() {
    use missive::PreparedEmail;

    let crlf_header_email = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .header("X-Bad\r\nBcc: evil@example.com", "1");
    let json = json!({ "email": crlf_header_email }).to_string();
    assert!(serde_json::from_str::<PreparedEmail>(&json).is_err());

    let invalid_address_email = Email::new()
        .from("not-an-email")
        .to("steve.rogers@example.com");
    let json = json!({ "email": invalid_address_email }).to_string();
    assert!(serde_json::from_str::<PreparedEmail>(&json).is_err());

    let valid_email = Email::new()
        .from("\"Tony Stark\"@example.com")
        .to("steve.rogers@example.com")
        .subject("Valid");
    let json = json!({ "email": valid_email }).to_string();
    let prepared: PreparedEmail = serde_json::from_str(&json).unwrap();
    assert_eq!(prepared.subject_line(), "Valid");
}

#[cfg(feature = "local")]
#[tokio::test]
async fn local_mailer_rejects_invalid_addresses_and_header_injection() {
    use missive::providers::LocalMailer;
    use missive::{MailError, Mailer};

    let mailer = LocalMailer::new();

    let bad_to = Email::new()
        .from("tony.stark@example.com")
        .to("not-a-valid-address")
        .subject("Hello");
    assert!(matches!(
        mailer.deliver(&bad_to).await,
        Err(MailError::InvalidAddress(_))
    ));

    let bad_subject = Email::new()
        .from("tony.stark@example.com")
        .to("steve.rogers@example.com")
        .subject("Hello\r\nBcc: evil@example.com");
    assert!(matches!(
        mailer.deliver(&bad_subject).await,
        Err(MailError::BuildError(_))
    ));

    assert_eq!(mailer.email_count(), 0);
}

#[cfg(all(feature = "brevo", feature = "sendgrid"))]
#[tokio::test]
async fn custom_external_mailer_enforces_prepared_email_provider_scope() {
    use async_trait::async_trait;
    use missive::providers::{BrevoMailer, SendGridMailer};
    use missive::{DeliveryResult, MailError, Mailer, PreparedEmail};
    use serde_json::json;

    struct CustomMailer;

    #[cfg_attr(
        all(target_family = "wasm", target_os = "unknown"),
        async_trait(?Send)
    )]
    #[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
    impl Mailer for CustomMailer {
        async fn deliver_prepared(
            &self,
            email: &PreparedEmail,
        ) -> Result<DeliveryResult, MailError> {
            email.ensure_provider(self.provider_name())?;
            Ok(DeliveryResult::new("custom-ok"))
        }

        fn provider_name(&self) -> &'static str {
            "custom"
        }
    }

    let custom = CustomMailer;

    // Standard unscoped PreparedEmail is accepted
    let standard = PreparedEmail::new(
        Email::new()
            .from("sender@example.com")
            .to("recipient@example.com")
            .subject("Standard"),
    )
    .unwrap();
    assert_eq!(standard.provider_scope(), None);
    assert!(custom.deliver_prepared(&standard).await.is_ok());

    // Brevo TEMPLATE-scoped PreparedEmail is rejected on direct and batch dispatch
    let brevo = BrevoMailer::new("test-key");
    let brevo_prepared = brevo
        .prepare_email(
            Email::new()
                .from(("", "TEMPLATE"))
                .to("recipient@example.com")
                .provider_option("template_id", 1),
            None,
        )
        .unwrap();
    assert_eq!(brevo_prepared.provider_scope(), Some("brevo"));
    assert!(matches!(
        custom.deliver_prepared(&brevo_prepared).await,
        Err(MailError::BuildError(msg)) if msg.contains("brevo") && msg.contains("custom")
    ));
    assert!(matches!(
        custom
            .deliver_many_prepared(std::slice::from_ref(&brevo_prepared))
            .await,
        Err(MailError::BuildError(msg)) if msg.contains("brevo") && msg.contains("custom")
    ));

    // SendGrid personalization-only PreparedEmail is rejected on direct and batch dispatch
    let sendgrid = SendGridMailer::new("SG.test-key");
    let sg_prepared = sendgrid
        .prepare_email(
            Email::new()
                .from("sender@example.com")
                .subject("Custom")
                .provider_option(
                    "personalizations",
                    json!([{"to": [{"email": "recipient@example.com"}]}]),
                ),
            None,
        )
        .unwrap();
    assert_eq!(sg_prepared.provider_scope(), Some("sendgrid"));
    assert!(matches!(
        custom.deliver_prepared(&sg_prepared).await,
        Err(MailError::BuildError(msg)) if msg.contains("sendgrid") && msg.contains("custom")
    ));
    assert!(matches!(
        custom
            .deliver_many_prepared(std::slice::from_ref(&sg_prepared))
            .await,
        Err(MailError::BuildError(msg)) if msg.contains("sendgrid") && msg.contains("custom")
    ));

    // A custom Mailer that overrides validate_batch (e.g. checking only attachments)
    // and uses the default deliver_many_prepared must still reject a mixed batch
    // containing a foreign-scoped email BEFORE sending any earlier valid email.
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct CustomBatchOverrideMailer {
        sent: AtomicUsize,
    }

    #[cfg_attr(
        all(target_family = "wasm", target_os = "unknown"),
        async_trait(?Send)
    )]
    #[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
    impl Mailer for CustomBatchOverrideMailer {
        fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
            for email in emails {
                if !email.attachments().is_empty() {
                    return Err(MailError::UnsupportedFeature("no attachments".into()));
                }
            }
            Ok(())
        }

        async fn deliver_prepared(
            &self,
            email: &PreparedEmail,
        ) -> Result<DeliveryResult, MailError> {
            email.ensure_provider(self.provider_name())?;
            self.sent.fetch_add(1, Ordering::SeqCst);
            Ok(DeliveryResult::new("custom-batch-ok"))
        }

        fn provider_name(&self) -> &'static str {
            "custom-batch"
        }
    }

    let custom_batch = CustomBatchOverrideMailer {
        sent: AtomicUsize::new(0),
    };
    let mixed_batch = vec![standard.clone(), brevo_prepared.clone()];
    assert!(matches!(
        custom_batch.deliver_many_prepared(&mixed_batch).await,
        Err(MailError::BuildError(msg)) if msg.contains("brevo") && msg.contains("custom-batch")
    ));
    assert_eq!(custom_batch.sent.load(Ordering::SeqCst), 0);
}

// ============================================================================
// Duplicate-Recipient Delivery Semantics Tests
// ============================================================================

#[test]
fn unique_recipients_deduplicates_across_to_cc_and_bcc_with_precedence() {
    use missive::PreparedEmail;

    let email = Email::new()
        .from("sender@example.com")
        .to(("Alice To", "alice@example.com"))
        .cc(("Alice CC", "alice@example.com"))
        .cc(("Bob CC", "bob@example.com"))
        .bcc(("Alice BCC", "alice@example.com"))
        .bcc(("Bob BCC", "bob@example.com"))
        .bcc("carol@example.com");

    // Raw configured list keeps all 6 entries
    assert_eq!(email.all_recipients().len(), 6);

    // Unique delivery list keeps first occurrence in To > Cc > Bcc order
    let expected = vec![
        (Some("Alice To"), "alice@example.com"),
        (Some("Bob CC"), "bob@example.com"),
        (None, "carol@example.com"),
    ];
    let unique: Vec<(Option<&str>, &str)> = email
        .unique_recipients()
        .into_iter()
        .map(|addr| (addr.display_name(), addr.email()))
        .collect();
    assert_eq!(unique, expected);

    let prepared = PreparedEmail::new(email).unwrap();
    let prepared_unique: Vec<(Option<&str>, &str)> = prepared
        .unique_recipients()
        .into_iter()
        .map(|addr| (addr.display_name(), addr.email()))
        .collect();
    assert_eq!(prepared_unique, expected);
}

#[test]
fn unique_recipients_matches_domain_case_and_idn_while_preserving_local_part_case() {
    let email = Email::new()
        .from("sender@example.com")
        .to("alice@Example.COM")
        .to("Alice@example.com")
        .to("user@例え.jp")
        .cc("alice@example.com")
        .cc("user@xn--r8jz45g.jp")
        .cc("User@xn--r8jz45g.jp")
        .bcc("Alice@EXAMPLE.COM")
        .bcc("user@XN--R8JZ45G.JP");

    let unique: Vec<&str> = email
        .unique_recipients()
        .into_iter()
        .map(Address::email)
        .collect();
    assert_eq!(
        unique,
        vec![
            "alice@Example.COM",
            "Alice@example.com",
            "user@例え.jp",
            "User@xn--r8jz45g.jp",
        ]
    );
}

#[test]
fn quoted_local_part_with_at_works_with_prepared_email_and_unique_recipients() {
    use missive::PreparedEmail;

    let parsed = Address::parse("\"team@ops\"@example.com").unwrap();
    assert_eq!(parsed.email(), "\"team@ops\"@example.com");
    assert_eq!(parsed.to_ascii().unwrap(), "\"team@ops\"@example.com");

    let upper = Address::parse("\"team@ops\"@Example.COM").unwrap();
    assert_eq!(upper.to_ascii().unwrap(), "\"team@ops\"@example.com");

    let idn = Address::parse("\"team@ops\"@例え.jp").unwrap();
    assert_eq!(idn.to_ascii().unwrap(), "\"team@ops\"@xn--r8jz45g.jp");

    let email = Email::new()
        .from("\"sender@hq\"@example.com")
        .to("\"team@ops\"@example.com")
        .to("\"Team@ops\"@example.com")
        .cc("\"team@ops\"@Example.COM")
        .bcc("\"team@ops\"@例え.jp")
        .bcc("\"team@ops\"@xn--r8jz45g.jp")
        .subject("Quoted local part with at")
        .text_body("Hello");

    let expected = vec![
        "\"team@ops\"@example.com",
        "\"Team@ops\"@example.com",
        "\"team@ops\"@例え.jp",
    ];
    let unique: Vec<&str> = email
        .unique_recipients()
        .into_iter()
        .map(Address::email)
        .collect();
    assert_eq!(unique, expected);

    let prepared = PreparedEmail::new(email).unwrap();
    let prepared_unique: Vec<&str> = prepared
        .unique_recipients()
        .into_iter()
        .map(Address::email)
        .collect();
    assert_eq!(prepared_unique, expected);
}

// ============================================================================
// Debug Redaction Tests
// ============================================================================

#[test]
fn prepared_email_and_prepare_context_debug_emit_only_non_sensitive_metadata() {
    use missive::{Attachment, PrepareContext, PreparedEmail};

    let email = Email::new()
        .from("sender@example.com")
        .to("alice@example.com")
        .cc("bob@example.com")
        .bcc("carol@example.com")
        .reply_to("reply@example.com")
        .subject("Secret Reset Code 987654")
        .text_body("Reset link: https://example.com/reset?token=body_secret_text")
        .html_body("<a href=\"https://example.com/reset?token=body_secret_html\">Reset</a>")
        .header("X-Secret-Header", "header_secret_val")
        .attachment(Attachment::from_bytes(
            "secret-invoice.pdf",
            b"pdf-bytes".to_vec(),
        ))
        .provider_option("security_token", "aws_session_secret_123")
        .provider_option("configuration_set_name", "my-secret-config-set");

    let prepared = PreparedEmail::new(email.clone()).unwrap();
    let ctx = PrepareContext::new(email, Some(Address::new("default@example.com")));

    let prepared_debug = format!("{prepared:?}");
    let ctx_debug = format!("{ctx:?}");

    let forbidden = [
        "aws_session_secret_123",
        "my-secret-config-set",
        "sender@example.com",
        "alice@example.com",
        "bob@example.com",
        "carol@example.com",
        "reply@example.com",
        "default@example.com",
        "Secret Reset Code 987654",
        "body_secret_text",
        "body_secret_html",
        "header_secret_val",
        "secret-invoice.pdf",
        "applied_interceptors",
    ];

    for output in [&prepared_debug, &ctx_debug] {
        for leaked in forbidden {
            assert!(
                !output.contains(leaked),
                "Debug output leaked sensitive value {leaked:?}: {output}"
            );
        }
        for expected in [
            "has_from: true",
            "to_count: 1",
            "cc_count: 1",
            "bcc_count: 1",
            "reply_to_count: 1",
            "attachment_count: 1",
            "header_count: 1",
            "provider_option_keys: [\"configuration_set_name\", \"security_token\"]",
            "has_text_body: true",
            "has_html_body: true",
        ] {
            assert!(
                output.contains(expected),
                "Debug output missing metadata {expected:?}: {output}"
            );
        }
    }

    assert!(
        prepared_debug.contains("provider_scope: None"),
        "PreparedEmail Debug missing provider_scope: {prepared_debug}"
    );
    assert!(
        ctx_debug.contains("has_default_from: true"),
        "PrepareContext Debug missing has_default_from: {ctx_debug}"
    );
}

#[test]
fn email_debug_redacts_sensitive_provider_options() {
    let email = Email::new()
        .from("sender@example.com")
        .to("alice@example.com")
        .provider_option("security_token", "aws_session_secret_123")
        .provider_option("Authorization", "Bearer top_secret_bearer")
        .provider_option("API_KEY", "re_live_secret_key")
        .provider_option("webhook_secret", "whsec_secret_123")
        .provider_option("password", "hunter2_secret")
        .provider_option("token", "raw_token_secret")
        .provider_option("secret", "raw_secret_val")
        .provider_option("access_token", "access_secret_val")
        .provider_option("signing_key", "signing_secret_val")
        .provider_option("configuration_set_name", "my-config-set");

    let debug = format!("{email:?}");
    for leaked in [
        "aws_session_secret_123",
        "top_secret_bearer",
        "re_live_secret_key",
        "whsec_secret_123",
        "hunter2_secret",
        "raw_token_secret",
        "raw_secret_val",
        "access_secret_val",
        "signing_secret_val",
    ] {
        assert!(
            !debug.contains(leaked),
            "Email Debug leaked sensitive provider option {leaked:?}: {debug}"
        );
    }
    assert!(debug.contains("[REDACTED]"), "{debug}");
    assert!(debug.contains("my-config-set"), "{debug}");
}
