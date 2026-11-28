//! Shared MIME assembly for SMTP and Gmail.

use std::borrow::Cow;
use std::collections::HashSet;

use lettre::{
    Message,
    message::{
        Attachment as LettreAttachment, Mailbox, Mailboxes, MessageBuilder, MultiPart,
        MultiPartBuilder, SinglePart,
        header::{ContentType, HeaderName, HeaderValue},
    },
};

use crate::address::Address;
use crate::attachment::{Attachment, AttachmentType};
use crate::email::Email;
use crate::error::MailError;

/// Controls whether `Bcc` headers are stripped from or kept in formatted RFC 2822 output.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(super) enum BccHeader {
    /// Strip `Bcc` headers from formatted MIME while retaining Bcc recipients in the envelope
    /// for SMTP `RCPT TO` delivery.
    Strip,
    /// Preserve `Bcc` headers in formatted MIME for transports such as the Gmail API that
    /// take no separate envelope.
    #[cfg_attr(
        not(any(feature = "gmail", test)),
        expect(
            dead_code,
            reason = "used by GmailMailer when the gmail feature is enabled"
        )
    )]
    Keep,
}

impl BccHeader {
    const fn provider_label(self) -> &'static str {
        match self {
            Self::Strip => "SMTP",
            Self::Keep => "Gmail",
        }
    }
}

pub(super) fn validate_message(email: &Email, bcc_header: BccHeader) -> Result<(), MailError> {
    let builder = prepare_message_builder(email, bcc_header)?;
    validate_attachments(email)?;
    let _ = builder
        .header(ContentType::TEXT_PLAIN)
        .body(String::new())?;
    Ok(())
}

fn validate_headers(email: &Email, bcc_header: BccHeader) -> Result<(), MailError> {
    super::ensure_unique_header_names(&email.headers, bcc_header.provider_label())
}

fn prepare_message_builder(
    email: &Email,
    bcc_header: BccHeader,
) -> Result<MessageBuilder, MailError> {
    let from = email.from.as_ref().ok_or(MailError::MissingField("from"))?;
    if email.to.is_empty() {
        return Err(MailError::MissingField("to"));
    }
    validate_headers(email, bcc_header)?;

    // Raw To/Cc/Bcc headers in `email.headers` override the corresponding
    // structured fields. Parse them into effective recipient lists before
    // deduplicating in To > Cc > Bcc order so overrides participate in
    // deduplication as both sources and targets while preserving verbatim raw
    // header syntax (avoiding RFC 2047 double-encoding).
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
    builder = match bcc_header {
        BccHeader::Strip => builder,
        BccHeader::Keep => builder.keep_bcc(),
    };
    enum InPlaceBcc<'a> {
        Raw(&'a str, Cow<'a, str>),
        Mailboxes(Vec<Mailbox>),
    }

    let mut raw_to = None;
    let mut raw_cc = None;
    let mut raw_bcc = None;
    match to_resolved {
        DeduplicatedField::Mailboxes(mailboxes) => {
            for to in mailboxes {
                builder = builder.to(to);
            }
        }
        DeduplicatedField::RawHeader { name, value, .. } => {
            raw_to = Some((name, value));
        }
    }
    match cc_resolved {
        DeduplicatedField::Mailboxes(mailboxes) => {
            for cc in mailboxes {
                builder = builder.cc(cc);
            }
        }
        DeduplicatedField::RawHeader { name, value, .. } => {
            raw_cc = Some((name, value));
        }
    }
    match bcc_resolved {
        DeduplicatedField::Mailboxes(mailboxes) => {
            for bcc in mailboxes {
                builder = builder.bcc(bcc);
            }
        }
        DeduplicatedField::RawHeader {
            name,
            value,
            parsed_mailboxes,
        } => match (bcc_header, parsed_mailboxes) {
            // HeaderValue::new RFC 2047-encodes non-ASCII addr-specs, which breaks
            // Gmail's RFC 2822 recipient parsing; convert parsed non-ASCII raw Bcc
            // headers to structured Punycode mailboxes applied at the Bcc header's
            // original slot, and fail closed if an unparseable raw Bcc header is
            // non-ASCII.
            (BccHeader::Keep, Some(mailboxes)) if !value.is_ascii() => {
                raw_bcc = Some(InPlaceBcc::Mailboxes(normalize_non_ascii_raw_bcc(
                    mailboxes,
                )?));
            }
            (BccHeader::Keep, None) if !value.is_ascii() => {
                return Err(MailError::BuildError(
                    "Cannot safely encode non-ASCII raw Bcc header".into(),
                ));
            }
            _ => raw_bcc = Some(InPlaceBcc::Raw(name, value)),
        },
    }
    if let Some(reply_to) = email.reply_to.first() {
        builder = builder.reply_to(address_to_mailbox(reply_to)?);
    }
    // Emit custom headers and any surviving raw To/Cc/Bcc overrides in-place at
    // their original insertion positions. Note that `lettre`'s
    // `Headers::insert_raw` replaces any prebuilt MIME header (`From`,
    // `Subject`, or a structured `Reply-To`) in place at its generated
    // position; body-managed `Content-Type` and `MIME-Version` are applied by
    // `lettre` after custom headers and are excluded from this guarantee. All
    // other unique custom headers and raw `To`/`Cc`/`Bcc` overrides preserve
    // exact insertion order.
    for (name, value) in &email.headers {
        let (header_name, header_value) = if name.eq_ignore_ascii_case("to") {
            let Some((raw_name, raw_value)) = raw_to.take() else {
                continue;
            };
            (raw_name.to_owned(), raw_value.into_owned())
        } else if name.eq_ignore_ascii_case("cc") {
            let Some((raw_name, raw_value)) = raw_cc.take() else {
                continue;
            };
            (raw_name.to_owned(), raw_value.into_owned())
        } else if name.eq_ignore_ascii_case("bcc") {
            match raw_bcc.take() {
                Some(InPlaceBcc::Raw(raw_name, raw_value)) => {
                    (raw_name.to_owned(), raw_value.into_owned())
                }
                Some(InPlaceBcc::Mailboxes(mailboxes)) => {
                    for bcc in mailboxes {
                        builder = builder.bcc(bcc);
                    }
                    continue;
                }
                None => continue,
            }
        } else {
            (name.clone(), value.clone())
        };
        let name = HeaderName::new_from_ascii(header_name)
            .map_err(|_| MailError::BuildError("Invalid header name".into()))?;
        builder = builder.raw_header(HeaderValue::new(name, header_value));
    }

    Ok(builder)
}

fn parse_attachment_content_type(attachment: &Attachment) -> Result<ContentType, MailError> {
    attachment
        .content_type
        .parse()
        .or_else(|_| ContentType::parse("application/octet-stream"))
        .map_err(|_| MailError::BuildError("Invalid attachment content type".into()))
}

fn validate_inline_content_id(attachment: &Attachment) -> Result<&str, MailError> {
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
    Ok(cid)
}

fn validate_attachments(email: &Email) -> Result<(), MailError> {
    for attachment in &email.attachments {
        let _ = parse_attachment_content_type(attachment)?;
        if matches!(attachment.disposition, AttachmentType::Inline) {
            let _ = validate_inline_content_id(attachment)?;
        }
    }
    Ok(())
}

pub(super) async fn build_message(
    email: &Email,
    bcc_header: BccHeader,
) -> Result<Message, MailError> {
    let builder = prepare_message_builder(email, bcc_header)?;
    validate_attachments(email)?;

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
        let content_type = parse_attachment_content_type(attachment)?;
        match attachment.disposition {
            AttachmentType::Inline => {
                let cid = validate_inline_content_id(attachment)?;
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
    ParsedRaw {
        name: &'a str,
        raw_value: &'a str,
        mailboxes: Vec<Mailbox>,
    },
    UnparsedRaw(&'a str, &'a str),
}

fn resolve_recipient_field<'a>(
    structured: &'a [Address],
    headers: &'a [(String, String)],
    header_name: &str,
) -> EffectiveRecipients<'a> {
    let raw = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(header_name));

    let Some((name, value)) = raw else {
        return EffectiveRecipients::Structured(structured);
    };

    let trimmed = trim_ascii_linear_ws(value);
    match trimmed.parse::<Mailboxes>() {
        Ok(mailboxes) => {
            let parsed: Vec<Mailbox> = mailboxes.into_iter().collect();
            if parsed.is_empty() {
                EffectiveRecipients::UnparsedRaw(name, value)
            } else {
                EffectiveRecipients::ParsedRaw {
                    name,
                    raw_value: trimmed,
                    mailboxes: parsed,
                }
            }
        }
        Err(_) => EffectiveRecipients::UnparsedRaw(name, value),
    }
}

enum DeduplicatedField<'a> {
    Mailboxes(Vec<Mailbox>),
    RawHeader {
        name: &'a str,
        value: Cow<'a, str>,
        parsed_mailboxes: Option<Vec<Mailbox>>,
    },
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
        EffectiveRecipients::ParsedRaw {
            name,
            raw_value,
            mailboxes: parsed,
        } => {
            let original_len = parsed.len();
            let mut kept_indices = Vec::with_capacity(original_len);
            let mut kept_mailboxes = Vec::with_capacity(original_len);
            for (idx, mailbox) in parsed.into_iter().enumerate() {
                let raw_email: &str = mailbox.email.as_ref();
                let key = Address::new(raw_email)
                    .normalized_mailbox_key()
                    .into_owned();
                if seen.insert(key) {
                    kept_indices.push(idx);
                    kept_mailboxes.push(mailbox);
                }
            }

            if kept_mailboxes.is_empty() {
                Ok(DeduplicatedField::Mailboxes(Vec::new()))
            } else if kept_mailboxes.len() == original_len {
                Ok(DeduplicatedField::RawHeader {
                    name,
                    value: Cow::Borrowed(raw_value),
                    parsed_mailboxes: Some(kept_mailboxes),
                })
            } else if let Some(filtered) =
                filter_raw_mailbox_segments(raw_value, original_len, &kept_indices, &kept_mailboxes)
            {
                Ok(DeduplicatedField::RawHeader {
                    name,
                    value: Cow::Owned(filtered),
                    parsed_mailboxes: Some(kept_mailboxes),
                })
            } else {
                Err(MailError::BuildError(
                    "Cannot safely deduplicate raw recipient header".into(),
                ))
            }
        }
        EffectiveRecipients::UnparsedRaw(name, value) => Ok(DeduplicatedField::RawHeader {
            name,
            value: Cow::Borrowed(value),
            parsed_mailboxes: None,
        }),
    }
}

fn is_valid_rfc2047_part(part: &str) -> bool {
    !part.is_empty() && part.bytes().all(|b| b.is_ascii_graphic() && b != b'?')
}

fn contains_rfc2047_encoded_word(mut input: &str) -> bool {
    while let Some((_, after_start)) = input.split_once("=?") {
        let is_encoded_word = after_start
            .split_once('?')
            .and_then(|(charset, rest)| {
                let after_encoding = rest
                    .strip_prefix("B?")
                    .or_else(|| rest.strip_prefix("b?"))
                    .or_else(|| rest.strip_prefix("Q?"))
                    .or_else(|| rest.strip_prefix("q?"))?;
                let (encoded_text, after_question) = after_encoding.split_once('?')?;
                after_question
                    .starts_with('=')
                    .then_some((charset, encoded_text))
            })
            .is_some_and(|(charset, encoded_text)| {
                is_valid_rfc2047_part(charset) && is_valid_rfc2047_part(encoded_text)
            });
        if is_encoded_word {
            return true;
        }
        input = after_start;
    }
    false
}

fn normalize_non_ascii_raw_bcc(mailboxes: Vec<Mailbox>) -> Result<Vec<Mailbox>, MailError> {
    if mailboxes.iter().any(|mailbox| {
        mailbox
            .name
            .as_deref()
            .is_some_and(contains_rfc2047_encoded_word)
    }) {
        return Err(MailError::BuildError(
            "Cannot safely encode non-ASCII raw Bcc header".into(),
        ));
    }

    mailboxes
        .into_iter()
        .map(|mailbox| {
            let raw_email: &str = mailbox.email.as_ref();
            let ascii_email = Address::new(raw_email).to_ascii()?.parse()?;
            Ok(Mailbox::new(mailbox.name, ascii_email))
        })
        .collect()
}

fn filter_raw_mailbox_segments(
    raw_value: &str,
    original_len: usize,
    kept_indices: &[usize],
    kept_mailboxes: &[Mailbox],
) -> Option<String> {
    let segments = split_top_level_commas(raw_value);
    if segments.len() != original_len {
        return None;
    }

    let mut kept_segments = Vec::with_capacity(kept_indices.len());
    for (&idx, expected) in kept_indices.iter().zip(kept_mailboxes.iter()) {
        let segment = *segments.get(idx)?;
        let parsed: Vec<Mailbox> = segment.parse::<Mailboxes>().ok()?.into_iter().collect();
        if parsed.as_slice() != std::slice::from_ref(expected) {
            return None;
        }
        kept_segments.push(segment);
    }

    let rebuilt = kept_segments.join(", ");
    let reparsed: Vec<Mailbox> = rebuilt.parse::<Mailboxes>().ok()?.into_iter().collect();
    if reparsed != kept_mailboxes {
        return None;
    }

    Some(rebuilt)
}

fn trim_ascii_linear_ws(s: &str) -> &str {
    s.trim_matches(|c| matches!(c, ' ' | '\t' | '\r' | '\n'))
}

fn split_top_level_commas(input: &str) -> Vec<&str> {
    let mut segments = Vec::new();
    let mut start = 0;
    let mut in_quotes = false;
    let mut escaped = false;
    let mut comment_depth: usize = 0;
    let mut angle_depth: usize = 0;

    for (idx, ch) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_quotes {
            match ch {
                '\\' => escaped = true,
                '"' => in_quotes = false,
                _ => {}
            }
            continue;
        }
        if comment_depth > 0 {
            match ch {
                '\\' => escaped = true,
                '(' => comment_depth += 1,
                ')' => comment_depth -= 1,
                _ => {}
            }
            continue;
        }
        match ch {
            '"' => in_quotes = true,
            '(' => comment_depth = 1,
            '<' => angle_depth += 1,
            '>' => angle_depth = angle_depth.saturating_sub(1),
            ',' if angle_depth == 0 => {
                segments.push(trim_ascii_linear_ws(&input[start..idx]));
                start = idx + 1;
            }
            _ => {}
        }
    }

    segments.push(trim_ascii_linear_ws(&input[start..]));
    segments.into_iter().filter(|s| !s.is_empty()).collect()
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

        let message = build_message(&email, BccHeader::Strip).await.unwrap();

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

        let message = build_message(&email, BccHeader::Strip).await.unwrap();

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

            let message = build_message(&email, BccHeader::Strip).await.unwrap();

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

        let message = build_message(&email, BccHeader::Strip).await.unwrap();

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

        let message = build_message(&email, BccHeader::Strip).await.unwrap();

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

        let message = build_message(&email, BccHeader::Strip).await.unwrap();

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
            unfolded.contains("to: Bob <bob@example.com>,"),
            "unexpected headers:\n{headers}"
        );
        assert!(
            unfolded.contains("CC: carol@example.com"),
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

        let message = build_message(&email, BccHeader::Strip).await.unwrap();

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
        assert!(!headers.contains("secret@example.com"));
    }

    #[tokio::test]
    async fn build_message_preserves_rfc2047_raw_to_verbatim_and_deduplicates_cc() {
        let email = Email::new()
            .from("sender@example.com")
            .to("ignored@example.com")
            .cc("alice@example.com")
            .cc("bob@example.com")
            .header("To", "=?UTF-8?B?Sm9zw6k=?= <alice@example.com>")
            .subject("RFC 2047 verbatim raw To")
            .text_body("Hello");

        let message = build_message(&email, BccHeader::Strip).await.unwrap();

        let envelope_recipients: Vec<String> = message
            .envelope()
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            envelope_recipients,
            vec!["alice@example.com", "bob@example.com"]
        );

        let raw = String::from_utf8(message.formatted()).unwrap();
        let headers = raw.split_once("\r\n\r\n").unwrap().0;
        assert!(
            headers.contains("To: =?UTF-8?B?Sm9zw6k=?= <alice@example.com>\r\n"),
            "expected verbatim RFC 2047 To header without double-encoding:\n{headers}"
        );
        assert!(
            headers.contains("Cc: bob@example.com\r\n"),
            "expected Cc to deduplicate alice@example.com:\n{headers}"
        );
    }

    #[tokio::test]
    async fn build_message_preserves_rfc2047_when_filtering_in_header_duplicate() {
        let email = Email::new()
            .from("sender@example.com")
            .to("ignored@example.com")
            .cc("alice@Example.COM")
            .header(
                "To",
                "=?UTF-8?B?Sm9zw6k=?= <alice@example.com>, Alice <alice@example.com>",
            )
            .subject("RFC 2047 filtered raw To")
            .text_body("Hello");

        let message = build_message(&email, BccHeader::Strip).await.unwrap();

        let envelope_recipients: Vec<String> = message
            .envelope()
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(envelope_recipients, vec!["alice@example.com"]);

        let raw = String::from_utf8(message.formatted()).unwrap();
        let headers = raw.split_once("\r\n\r\n").unwrap().0;
        assert!(
            headers.contains("To: =?UTF-8?B?Sm9zw6k=?= <alice@example.com>\r\n"),
            "expected filtered raw To to preserve single RFC 2047 encoding:\n{headers}"
        );
        assert!(!headers.contains("Cc:"));
    }

    #[tokio::test]
    async fn build_message_raw_bcc_override_matches_structured_bcc_envelope_and_strips_header() {
        let structured_email = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .bcc("secret@example.com")
            .subject("Structured Bcc")
            .text_body("Hello");

        let raw_unchanged = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .header("bcc", "secret@example.com")
            .subject("Raw unchanged Bcc")
            .text_body("Hello");

        let raw_filtered = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .header("bcc", "alice@Example.COM, secret@example.com")
            .subject("Raw filtered Bcc")
            .text_body("Hello");

        let structured_msg = build_message(&structured_email, BccHeader::Strip)
            .await
            .unwrap();
        let unchanged_msg = build_message(&raw_unchanged, BccHeader::Strip)
            .await
            .unwrap();
        let filtered_msg = build_message(&raw_filtered, BccHeader::Strip)
            .await
            .unwrap();

        assert_eq!(unchanged_msg.envelope(), structured_msg.envelope());
        assert_eq!(filtered_msg.envelope(), structured_msg.envelope());

        for msg in [&unchanged_msg, &filtered_msg] {
            let raw = String::from_utf8(msg.formatted()).unwrap();
            let headers = raw.split_once("\r\n\r\n").unwrap().0;
            assert!(!headers.to_ascii_lowercase().contains("bcc:"));
            assert!(!headers.contains("secret@example.com"));
        }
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

        let message = build_message(&email, BccHeader::Strip).await.unwrap();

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

    #[tokio::test]
    async fn build_message_does_not_dequote_display_name_with_unicode_ws_and_rfc2047_token() {
        let email = Email::new()
            .from("sender@example.com")
            .to("ignored@example.com")
            .header(
                "To",
                "\u{00a0}Alice <alice@example.com>, \"stranger@example.com, =?UTF-8?B?Sm9zw6k=?=\" <bob@example.com>, alice@example.com",
            )
            .subject("Recipient injection regression")
            .text_body("Hello");

        let message = build_message(&email, BccHeader::Strip).await.unwrap();

        let envelope_recipients: Vec<String> = message
            .envelope()
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            envelope_recipients,
            vec!["alice@example.com", "bob@example.com"]
        );

        let raw = String::from_utf8(message.formatted()).unwrap();
        let headers = raw.split_once("\r\n\r\n").unwrap().0;
        let unfolded = headers.replace("\r\n ", " ");
        assert!(
            unfolded.contains("\"stranger@example.com, =?UTF-8?B?Sm9zw6k=?=\" <bob@example.com>"),
            "expected Bob display name to stay quoted:\n{headers}"
        );
    }

    #[tokio::test]
    async fn build_message_returns_build_error_when_raw_recipient_header_cannot_be_safely_sliced() {
        // lettre's Mailboxes::from_str strips U+00A0 after commas in a list, so
        // removing the leading duplicate changes how "\u{00a0}Bob" re-parses at
        // position 0; build_message must fail explicitly rather than corrupting
        // or heuristically rewriting the header.
        let email = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .header("Cc", "alice@example.com,\u{00a0}Bob <bob@example.com>")
            .subject("Un-rewritable raw Cc")
            .text_body("Hello");

        let err = build_message(&email, BccHeader::Strip).await.unwrap_err();
        assert!(
            matches!(err, MailError::BuildError(ref msg) if msg == "Cannot safely deduplicate raw recipient header"),
            "unexpected error: {err:?}"
        );
    }

    fn unfolded_headers(message: &Message) -> String {
        let raw = String::from_utf8(message.formatted()).unwrap();
        raw.split_once("\r\n\r\n").unwrap().0.replace("\r\n ", " ")
    }

    fn header_line<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
        let prefix = format!("{name}:");
        headers.split("\r\n").find(|line| {
            line.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(&prefix))
        })
    }

    #[tokio::test]
    async fn build_message_strip_bcc_omits_bcc_header_while_keeping_envelope_recipient() {
        let cases = [
            Email::new()
                .from("sender@example.com")
                .to("alice@example.com")
                .bcc("secret@example.com")
                .subject("Structured Bcc strip")
                .text_body("Hello"),
            Email::new()
                .from("sender@example.com")
                .to("alice@example.com")
                .header("Bcc", "secret@example.com")
                .subject("Raw Bcc strip")
                .text_body("Hello"),
            Email::new()
                .from("sender@example.com")
                .to("alice@example.com")
                .header("bcc", "secret@example.com")
                .subject("Lowercase raw bcc strip")
                .text_body("Hello"),
        ];

        for email in cases {
            let message = build_message(&email, BccHeader::Strip).await.unwrap();
            let envelope_recipients: Vec<String> = message
                .envelope()
                .to()
                .iter()
                .map(ToString::to_string)
                .collect();
            assert_eq!(
                envelope_recipients,
                vec!["alice@example.com", "secret@example.com"]
            );

            let headers = unfolded_headers(&message);
            assert_eq!(header_line(&headers, "Bcc"), None);
            assert!(!headers.contains("secret@example.com"));
        }
    }

    #[tokio::test]
    async fn build_message_keep_bcc_preserves_deduplicated_structured_bcc_header() {
        let email = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .to("user@例え.jp")
            .cc("bob@example.com")
            .bcc("alice@Example.COM")
            .bcc("bob@EXAMPLE.com")
            .bcc("user@xn--r8jz45g.jp")
            .bcc(("Secret Agent", "secret@example.com"))
            .bcc("secret@Example.COM")
            .bcc("Secret@example.com")
            .subject("Keep structured Bcc")
            .text_body("Hello");

        let message = build_message(&email, BccHeader::Keep).await.unwrap();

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
                "user@xn--r8jz45g.jp",
                "bob@example.com",
                "secret@example.com",
                "Secret@example.com",
            ]
        );

        let headers = unfolded_headers(&message);
        assert_eq!(
            header_line(&headers, "To"),
            Some("To: alice@example.com, user@xn--r8jz45g.jp")
        );
        assert_eq!(header_line(&headers, "Cc"), Some("Cc: bob@example.com"));
        assert_eq!(
            header_line(&headers, "Bcc"),
            Some("Bcc: \"Secret Agent\" <secret@example.com>, Secret@example.com")
        );
    }

    #[tokio::test]
    async fn build_message_keep_bcc_omits_bcc_header_when_all_bcc_recipients_duplicate_to_or_cc() {
        let structured = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .cc("bob@example.com")
            .bcc("alice@Example.COM")
            .bcc("bob@EXAMPLE.com")
            .subject("All-duplicate structured Bcc")
            .text_body("Hello");

        let raw_override = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .cc("bob@example.com")
            .header("Bcc", "alice@Example.COM, bob@EXAMPLE.com")
            .subject("All-duplicate raw Bcc")
            .text_body("Hello");

        for email in [structured, raw_override] {
            let message = build_message(&email, BccHeader::Keep).await.unwrap();
            let envelope_recipients: Vec<String> = message
                .envelope()
                .to()
                .iter()
                .map(ToString::to_string)
                .collect();
            assert_eq!(
                envelope_recipients,
                vec!["alice@example.com", "bob@example.com"]
            );

            let headers = unfolded_headers(&message);
            assert_eq!(header_line(&headers, "Bcc"), None);
        }
    }

    #[tokio::test]
    async fn build_message_keep_bcc_preserves_raw_bcc_header_override_and_deduplicates() {
        for header_name in ["Bcc", "bcc", "BCC"] {
            let verbatim_email = Email::new()
                .from("sender@example.com")
                .to("alice@example.com")
                .header(header_name, "=?UTF-8?B?Sm9zw6k=?= <secret@example.com>")
                .subject("Keep verbatim raw Bcc")
                .text_body("Hello");

            let verbatim_msg = build_message(&verbatim_email, BccHeader::Keep)
                .await
                .unwrap();
            let verbatim_envelope: Vec<String> = verbatim_msg
                .envelope()
                .to()
                .iter()
                .map(ToString::to_string)
                .collect();
            assert_eq!(
                verbatim_envelope,
                vec!["alice@example.com", "secret@example.com"],
                "unexpected envelope for {header_name:?}"
            );
            let verbatim_headers = unfolded_headers(&verbatim_msg);
            assert_eq!(
                header_line(&verbatim_headers, "Bcc"),
                Some(format!("{header_name}: =?UTF-8?B?Sm9zw6k=?= <secret@example.com>").as_str()),
                "unexpected headers for {header_name:?}:\n{verbatim_headers}"
            );

            let filtered_email = Email::new()
                .from("sender@example.com")
                .to("alice@example.com")
                .to("user@例え.jp")
                .cc("bob@example.com")
                .bcc("overridden@example.com")
                .header(
                    header_name,
                    "alice@Example.COM, user@xn--r8jz45g.jp, bob@EXAMPLE.com, Secret <secret@example.com>, secret@Example.COM",
                )
                .subject("Keep deduplicated raw Bcc")
                .text_body("Hello");

            let filtered_msg = build_message(&filtered_email, BccHeader::Keep)
                .await
                .unwrap();
            let filtered_envelope: Vec<String> = filtered_msg
                .envelope()
                .to()
                .iter()
                .map(ToString::to_string)
                .collect();
            assert_eq!(
                filtered_envelope,
                vec![
                    "alice@example.com",
                    "user@xn--r8jz45g.jp",
                    "bob@example.com",
                    "secret@example.com",
                ],
                "unexpected filtered envelope for {header_name:?}"
            );
            let filtered_headers = unfolded_headers(&filtered_msg);
            assert_eq!(
                header_line(&filtered_headers, "Bcc"),
                Some(format!("{header_name}: Secret <secret@example.com>").as_str()),
                "unexpected filtered headers for {header_name:?}:\n{filtered_headers}"
            );
            assert!(!filtered_headers.contains("overridden@example.com"));
        }
    }

    #[tokio::test]
    async fn build_message_keep_bcc_encodes_non_ascii_raw_bcc_with_punycode_and_rfc2047_display_name()
     {
        let unicode_name_and_idn = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .header("Bcc", "José <agent@例え.jp>")
            .subject("Unicode name and IDN raw Bcc")
            .text_body("Hello");

        let msg = build_message(&unicode_name_and_idn, BccHeader::Keep)
            .await
            .unwrap();
        let envelope: Vec<String> = msg
            .envelope()
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(envelope, vec!["alice@example.com", "agent@xn--r8jz45g.jp"]);
        let headers = unfolded_headers(&msg);
        assert_eq!(
            header_line(&headers, "Bcc"),
            Some("Bcc: =?utf-8?b?Sm9zw6k=?= <agent@xn--r8jz45g.jp>"),
            "unexpected headers:\n{headers}"
        );

        let bare_idn = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .header("bcc", "alice@Example.COM, agent@例え.jp")
            .subject("Bare IDN raw Bcc")
            .text_body("Hello");

        let bare_msg = build_message(&bare_idn, BccHeader::Keep).await.unwrap();
        let bare_headers = unfolded_headers(&bare_msg);
        assert_eq!(
            header_line(&bare_headers, "Bcc"),
            Some("Bcc: agent@xn--r8jz45g.jp"),
            "unexpected headers:\n{bare_headers}"
        );

        // Pure-ASCII pre-encoded RFC 2047 raw Bcc (including when a non-ASCII duplicate
        // is filtered out leaving only pure-ASCII segments) stays verbatim without double-encoding.
        let ascii_rfc2047 = Email::new()
            .from("sender@example.com")
            .to("user@例え.jp")
            .header(
                "bcc",
                "user@例え.jp, =?UTF-8?B?Sm9zw6k=?= <secret@example.com>",
            )
            .subject("Verbatim ASCII RFC 2047 raw Bcc")
            .text_body("Hello");

        let ascii_msg = build_message(&ascii_rfc2047, BccHeader::Keep)
            .await
            .unwrap();
        let ascii_headers = unfolded_headers(&ascii_msg);
        assert_eq!(
            header_line(&ascii_headers, "Bcc"),
            Some("bcc: =?UTF-8?B?Sm9zw6k=?= <secret@example.com>"),
            "unexpected headers:\n{ascii_headers}"
        );
    }

    #[tokio::test]
    async fn build_message_keep_bcc_rejects_non_ascii_raw_bcc_with_pre_encoded_display_name() {
        for raw_bcc in [
            "=?UTF-8?B?Sm9zw6k=?= <agent@例え.jp>",
            "=?utf-8?q?Jos=C3=A9?= <agent@例え.jp>",
            "\"foo=? =?UTF-8?B?Sm9zw6k=?=\" <agent@例え.jp>",
            "=?UTF-8?B?Sm9zw6k=?= <secret@example.com>, agent@例え.jp",
        ] {
            let email = Email::new()
                .from("sender@example.com")
                .to("alice@example.com")
                .header("Bcc", raw_bcc)
                .subject("Mixed RFC 2047 and non-ASCII raw Bcc")
                .text_body("Hello");

            let err = build_message(&email, BccHeader::Keep).await.unwrap_err();
            assert!(
                matches!(err, MailError::BuildError(ref msg) if msg == "Cannot safely encode non-ASCII raw Bcc header"),
                "unexpected error for {raw_bcc:?}: {err:?}"
            );
        }
    }

    #[tokio::test]
    async fn build_message_keep_bcc_allows_literal_equals_question_in_unicode_display_name() {
        let email = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .header("Bcc", "\"José=?\" <agent@example.com>")
            .subject("Literal =? in Unicode display name")
            .text_body("Hello");

        let msg = build_message(&email, BccHeader::Keep).await.unwrap();
        let envelope: Vec<String> = msg
            .envelope()
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(envelope, vec!["alice@example.com", "agent@example.com"]);

        let headers = unfolded_headers(&msg);
        assert_eq!(
            header_line(&headers, "Bcc"),
            Some("Bcc: =?utf-8?b?Sm9zw6k9Pw==?= <agent@example.com>"),
            "unexpected headers:\n{headers}"
        );
    }

    #[tokio::test]
    async fn build_message_keep_bcc_rejects_unparseable_non_ascii_raw_bcc() {
        for raw_bcc in ["undisclosed-café:;", "not-an-address-例え"] {
            let email = Email::new()
                .from("sender@example.com")
                .to("alice@example.com")
                .header("Bcc", raw_bcc)
                .subject("Unparseable non-ASCII raw Bcc")
                .text_body("Hello");

            let err = build_message(&email, BccHeader::Keep).await.unwrap_err();
            assert!(
                matches!(err, MailError::BuildError(ref msg) if msg == "Cannot safely encode non-ASCII raw Bcc header"),
                "unexpected error for {raw_bcc:?}: {err:?}"
            );
        }

        let ascii_unparseable = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .header("Bcc", "undisclosed-recipients:;")
            .subject("Unparseable pure-ASCII raw Bcc")
            .text_body("Hello");

        let msg = build_message(&ascii_unparseable, BccHeader::Keep)
            .await
            .unwrap();
        let headers = unfolded_headers(&msg);
        assert_eq!(
            header_line(&headers, "Bcc"),
            Some("Bcc: undisclosed-recipients:;")
        );
    }

    #[test]
    fn contains_rfc2047_encoded_word_handles_repeated_incomplete_starts_and_embedded_tokens() {
        let repeated_incomplete = "=?a?b?".repeat(10_000);
        assert!(!contains_rfc2047_encoded_word(&repeated_incomplete));
        assert!(!contains_rfc2047_encoded_word("José=?"));
        assert!(!contains_rfc2047_encoded_word("=?UTF-8?B??="));
        assert!(!contains_rfc2047_encoded_word("=?UTF-8?B?a b?="));
        assert!(!contains_rfc2047_encoded_word("=?UTF-8?B?a?b?="));
        assert!(!contains_rfc2047_encoded_word("=?UTF-8?X?YQ==?="));

        assert!(contains_rfc2047_encoded_word("=?a?b?=?UTF-8?B?Sm9zw6k=?="));
        assert!(contains_rfc2047_encoded_word(
            "=?UTF-8?B?a?b?==?UTF-8?B?YQ==?="
        ));
        assert!(contains_rfc2047_encoded_word("=?utf-8?q?Jos=C3=A9?="));
    }

    #[tokio::test]
    async fn build_message_emits_unique_custom_headers_in_deterministic_insertion_order() {
        let email = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .subject("Ordered headers")
            .text_body("Hello")
            .header("X-Z-First", "1")
            .header("X-A-Second", "2")
            .header("X-M-Third", "3");

        for mode in [BccHeader::Strip, BccHeader::Keep] {
            let message = build_message(&email, mode).await.unwrap();
            let headers = unfolded_headers(&message);
            let idx_z = headers.find("X-Z-First: 1\r\n").unwrap();
            let idx_a = headers.find("X-A-Second: 2\r\n").unwrap();
            let idx_m = headers.find("X-M-Third: 3\r\n").unwrap();
            assert!(
                idx_z < idx_a && idx_a < idx_m,
                "expected deterministic insertion order:\n{headers}"
            );
        }
    }

    #[tokio::test]
    async fn build_message_preserves_in_place_order_for_raw_recipient_header_overrides() {
        let email = Email::new()
            .from("sender@example.com")
            .to("ignored@example.com")
            .subject("In-place raw recipient order")
            .text_body("Hello")
            .header("X-First", "1")
            .header("To", "bob@example.com")
            .header("X-Middle", "2")
            .header("Cc", "carol@example.com")
            .header("Bcc", "secret@example.com")
            .header("X-Last", "3");

        // SMTP (Strip): raw To and Cc keep their exact positions; Bcc stays stripped
        // while still present in the envelope.
        let smtp_msg = build_message(&email, BccHeader::Strip).await.unwrap();
        let smtp_envelope: Vec<String> = smtp_msg
            .envelope()
            .to()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            smtp_envelope,
            vec!["bob@example.com", "carol@example.com", "secret@example.com"]
        );
        let smtp_headers = unfolded_headers(&smtp_msg);
        let idx_first = smtp_headers.find("X-First: 1\r\n").unwrap();
        let idx_to = smtp_headers.find("To: bob@example.com\r\n").unwrap();
        let idx_mid = smtp_headers.find("X-Middle: 2\r\n").unwrap();
        let idx_cc = smtp_headers.find("Cc: carol@example.com\r\n").unwrap();
        let idx_last = smtp_headers.find("X-Last: 3\r\n").unwrap();
        assert!(
            idx_first < idx_to && idx_to < idx_mid && idx_mid < idx_cc && idx_cc < idx_last,
            "expected in-place raw recipient header order in SMTP MIME:\n{smtp_headers}"
        );
        assert_eq!(header_line(&smtp_headers, "Bcc"), None);

        // Gmail (Keep): raw To, Cc, and Bcc all keep their exact positions in-place.
        let gmail_msg = build_message(&email, BccHeader::Keep).await.unwrap();
        let gmail_headers = unfolded_headers(&gmail_msg);
        let g_first = gmail_headers.find("X-First: 1\r\n").unwrap();
        let g_to = gmail_headers.find("To: bob@example.com\r\n").unwrap();
        let g_mid = gmail_headers.find("X-Middle: 2\r\n").unwrap();
        let g_cc = gmail_headers.find("Cc: carol@example.com\r\n").unwrap();
        let g_bcc = gmail_headers.find("Bcc: secret@example.com\r\n").unwrap();
        let g_last = gmail_headers.find("X-Last: 3\r\n").unwrap();
        assert!(
            g_first < g_to && g_to < g_mid && g_mid < g_cc && g_cc < g_bcc && g_bcc < g_last,
            "expected in-place raw recipient header order in Gmail MIME:\n{gmail_headers}"
        );

        // Non-ASCII raw Bcc normalized to Punycode mailboxes must also stay in-place
        // between X-First and X-Last in Gmail mode, while remaining stripped in SMTP mode.
        let idn_bcc_email = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .subject("In-place non-ASCII raw Bcc")
            .text_body("Hello")
            .header("X-First", "1")
            .header("Bcc", "agent@例え.jp")
            .header("X-Last", "2");

        let gmail_idn = build_message(&idn_bcc_email, BccHeader::Keep)
            .await
            .unwrap();
        let gmail_idn_headers = unfolded_headers(&gmail_idn);
        let idx_1 = gmail_idn_headers.find("X-First: 1\r\n").unwrap();
        let idx_bcc = gmail_idn_headers
            .find("Bcc: agent@xn--r8jz45g.jp\r\n")
            .unwrap();
        let idx_2 = gmail_idn_headers.find("X-Last: 2\r\n").unwrap();
        assert!(
            idx_1 < idx_bcc && idx_bcc < idx_2,
            "expected X-First < Punycode Bcc < X-Last in Gmail MIME:\n{gmail_idn_headers}"
        );

        let smtp_idn = build_message(&idn_bcc_email, BccHeader::Strip)
            .await
            .unwrap();
        let smtp_idn_headers = unfolded_headers(&smtp_idn);
        assert_eq!(header_line(&smtp_idn_headers, "Bcc"), None);
        assert!(
            smtp_idn_headers.find("X-First: 1\r\n").unwrap()
                < smtp_idn_headers.find("X-Last: 2\r\n").unwrap()
        );
    }

    #[tokio::test]
    async fn build_message_replaces_prebuilt_header_in_place_and_preserves_custom_header_order() {
        let email = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .subject("Initial subject")
            .text_body("Hello")
            .header("X-First", "1")
            .header("Subject", "Override")
            .header("X-Last", "2");

        for mode in [BccHeader::Strip, BccHeader::Keep] {
            let message = build_message(&email, mode).await.unwrap();
            let headers = unfolded_headers(&message);

            let subject_lines: Vec<&str> = headers
                .split("\r\n")
                .filter(|line| line.to_ascii_lowercase().starts_with("subject:"))
                .collect();
            assert_eq!(subject_lines, vec!["Subject: Override"]);

            let idx_subject = headers.find("Subject: Override\r\n").unwrap();
            let idx_first = headers.find("X-First: 1\r\n").unwrap();
            let idx_last = headers.find("X-Last: 2\r\n").unwrap();
            assert!(
                idx_subject < idx_first && idx_first < idx_last,
                "expected prebuilt Subject replaced in place before X-First < X-Last:\n{headers}"
            );
        }
    }

    #[tokio::test]
    async fn build_message_rejects_duplicate_custom_and_recipient_override_headers() {
        let cases = [
            Email::new()
                .from("sender@example.com")
                .to("alice@example.com")
                .subject("Exact duplicate")
                .text_body("Hello")
                .header("X-Tag", "one")
                .header("X-Tag", "two"),
            Email::new()
                .from("sender@example.com")
                .to("alice@example.com")
                .subject("Case-insensitive duplicate")
                .text_body("Hello")
                .header("X-Tag", "one")
                .header("x-tag", "two"),
            Email::new()
                .from("sender@example.com")
                .to("alice@example.com")
                .subject("Duplicate raw To")
                .text_body("Hello")
                .header("To", "bob@example.com")
                .header("to", "carol@example.com"),
            Email::new()
                .from("sender@example.com")
                .to("alice@example.com")
                .subject("Duplicate raw Cc")
                .text_body("Hello")
                .header("Cc", "bob@example.com")
                .header("cc", "carol@example.com"),
            Email::new()
                .from("sender@example.com")
                .to("alice@example.com")
                .subject("Duplicate raw Bcc")
                .text_body("Hello")
                .header("Bcc", "bob@example.com")
                .header("bcc", "carol@example.com"),
        ];

        for email in cases {
            for (mode, label) in [(BccHeader::Strip, "SMTP"), (BccHeader::Keep, "Gmail")] {
                let err = build_message(&email, mode)
                    .await
                    .expect_err("duplicate header names must be rejected");
                assert!(
                    matches!(err, MailError::UnsupportedFeature(ref msg) if msg.contains(label) && msg.contains("duplicate header")),
                    "unexpected error for {label}: {err:?}"
                );
            }
        }
    }

    #[tokio::test]
    async fn validate_message_catches_non_io_build_errors_without_reading_attachments() {
        let base = Email::new()
            .from("sender@example.com")
            .to("alice@example.com")
            .subject("Preflight")
            .text_body("Hello");

        // Unparseable non-ASCII raw Bcc fails Keep (Gmail) and passes Strip (SMTP)
        let bad_bcc = base.clone().header("Bcc", "not a mailbox ☃");
        assert!(matches!(
            validate_message(&bad_bcc, BccHeader::Keep),
            Err(MailError::BuildError(ref msg)) if msg == "Cannot safely encode non-ASCII raw Bcc header"
        ));
        assert!(validate_message(&bad_bcc, BccHeader::Strip).is_ok());

        // Un-rewritable raw recipient duplicate fails both modes
        let bad_cc = base
            .clone()
            .header("Cc", "alice@example.com,\u{00a0}Bob <bob@example.com>");
        for mode in [BccHeader::Strip, BccHeader::Keep] {
            assert!(matches!(
                validate_message(&bad_cc, mode),
                Err(MailError::BuildError(ref msg)) if msg == "Cannot safely deduplicate raw recipient header"
            ));
        }

        // Invalid inline attachment content_id fails both modes
        let bad_cid = base.clone().attachment(
            Attachment::from_bytes("logo.png", vec![1, 2, 3])
                .inline()
                .content_id("bad cid"),
        );
        for mode in [BccHeader::Strip, BccHeader::Keep] {
            assert!(matches!(
                validate_message(&bad_cid, mode),
                Err(MailError::BuildError(_))
            ));
        }

        // Invalid custom header name fails both modes
        let bad_header_name = base.clone().header("X Bad", "value");
        for mode in [BccHeader::Strip, BccHeader::Keep] {
            assert!(matches!(
                validate_message(&bad_header_name, mode),
                Err(MailError::BuildError(_))
            ));
        }

        // Unparseable raw To override with no Cc/Bcc fails envelope construction in both modes
        let no_envelope_to = base.clone().header("To", "undisclosed-recipients:;");
        for mode in [BccHeader::Strip, BccHeader::Keep] {
            assert!(matches!(
                validate_message(&no_envelope_to, mode),
                Err(MailError::LettreBuildError(_))
            ));
        }

        // Lazy attachment with deleted file passes sync preflight (no file I/O)
        // and only fails when build_message reads the file.
        let path = std::env::temp_dir().join(format!(
            "missive-lettre-mime-preflight-lazy-{}.txt",
            std::process::id()
        ));
        std::fs::write(&path, b"payload").unwrap();
        let lazy_email = base
            .clone()
            .attachment(Attachment::from_path_lazy(&path).unwrap());
        std::fs::remove_file(&path).unwrap();

        assert!(validate_message(&lazy_email, BccHeader::Strip).is_ok());
        assert!(validate_message(&lazy_email, BccHeader::Keep).is_ok());
        assert!(matches!(
            build_message(&lazy_email, BccHeader::Strip).await,
            Err(MailError::AttachmentFileNotFound(_))
        ));
    }
}
