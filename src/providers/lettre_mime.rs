//! Shared MIME assembly for SMTP and Gmail.

use std::collections::{HashMap, HashSet};

use lettre::{
    message::{
        header::{ContentType, HeaderName, HeaderValue},
        Attachment as LettreAttachment, Mailbox, Mailboxes, MultiPart, MultiPartBuilder,
        SinglePart,
    },
    Message,
};

use crate::address::Address;
use crate::attachment::AttachmentType;
use crate::email::Email;
use crate::error::MailError;

pub(super) async fn build_message(email: &Email) -> Result<Message, MailError> {
    let from = email.from.as_ref().ok_or(MailError::MissingField("from"))?;
    if email.to.is_empty() {
        return Err(MailError::MissingField("to"));
    }

    // Raw To/Cc/Bcc headers in `email.headers` override the corresponding
    // structured fields. Parse them into effective recipient lists before
    // deduplicating in To > Cc > Bcc order so overrides participate in
    // deduplication as both sources and targets without dropping or
    // duplicating recipients.
    let to_field = resolve_recipient_field(&email.to, &email.headers, "to");
    let cc_field = resolve_recipient_field(&email.cc, &email.headers, "cc");
    let bcc_field = resolve_recipient_field(&email.bcc, &email.headers, "bcc");

    let mut seen = HashSet::with_capacity(email.to.len() + email.cc.len() + email.bcc.len());
    let to_resolved = deduplicate_recipient_field(to_field, &mut seen)?;
    let cc_resolved = deduplicate_recipient_field(cc_field, &mut seen)?;
    let bcc_resolved = deduplicate_recipient_field(bcc_field, &mut seen)?;

    let mut builder = Message::builder()
        .from(address_to_mailbox(from)?)
        .subject(&email.subject);
    let mut unparsed_headers = Vec::new();
    match to_resolved {
        DeduplicatedField::Mailboxes(mailboxes) => {
            for to in mailboxes {
                builder = builder.to(to);
            }
        }
        DeduplicatedField::RawHeader(name, value) => unparsed_headers.push((name, value)),
    }
    match cc_resolved {
        DeduplicatedField::Mailboxes(mailboxes) => {
            for cc in mailboxes {
                builder = builder.cc(cc);
            }
        }
        DeduplicatedField::RawHeader(name, value) => unparsed_headers.push((name, value)),
    }
    match bcc_resolved {
        DeduplicatedField::Mailboxes(mailboxes) => {
            for bcc in mailboxes {
                builder = builder.bcc(bcc);
            }
        }
        DeduplicatedField::RawHeader(name, value) => unparsed_headers.push((name, value)),
    }
    if let Some(reply_to) = email.reply_to.first() {
        builder = builder.reply_to(address_to_mailbox(reply_to)?);
    }
    for (name, value) in &email.headers {
        if is_recipient_header(name) {
            continue;
        }
        let name = HeaderName::new_from_ascii(name.clone())
            .map_err(|_| MailError::BuildError("Invalid header name".into()))?;
        builder = builder.raw_header(HeaderValue::new(name, value.clone()));
    }
    for (name, value) in unparsed_headers {
        let name = HeaderName::new_from_ascii(name.to_owned())
            .map_err(|_| MailError::BuildError("Invalid header name".into()))?;
        builder = builder.raw_header(HeaderValue::new(name, value.to_owned()));
    }

    let (mut body, root_type) = match (&email.html_body, &email.text_body) {
        (Some(html), Some(text)) => (
            Body::Multi(MultiPart::alternative_plain_html(
                text.clone(),
                html.clone(),
            )),
            "multipart/alternative",
        ),
        (Some(html), None) => (
            Body::Single(ContentType::TEXT_HTML, html.clone()),
            "text/html",
        ),
        (None, text) => (
            Body::Single(ContentType::TEXT_PLAIN, text.clone().unwrap_or_default()),
            "text/plain",
        ),
    };
    let mut inline = Vec::new();
    let mut regular = Vec::new();
    for attachment in &email.attachments {
        let data = attachment.get_data_async().await?;
        let content_type = attachment
            .content_type
            .parse()
            .or_else(|_| ContentType::parse("application/octet-stream"))
            .map_err(|_| MailError::BuildError("Invalid attachment content type".into()))?;
        match attachment.disposition {
            AttachmentType::Inline => {
                let cid = attachment
                    .content_id
                    .as_deref()
                    .unwrap_or(&attachment.filename);
                let cid = cid
                    .strip_prefix('<')
                    .and_then(|s| s.strip_suffix('>'))
                    .unwrap_or(cid);
                if cid.is_empty()
                    || !cid
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-/=?^_`{|}~.@".contains(&b))
                {
                    return Err(MailError::BuildError(
                        "Invalid attachment content ID. Set a safe ASCII content_id such as logo.png".into(),
                    ));
                }
                inline.push(LettreAttachment::new_inline(cid.to_owned()).body(data, content_type));
            }
            AttachmentType::Attachment => regular
                .push(LettreAttachment::new(attachment.filename.clone()).body(data, content_type)),
        }
    }
    if !inline.is_empty() {
        let mut related = body.wrap(MultiPart::related());
        // RFC 2387 requires the root media type, which lettre omits by default.
        let boundary = related.boundary();
        let content_type = ContentType::parse(&format!(
            "multipart/related; boundary=\"{boundary}\"; type=\"{root_type}\""
        ))
        .map_err(|_| MailError::BuildError("Invalid multipart/related content type".into()))?;
        related.headers_mut().set(content_type);
        for part in inline {
            related = related.singlepart(part);
        }
        body = Body::Multi(related);
    }
    if !regular.is_empty() {
        let mut mixed = body.wrap(MultiPart::mixed());
        for part in regular {
            mixed = mixed.singlepart(part);
        }
        body = Body::Multi(mixed);
    }
    Ok(match body {
        Body::Single(content_type, text) => builder.header(content_type).body(text)?,
        Body::Multi(part) => builder.multipart(part)?,
    })
}

enum EffectiveRecipients<'a> {
    Structured(&'a [Address]),
    ParsedRaw(Vec<Mailbox>),
    UnparsedRaw(&'a str, &'a str),
}

fn is_recipient_header(name: &str) -> bool {
    name.eq_ignore_ascii_case("to")
        || name.eq_ignore_ascii_case("cc")
        || name.eq_ignore_ascii_case("bcc")
}

fn resolve_recipient_field<'a>(
    structured: &'a [Address],
    headers: &'a HashMap<String, String>,
    header_name: &str,
) -> EffectiveRecipients<'a> {
    let raw = headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case(header_name))
        .max_by(|(a, _), (b, _)| a.cmp(b));

    let Some((name, value)) = raw else {
        return EffectiveRecipients::Structured(structured);
    };

    match value.parse::<Mailboxes>() {
        Ok(mailboxes) => {
            let parsed: Vec<Mailbox> = mailboxes.into_iter().collect();
            if parsed.is_empty() {
                EffectiveRecipients::UnparsedRaw(name, value)
            } else {
                EffectiveRecipients::ParsedRaw(parsed)
            }
        }
        Err(_) => EffectiveRecipients::UnparsedRaw(name, value),
    }
}

enum DeduplicatedField<'a> {
    Mailboxes(Vec<Mailbox>),
    RawHeader(&'a str, &'a str),
}

fn deduplicate_recipient_field<'a>(
    field: EffectiveRecipients<'a>,
    seen: &mut HashSet<String>,
) -> Result<DeduplicatedField<'a>, MailError> {
    match field {
        EffectiveRecipients::Structured(addrs) => {
            let mut mailboxes = Vec::with_capacity(addrs.len());
            for addr in addrs {
                if seen.insert(addr.normalized_mailbox_key().into_owned()) {
                    mailboxes.push(address_to_mailbox(addr)?);
                }
            }
            Ok(DeduplicatedField::Mailboxes(mailboxes))
        }
        EffectiveRecipients::ParsedRaw(parsed) => {
            let mut mailboxes = Vec::with_capacity(parsed.len());
            for mailbox in parsed {
                let raw_email: &str = mailbox.email.as_ref();
                let key = Address::new(raw_email)
                    .normalized_mailbox_key()
                    .into_owned();
                if seen.insert(key) {
                    mailboxes.push(mailbox);
                }
            }
            Ok(DeduplicatedField::Mailboxes(mailboxes))
        }
        EffectiveRecipients::UnparsedRaw(name, value) => {
            Ok(DeduplicatedField::RawHeader(name, value))
        }
    }
}

fn address_to_mailbox(addr: &Address) -> Result<Mailbox, MailError> {
    Ok(Mailbox::new(addr.name.clone(), addr.to_ascii()?.parse()?))
}

enum Body {
    Single(ContentType, String),
    Multi(MultiPart),
}

impl Body {
    fn wrap(self, multipart: MultiPartBuilder) -> MultiPart {
        match self {
            Self::Single(content_type, text) => {
                multipart.singlepart(SinglePart::builder().header(content_type).body(text))
            }
            Self::Multi(part) => multipart.multipart(part),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn build_message_deduplicates_envelope_and_headers_with_to_cc_bcc_precedence() {
        let email = Email::new()
            .from("sender@example.com")
            .to(("Alice Primary", "alice@example.com"))
            .to("alice@Example.COM")
            .to("Alice@example.com")
            .to("user@例え.jp")
            .cc("alice@EXAMPLE.com")
            .cc("bob@example.com")
            .cc("bob@Example.COM")
            .bcc("alice@example.com")
            .bcc("bob@EXAMPLE.com")
            .bcc("user@xn--r8jz45g.jp")
            .bcc("secret@example.com")
            .bcc("secret@Example.COM")
            .subject("Deduplication test")
            .text_body("Hello");

        let message = build_message(&email).await.unwrap();

        let envelope_recipients: Vec<String> = message
            .envelope()
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            envelope_recipients,
            vec![
                "alice@example.com",
                "Alice@example.com",
                "user@xn--r8jz45g.jp",
                "bob@example.com",
                "secret@example.com",
            ]
        );

        let raw = String::from_utf8(message.formatted()).unwrap();
        let headers = raw.split_once("\r\n\r\n").unwrap().0;
        let unfolded = headers.replace("\r\n ", " ");
        assert!(
            unfolded.contains(
                "To: \"Alice Primary\" <alice@example.com>, Alice@example.com, user@xn--r8jz45g.jp"
            ),
            "unexpected headers:\n{headers}"
        );
        assert!(
            unfolded.contains("Cc: bob@example.com"),
            "unexpected headers:\n{headers}"
        );
        assert!(!unfolded.contains("Bcc:"));
        assert!(!unfolded.contains("secret@example.com"));
    }

    #[tokio::test]
    async fn build_message_omits_cc_header_when_all_cc_recipients_duplicate_to() {
        let email = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .cc("alice@Example.COM")
            .bcc("alice@EXAMPLE.com")
            .subject("Single recipient")
            .text_body("Hello");

        let message = build_message(&email).await.unwrap();

        let envelope_recipients: Vec<String> = message
            .envelope()
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(envelope_recipients, vec!["alice@example.com"]);

        let raw = String::from_utf8(message.formatted()).unwrap();
        let headers = raw.split_once("\r\n\r\n").unwrap().0;
        assert!(headers.contains("To: alice@example.com\r\n"));
        assert!(!headers.contains("Cc:"));
        assert!(!headers.contains("Bcc:"));
    }

    #[tokio::test]
    async fn build_message_does_not_suppress_non_overridden_cc_when_to_header_is_overridden() {
        for header_name in ["To", "to", "TO"] {
            let email = Email::new()
                .from("sender@example.com")
                .to("alice@example.com")
                .cc("alice@example.com")
                .cc("alice@Example.COM")
                .bcc("alice@EXAMPLE.com")
                .header(header_name, "bob@example.com")
                .subject("Overridden To header")
                .text_body("Hello");

            let message = build_message(&email).await.unwrap();

            let envelope_recipients: Vec<String> = message
                .envelope()
                .to()
                .iter()
                .map(ToString::to_string)
                .collect();
            assert_eq!(
                envelope_recipients,
                vec!["bob@example.com", "alice@example.com"],
                "failed for header override {header_name:?}"
            );

            let raw = String::from_utf8(message.formatted()).unwrap();
            let headers = raw.split_once("\r\n\r\n").unwrap().0;
            assert!(
                headers.contains("Cc: alice@example.com\r\n"),
                "expected Cc to retain alice@example.com for {header_name:?}:\n{headers}"
            );
            assert!(!headers.contains("Bcc:"));
        }
    }

    #[tokio::test]
    async fn build_message_does_not_suppress_non_overridden_bcc_when_cc_header_is_overridden() {
        let email = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .cc("bob@example.com")
            .bcc("bob@Example.COM")
            .bcc("alice@EXAMPLE.com")
            .header("cc", "carol@example.com")
            .subject("Overridden Cc header")
            .text_body("Hello");

        let message = build_message(&email).await.unwrap();

        let envelope_recipients: Vec<String> = message
            .envelope()
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            envelope_recipients,
            vec!["alice@example.com", "carol@example.com", "bob@example.com"]
        );
    }

    #[tokio::test]
    async fn build_message_deduplicates_raw_to_override_against_structured_cc_and_bcc() {
        let email = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .cc("alice@example.com")
            .cc("bob@example.com")
            .header("To", "bob@example.com")
            .subject("Raw To duplicate in Cc")
            .text_body("Hello");

        let message = build_message(&email).await.unwrap();

        let envelope_recipients: Vec<String> = message
            .envelope()
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            envelope_recipients,
            vec!["bob@example.com", "alice@example.com"]
        );

        let raw = String::from_utf8(message.formatted()).unwrap();
        let headers = raw.split_once("\r\n\r\n").unwrap().0;
        assert!(headers.contains("To: bob@example.com\r\n"));
        assert!(headers.contains("Cc: alice@example.com\r\n"));
        assert!(!headers.contains("Bcc:"));
    }

    #[tokio::test]
    async fn build_message_deduplicates_raw_to_cc_bcc_overrides_with_case_and_idn_rules() {
        let email = Email::new()
            .from("sender@example.com")
            .to("ignored@example.com")
            .cc("ignored-cc@example.com")
            .bcc("bob@Example.COM")
            .bcc("user@xn--r8jz45g.jp")
            .bcc("Bob@example.com")
            .bcc("secret@example.com")
            .header("to", "Bob <bob@example.com>, bob@Example.COM, user@例え.jp")
            .header(
                "CC",
                "bob@EXAMPLE.com, user@xn--r8jz45g.jp, carol@example.com, carol@Example.COM",
            )
            .subject("Raw To and Raw Cc duplicates")
            .text_body("Hello");

        let message = build_message(&email).await.unwrap();

        let envelope_recipients: Vec<String> = message
            .envelope()
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            envelope_recipients,
            vec![
                "bob@example.com",
                "user@例え.jp",
                "carol@example.com",
                "Bob@example.com",
                "secret@example.com",
            ]
        );

        let raw = String::from_utf8(message.formatted()).unwrap();
        let headers = raw.split_once("\r\n\r\n").unwrap().0;
        let unfolded = headers.replace("\r\n ", " ");
        assert!(
            unfolded.contains("To: Bob <bob@example.com>, user@例え.jp"),
            "unexpected headers:\n{headers}"
        );
        assert!(
            unfolded.contains("Cc: carol@example.com"),
            "unexpected headers:\n{headers}"
        );
        assert!(!unfolded.contains("Bcc:"));
        assert!(!unfolded.contains("secret@example.com"));
    }

    #[tokio::test]
    async fn build_message_omits_raw_cc_override_when_all_recipients_duplicate_to() {
        let email = Email::new()
            .from("sender@example.com")
            .to("bob@example.com")
            .header("Cc", "bob@Example.COM")
            .header("Bcc", "bob@EXAMPLE.com, secret@example.com")
            .subject("Raw Cc all duplicate")
            .text_body("Hello");

        let message = build_message(&email).await.unwrap();

        let envelope_recipients: Vec<String> = message
            .envelope()
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            envelope_recipients,
            vec!["bob@example.com", "secret@example.com"]
        );

        let raw = String::from_utf8(message.formatted()).unwrap();
        let headers = raw.split_once("\r\n\r\n").unwrap().0;
        assert!(headers.contains("To: bob@example.com\r\n"));
        assert!(!headers.contains("Cc:"));
        assert!(!headers.contains("Bcc:"));
    }

    #[tokio::test]
    async fn build_message_preserves_unparseable_raw_recipient_header_fallback() {
        let email = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .cc("alice@example.com")
            .header("To", "undisclosed-recipients:;")
            .subject("Unparseable raw To")
            .text_body("Hello");

        let message = build_message(&email).await.unwrap();

        let envelope_recipients: Vec<String> = message
            .envelope()
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(envelope_recipients, vec!["alice@example.com"]);

        let raw = String::from_utf8(message.formatted()).unwrap();
        let headers = raw.split_once("\r\n\r\n").unwrap().0;
        assert!(headers.contains("To: undisclosed-recipients:;\r\n"));
        assert!(headers.contains("Cc: alice@example.com\r\n"));
    }
}
