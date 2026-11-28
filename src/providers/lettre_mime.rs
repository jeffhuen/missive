//! Shared MIME assembly for SMTP and Gmail.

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
    let mut builder = Message::builder()
        .from(address_to_mailbox(from)?)
        .subject(&email.subject);
    for to in &email.to {
        builder = builder.to(address_to_mailbox(to)?);
    }
    for cc in &email.cc {
        builder = builder.cc(address_to_mailbox(cc)?);
    }
    for bcc in &email.bcc {
        builder = builder.bcc(address_to_mailbox(bcc)?);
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
