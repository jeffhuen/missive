//! Shared MIME assembly for SMTP and Gmail.

use std::collections::{HashMap, HashSet};

use lettre::{
    message::{
        header::{ContentType, HeaderName, HeaderValue},
        Attachment as LettreAttachment, Mailbox, MultiPart, MultiPartBuilder, SinglePart,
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

    // Raw headers in `email.headers` overwrite structured To/Cc/Bcc headers via
    // `insert_raw`. Exclude overridden fields from `seen` so an overwritten
    // recipient cannot suppress a later non-overridden field.
    let to_overridden = has_header(&email.headers, "to");
    let cc_overridden = has_header(&email.headers, "cc");
    let bcc_overridden = has_header(&email.headers, "bcc");

    let mut builder = Message::builder()
        .from(address_to_mailbox(from)?)
        .subject(&email.subject);
    let mut seen = HashSet::with_capacity(email.to.len() + email.cc.len() + email.bcc.len());
    if !to_overridden {
        for to in &email.to {
            if seen.insert(to.normalized_mailbox_key()) {
                builder = builder.to(address_to_mailbox(to)?);
            }
        }
    }
    if !cc_overridden {
        for cc in &email.cc {
            if seen.insert(cc.normalized_mailbox_key()) {
                builder = builder.cc(address_to_mailbox(cc)?);
            }
        }
    }
    if !bcc_overridden {
        for bcc in &email.bcc {
            if seen.insert(bcc.normalized_mailbox_key()) {
                builder = builder.bcc(address_to_mailbox(bcc)?);
            }
        }
    }
    if let Some(reply_to) = email.reply_to.first() {
        builder = builder.reply_to(address_to_mailbox(reply_to)?);
    }
    for (name, value) in &email.headers {
        let name = HeaderName::new_from_ascii(name.clone())
            .map_err(|_| MailError::BuildError("Invalid header name".into()))?;
        builder = builder.raw_header(HeaderValue::new(name, value.clone()));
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

fn has_header(headers: &HashMap<String, String>, target: &str) -> bool {
    headers.keys().any(|name| name.eq_ignore_ascii_case(target))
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
}
