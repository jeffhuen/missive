//! Amazon Simple Email Service (SES) API provider.
//!
//! For reference: [Amazon SES API docs](https://docs.aws.amazon.com/ses/latest/APIReference/Welcome.html)
//!
//! This adapter uses the SES SendRawEmail action and generates SMTP-style MIME messages.
//! It implements AWS Signature v4 for authentication.
//!
//! # Example
//!
//! ```rust
//! use missive::providers::AmazonSesMailer;
//!
//! let mailer = AmazonSesMailer::new("us-east-1", "AKIAIOSFODNN7EXAMPLE", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY");
//! # let _ = mailer;
//! ```
//!
//! ## Configuration
//!
//! * `region` - AWS region (e.g., "us-east-1", "eu-west-1")
//! * `access_key` - IAM access key ID
//! * `secret` - IAM secret access key
//!
//! ## Provider Options
//!
//! ```rust
//! use missive::Email;
//! use serde_json::json;
//!
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .subject("Hello")
//!     .provider_option("tags", vec![
//!         json!({"name": "campaign", "value": "welcome"}),
//!         json!({"name": "env", "value": "production"})
//!     ])
//!     .provider_option("configuration_set_name", "my-config-set")
//!     .provider_option("security_token", "session-token-for-iam-role");
//! # assert_eq!(email.subject_line(), "Hello");
//! ```
//!
//! ## Provider Options Reference
//!
//! * `tags` (list[{name, value}]) - Message tags for tracking
//! * `configuration_set_name` (string) - SES configuration set name
//! * `security_token` (string) - Temporary security token for IAM roles
//!
//! ## IAM Role Authentication
//!
//! When using IAM roles (e.g., on EC2 or ECS), fetch temporary credentials and pass
//! the security token via provider options:
//!
//! ```rust
//! use missive::Email;
//!
//! let temporary_session_token = "IQoJb3JpZ2luX2VjE...";
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .subject("Hello")
//!     .provider_option("security_token", temporary_session_token);
//! # assert!(email.provider_options().contains_key("security_token"));
//! ```

use std::collections::HashSet;
use std::fmt::Write as _;

use async_trait::async_trait;
use base64::Engine;
use hmac::{Hmac, Mac};
use jiff::Timestamp;
use reqwest::Client;
use sha2::{Digest, Sha256};

use crate::address::{encode_rfc2047_phrase, validate_header_component};
use crate::email::{Email, PreparedEmail};
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

const SERVICE_NAME: &str = "ses";
const ACTION: &str = "SendRawEmail";
const VERSION: &str = "2010-12-01";
const ENCODING: &str = "AWS4-HMAC-SHA256";
type HmacSha256 = Hmac<Sha256>;

/// Amazon SES API email provider.
#[must_use = "AmazonSesMailer configuration methods return a modified mailer; chain or assign the returned value"]
pub struct AmazonSesMailer {
    region: String,
    access_key: String,
    secret: String,
    host: Option<String>,
    client: super::HttpClient,
    // Optional config
    ses_source: Option<String>,
    ses_source_arn: Option<String>,
    ses_from_arn: Option<String>,
    ses_return_path_arn: Option<String>,
}

impl std::fmt::Debug for AmazonSesMailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AmazonSesMailer")
            .field("region", &self.region)
            .field("host", &super::RedactedOptional(&self.host))
            .field("access_key", &super::REDACTED)
            .field("secret", &super::REDACTED)
            .field("has_ses_source", &self.ses_source.is_some())
            .field("has_ses_source_arn", &self.ses_source_arn.is_some())
            .field("has_ses_from_arn", &self.ses_from_arn.is_some())
            .field(
                "has_ses_return_path_arn",
                &self.ses_return_path_arn.is_some(),
            )
            .finish_non_exhaustive()
    }
}

impl AmazonSesMailer {
    /// Create a new Amazon SES mailer.
    pub fn new(
        region: impl Into<String>,
        access_key: impl Into<String>,
        secret: impl Into<String>,
    ) -> Self {
        Self {
            region: region.into(),
            access_key: access_key.into(),
            secret: secret.into(),
            host: None,
            client: super::default_http_client(),
            ses_source: None,
            ses_source_arn: None,
            ses_from_arn: None,
            ses_return_path_arn: None,
        }
    }

    /// Create with a custom reqwest client.
    pub fn with_client(
        region: impl Into<String>,
        access_key: impl Into<String>,
        secret: impl Into<String>,
        client: Client,
    ) -> Self {
        Self {
            region: region.into(),
            access_key: access_key.into(),
            secret: secret.into(),
            host: None,
            client: client.into(),
            ses_source: None,
            ses_source_arn: None,
            ses_from_arn: None,
            ses_return_path_arn: None,
        }
    }

    /// Set a custom host (for testing or VPC endpoints).
    pub fn host(mut self, host: impl Into<String>) -> Self {
        self.host = Some(host.into());
        self
    }

    /// Set the SES Source parameter.
    pub fn ses_source(mut self, source: impl Into<String>) -> Self {
        self.ses_source = Some(source.into());
        self
    }

    /// Set the SES SourceArn parameter.
    pub fn ses_source_arn(mut self, arn: impl Into<String>) -> Self {
        self.ses_source_arn = Some(arn.into());
        self
    }

    /// Set the SES FromArn parameter.
    pub fn ses_from_arn(mut self, arn: impl Into<String>) -> Self {
        self.ses_from_arn = Some(arn.into());
        self
    }

    /// Set the SES ReturnPathArn parameter.
    pub fn ses_return_path_arn(mut self, arn: impl Into<String>) -> Self {
        self.ses_return_path_arn = Some(arn.into());
        self
    }

    fn base_url(&self) -> String {
        match &self.host {
            Some(host) => host.clone(),
            None => format!("https://email.{}.amazonaws.com", self.region),
        }
    }

    fn host_header(&self) -> String {
        format!("email.{}.amazonaws.com", self.region)
    }

    async fn build_body(&self, email: &Email) -> Result<String, MailError> {
        let raw_message = build_mime_message(email).await?;
        let encoded = base64::engine::general_purpose::STANDARD.encode(&raw_message);

        let mut params = vec![
            ("Action".to_string(), ACTION.to_string()),
            ("Version".to_string(), VERSION.to_string()),
            ("RawMessage.Data".to_string(), encoded),
        ];

        for (index, destination) in email.unique_recipients().into_iter().enumerate() {
            params.push((
                format!("Destinations.member.{}", index + 1),
                destination.to_ascii()?,
            ));
        }

        // Optional SES parameters
        if let Some(ref source) = self.ses_source {
            params.push(("Source".to_string(), source.clone()));
        }
        if let Some(ref source_arn) = self.ses_source_arn {
            params.push(("SourceArn".to_string(), source_arn.clone()));
        }
        if let Some(ref from_arn) = self.ses_from_arn {
            params.push(("FromArn".to_string(), from_arn.clone()));
        }
        if let Some(ref return_path_arn) = self.ses_return_path_arn {
            params.push(("ReturnPathArn".to_string(), return_path_arn.clone()));
        }

        // Provider options: configuration_set_name
        if let Some(name) = super::option_str(email, "configuration_set_name")? {
            params.push(("ConfigurationSetName".to_string(), name.to_string()));
        }

        // Provider options: tags
        if let Some(tags) = super::option_name_value_list(email, "tags")? {
            for (i, (name, value)) in tags.into_iter().enumerate() {
                let index = i + 1;
                params.push((format!("Tags.member.{}.Name", index), name));
                params.push((format!("Tags.member.{}.Value", index), value));
            }
        }

        // Sort params and encode
        params.sort_by(|a, b| a.0.cmp(&b.0));
        let body = params
            .iter()
            .map(|(k, v)| format!("{}={}", k, urlencoding::encode(v)))
            .collect::<Vec<_>>()
            .join("&");

        Ok(body)
    }

    fn sign_request(
        &self,
        body: &str,
        date_time: Timestamp,
        security_token: Option<&str>,
    ) -> Result<Vec<(String, String)>, MailError> {
        let host = self.host_header();
        let amz_date_str = amz_datetime(date_time);
        let date = amz_date(date_time);

        // Build headers map
        let mut headers = vec![
            (
                "Content-Type".to_string(),
                "application/x-www-form-urlencoded".to_string(),
            ),
            ("Host".to_string(), host),
            ("X-Amz-Date".to_string(), amz_date_str.clone()),
            ("Content-Length".to_string(), body.len().to_string()),
        ];

        // Add security token if present
        if let Some(token) = security_token {
            headers.push(("X-Amz-Security-Token".to_string(), token.to_string()));
        }

        // Sort headers for canonical request
        headers.sort_by_key(|(name, _)| name.to_lowercase());

        // Build signed headers list
        let signed_headers = headers
            .iter()
            .map(|(k, _)| k.to_lowercase())
            .collect::<Vec<_>>()
            .join(";");

        // Build canonical headers string
        let canonical_headers = headers
            .iter()
            .map(|(k, v)| format!("{}:{}", k.to_lowercase(), v))
            .collect::<Vec<_>>()
            .join("\n");

        // Hash the body
        let body_hash = hex_sha256(body.as_bytes());

        // Build canonical request
        let canonical_request = format!(
            "POST\n/\n\n{}\n\n{}\n{}",
            canonical_headers, signed_headers, body_hash
        );

        let request_hash = hex_sha256(canonical_request.as_bytes());

        // Build string to sign
        let credential_scope = format!("{}/{}/{}/aws4_request", date, self.region, SERVICE_NAME);
        let string_to_sign = format!(
            "{}\n{}\n{}\n{}",
            ENCODING, amz_date_str, credential_scope, request_hash
        );

        // Generate signature
        let signature = self.generate_signature(&string_to_sign, date_time)?;

        // Build authorization header
        let authorization = format!(
            "{} Credential={}/{}, SignedHeaders={}, Signature={}",
            ENCODING, self.access_key, credential_scope, signed_headers, signature
        );

        headers.push(("Authorization".to_string(), authorization));

        Ok(headers)
    }

    fn generate_signature(
        &self,
        string_to_sign: &str,
        date_time: Timestamp,
    ) -> Result<String, MailError> {
        let date = amz_date(date_time);

        // AWS4 + secret
        let k_secret = format!("AWS4{}", self.secret);

        // Sign date
        let k_date = hmac_sha256(k_secret.as_bytes(), date.as_bytes())?;

        // Sign region
        let k_region = hmac_sha256(&k_date, self.region.as_bytes())?;

        // Sign service
        let k_service = hmac_sha256(&k_region, SERVICE_NAME.as_bytes())?;

        // Sign "aws4_request"
        let k_signing = hmac_sha256(&k_service, b"aws4_request")?;

        // Sign the string to sign
        let signature = hmac_sha256(&k_signing, string_to_sign.as_bytes())?;

        Ok(hex::encode(signature))
    }
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Result<Vec<u8>, MailError> {
    let mut mac = HmacSha256::new_from_slice(key)
        .map_err(|_| MailError::Internal("HMAC-SHA256 key initialization failed".into()))?;
    mac.update(data);
    Ok(mac.finalize().into_bytes().to_vec())
}

fn hex_sha256(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

fn amz_date(ts: Timestamp) -> String {
    ts.strftime("%Y%m%d").to_string()
}

fn amz_datetime(ts: Timestamp) -> String {
    ts.strftime("%Y%m%dT%H%M%SZ").to_string()
}

fn encoded_header_value(field: &str, value: &str) -> Result<String, MailError> {
    validate_header_component(field, value)?;

    if value.is_ascii() {
        Ok(value.to_string())
    } else {
        Ok(encode_rfc2047_phrase(value))
    }
}

fn validate_header_name(name: &str) -> Result<(), MailError> {
    if name.is_empty() || !name.bytes().all(|b| matches!(b, b'!'..=b'~') && b != b':') {
        return Err(MailError::BuildError(format!(
            "Invalid header name: {name}"
        )));
    }

    Ok(())
}

fn push_header(message: &mut String, name: &str, value: &str) -> Result<(), MailError> {
    validate_header_name(name)?;
    let value = encoded_header_value(name, value)?;
    let _ = write!(message, "{name}: {value}\r\n");
    Ok(())
}

fn quoted_parameter(value: &str) -> Result<String, MailError> {
    validate_header_component("MIME parameter", value)?;
    Ok(value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn content_disposition(kind: &str, filename: &str) -> Result<String, MailError> {
    validate_header_component("attachment filename", filename)?;

    if filename.is_ascii() {
        Ok(format!(
            "Content-Disposition: {kind}; filename=\"{}\"\r\n",
            quoted_parameter(filename)?
        ))
    } else {
        Ok(format!(
            "Content-Disposition: {kind}; filename*=UTF-8''{}\r\n",
            urlencoding::encode(filename)
        ))
    }
}

fn content_id_header(content_id: &str) -> Result<String, MailError> {
    validate_header_component("attachment content ID", content_id)?;
    if content_id.contains('<') || content_id.contains('>') {
        return Err(MailError::BuildError(
            "attachment content ID must not contain angle brackets".into(),
        ));
    }

    Ok(format!("Content-ID: <{content_id}>\r\n"))
}

fn push_wrapped_base64(message: &mut String, encoded: &str) {
    if encoded.is_empty() {
        message.push_str("\r\n");
        return;
    }

    for chunk in encoded.as_bytes().chunks(76) {
        // The base64 encoder emits ASCII, so this borrows the chunk without allocation.
        message.push_str(&String::from_utf8_lossy(chunk));
        message.push_str("\r\n");
    }
}

fn push_text_body(message: &mut String, kind: &str, body: &str) {
    let _ = write!(
        message,
        "Content-Type: text/{kind}; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n"
    );
    push_wrapped_base64(
        message,
        &base64::engine::general_purpose::STANDARD.encode(body.as_bytes()),
    );
}

async fn push_inline_attachments(
    message: &mut String,
    related_boundary: &str,
    email: &Email,
) -> Result<(), MailError> {
    for attachment in email.attachments.iter().filter(|a| a.is_inline()) {
        let _ = write!(message, "--{related_boundary}\r\n");
        validate_header_component("attachment content type", &attachment.content_type)?;
        let _ = write!(message, "Content-Type: {}\r\n", attachment.content_type);
        message.push_str("Content-Transfer-Encoding: base64\r\n");
        message.push_str(&content_disposition("inline", &attachment.filename)?);
        if let Some(ref cid) = attachment.content_id {
            message.push_str(&content_id_header(cid)?);
        }
        message.push_str("\r\n");
        push_wrapped_base64(message, &attachment.base64_data_async().await?);
    }

    let _ = write!(message, "--{related_boundary}--\r\n");

    Ok(())
}

fn is_ses_single_occurrence_header(lower_name: &str) -> bool {
    matches!(
        lower_name,
        "accept-language"
            | "acceptlanguage"
            | "archived-at"
            | "auto-submitted"
            | "bcc"
            | "bounces-to"
            | "cc"
            | "comments"
            | "content-alternative"
            | "content-base"
            | "content-class"
            | "content-description"
            | "content-disposition"
            | "content-duration"
            | "content-id"
            | "content-language"
            | "content-length"
            | "content-location"
            | "content-md5"
            | "content-transfer-encoding"
            | "content-type"
            | "date"
            | "delivered-to"
            | "disposition-notification-options"
            | "disposition-notification-to"
            | "dkim-signature"
            | "domainkey-signature"
            | "errors-to"
            | "from"
            | "importance"
            | "in-reply-to"
            | "keywords"
            | "list-archive"
            | "list-help"
            | "list-id"
            | "list-owner"
            | "list-post"
            | "list-subscribe"
            | "list-unsubscribe"
            | "list-unsubscribe-post"
            | "message-context"
            | "message-id"
            | "mime-version"
            | "organization"
            | "original-from"
            | "original-message-id"
            | "original-recipient"
            | "original-subject"
            | "precedence"
            | "priority"
            | "references"
            | "reply-to"
            | "return-path"
            | "return-receipt-to"
            | "sender"
            | "sensitivity"
            | "solicitation"
            | "subject"
            | "thread-index"
            | "thread-topic"
            | "to"
            | "user-agent"
            | "vbr-info"
    )
}

fn validate_ses_headers(email: &Email) -> Result<(), MailError> {
    if email.headers.is_empty() {
        return Ok(());
    }

    let mut seen_restricted = HashSet::with_capacity(email.headers.len() + 8);
    // Seed headers that `build_mime_message` emits from structured fields so a
    // custom header cannot duplicate them in the raw MIME output.
    for emitted in ["from", "to", "subject", "mime-version", "content-type"] {
        seen_restricted.insert(emitted.to_string());
    }
    if !email.deduplicated_recipients().cc.is_empty() {
        seen_restricted.insert("cc".to_string());
    }
    if !email.reply_to.is_empty() {
        seen_restricted.insert("reply-to".to_string());
    }
    if email.attachments.is_empty() && !(email.text_body.is_some() && email.html_body.is_some()) {
        seen_restricted.insert("content-transfer-encoding".to_string());
    }

    for (name, _) in &email.headers {
        let lower = name.to_ascii_lowercase();
        if is_ses_single_occurrence_header(&lower) && !seen_restricted.insert(lower) {
            return Err(MailError::UnsupportedFeature(
                "Amazon SES does not support duplicate single-occurrence headers".into(),
            ));
        }
    }

    Ok(())
}

/// Build a MIME message from an Email.
async fn build_mime_message(email: &Email) -> Result<Vec<u8>, MailError> {
    let from = email.from.as_ref().ok_or(MailError::MissingField("from"))?;

    if email.to.is_empty() {
        return Err(MailError::MissingField("to"));
    }

    validate_ses_headers(email)?;

    let mut message = String::new();
    let boundary = format!("----=_Part_{}", uuid::Uuid::new_v4().simple());

    // Headers
    let _ = write!(
        &mut message,
        "From: {}\r\n",
        from.formatted_rfc5322_ascii()?
    );
    let recipients = email.deduplicated_recipients();
    let to_header = super::format_rfc5322_address_list(&recipients.to)?;
    let _ = write!(&mut message, "To: {to_header}\r\n");

    if let Some(cc_header) = super::format_optional_rfc5322_address_list(&recipients.cc)? {
        let _ = write!(&mut message, "Cc: {cc_header}\r\n");
    }

    // BCC is NOT included in headers (that's the point of BCC)
    // But we need to include them as recipients in the RCPT TO command
    // SES handles this via the raw message destinations

    if let Some(reply_to) = email.reply_to.first() {
        let _ = write!(
            &mut message,
            "Reply-To: {}\r\n",
            reply_to.formatted_rfc5322_ascii()?
        );
    }

    push_header(&mut message, "Subject", &email.subject)?;
    message.push_str("MIME-Version: 1.0\r\n");

    // Custom headers
    for (name, value) in &email.headers {
        push_header(&mut message, name, value)?;
    }

    // Determine content structure
    let text_body = email.text_body.as_deref();
    let html_body = email.html_body.as_deref();
    let has_attachments = !email.attachments.is_empty();
    let has_inline = email.attachments.iter().any(|a| a.is_inline());

    if !has_attachments {
        // Simple case: no attachments
        match (text_body, html_body) {
            (Some(text), Some(html)) => {
                // Multipart/alternative
                let _ = write!(
                    &mut message,
                    "Content-Type: multipart/alternative; boundary=\"{boundary}\"\r\n\r\n"
                );

                // Text part
                let _ = write!(&mut message, "--{boundary}\r\n");
                push_text_body(&mut message, "plain", text);

                // HTML part
                let _ = write!(&mut message, "--{boundary}\r\n");
                push_text_body(&mut message, "html", html);

                let _ = write!(&mut message, "--{boundary}--\r\n");
            }
            (None, Some(html)) => {
                push_text_body(&mut message, "html", html);
            }
            (Some(text), None) => {
                push_text_body(&mut message, "plain", text);
            }
            (None, None) => {
                push_text_body(&mut message, "plain", "");
            }
        }
    } else {
        // Complex case: with attachments
        let mixed_boundary = format!("----=_Mixed_{}", uuid::Uuid::new_v4().simple());
        let alt_boundary = format!("----=_Alt_{}", uuid::Uuid::new_v4().simple());
        let related_boundary = format!("----=_Related_{}", uuid::Uuid::new_v4().simple());

        let _ = write!(
            &mut message,
            "Content-Type: multipart/mixed; boundary=\"{mixed_boundary}\"\r\n\r\n"
        );

        // Body part
        let _ = write!(&mut message, "--{mixed_boundary}\r\n");

        match (text_body, html_body) {
            (Some(text), Some(html)) if has_inline => {
                // Use multipart/related for inline attachments
                let _ = write!(
                    &mut message,
                    "Content-Type: multipart/related; boundary=\"{related_boundary}\"\r\n\r\n"
                );

                let _ = write!(&mut message, "--{related_boundary}\r\n");

                // Multipart/alternative inside related
                let _ = write!(
                    &mut message,
                    "Content-Type: multipart/alternative; boundary=\"{alt_boundary}\"\r\n\r\n"
                );

                let _ = write!(&mut message, "--{alt_boundary}\r\n");
                push_text_body(&mut message, "plain", text);

                let _ = write!(&mut message, "--{alt_boundary}\r\n");
                push_text_body(&mut message, "html", html);

                let _ = write!(&mut message, "--{alt_boundary}--\r\n");
                push_inline_attachments(&mut message, &related_boundary, email).await?;
            }
            (None, Some(html)) if has_inline => {
                // Use multipart/related for inline attachments
                let _ = write!(
                    &mut message,
                    "Content-Type: multipart/related; boundary=\"{related_boundary}\"\r\n\r\n"
                );

                let _ = write!(&mut message, "--{related_boundary}\r\n");
                push_text_body(&mut message, "html", html);
                push_inline_attachments(&mut message, &related_boundary, email).await?;
            }
            (Some(text), None) if has_inline => {
                let _ = write!(
                    &mut message,
                    "Content-Type: multipart/related; boundary=\"{related_boundary}\"\r\n\r\n"
                );

                let _ = write!(&mut message, "--{related_boundary}\r\n");
                push_text_body(&mut message, "plain", text);
                push_inline_attachments(&mut message, &related_boundary, email).await?;
            }
            (None, None) if has_inline => {
                let _ = write!(
                    &mut message,
                    "Content-Type: multipart/related; boundary=\"{related_boundary}\"\r\n\r\n"
                );

                let _ = write!(&mut message, "--{related_boundary}\r\n");
                push_text_body(&mut message, "plain", "");
                push_inline_attachments(&mut message, &related_boundary, email).await?;
            }
            (Some(text), Some(html)) => {
                // Multipart/alternative
                let _ = write!(
                    &mut message,
                    "Content-Type: multipart/alternative; boundary=\"{alt_boundary}\"\r\n\r\n"
                );

                let _ = write!(&mut message, "--{alt_boundary}\r\n");
                push_text_body(&mut message, "plain", text);

                let _ = write!(&mut message, "--{alt_boundary}\r\n");
                push_text_body(&mut message, "html", html);

                let _ = write!(&mut message, "--{alt_boundary}--\r\n");
            }
            (None, Some(html)) => {
                push_text_body(&mut message, "html", html);
            }
            (Some(text), None) => {
                push_text_body(&mut message, "plain", text);
            }
            (None, None) => {
                push_text_body(&mut message, "plain", "");
            }
        }

        // Regular attachments
        for attachment in email.attachments.iter().filter(|a| !a.is_inline()) {
            let _ = write!(&mut message, "--{mixed_boundary}\r\n");
            validate_header_component("attachment content type", &attachment.content_type)?;
            let _ = write!(
                &mut message,
                "Content-Type: {}\r\n",
                attachment.content_type
            );
            message.push_str("Content-Transfer-Encoding: base64\r\n");
            message.push_str(&content_disposition("attachment", &attachment.filename)?);
            message.push_str("\r\n");
            push_wrapped_base64(&mut message, &attachment.base64_data_async().await?);
        }

        let _ = write!(&mut message, "--{mixed_boundary}--\r\n");
    }

    Ok(message.into_bytes())
}

fn validate_ses_email(email: &Email) -> Result<(), MailError> {
    if email.from.is_none() {
        return Err(MailError::MissingField("from"));
    }
    if email.to.is_empty() {
        return Err(MailError::MissingField("to"));
    }
    validate_ses_headers(email)?;
    let _ = super::option_str(email, "configuration_set_name")?;
    let _ = super::option_name_value_list(email, "tags")?;
    let _ = super::option_str(email, "security_token")?;
    Ok(())
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for AmazonSesMailer {
    fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
        PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
        for email in emails {
            validate_ses_email(email.as_email())?;
        }
        Ok(())
    }

    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let raw = email.as_email();
        let security_token = super::option_str(raw, "security_token")?;
        let body = self.build_body(raw).await?;
        let date_time = Timestamp::now();

        let headers = self.sign_request(&body, date_time, security_token)?;
        let url = self.base_url();

        let mut request = self.client.post(&url);
        for (name, value) in headers {
            request = request.header(&name, &value);
        }
        request = request.body(body);

        let response = request.send().await?;
        let status = response.status();
        let status_code = status.as_u16();
        let bytes = super::read_bounded_bytes(response, "amazon_ses").await?;
        let xml = std::str::from_utf8(&bytes).ok();

        if status.is_success() {
            let (message_id, request_id) = xml.and_then(parse_ses_success).ok_or_else(|| {
                MailError::provider_with_status(
                    "amazon_ses",
                    format!("SES response missing MessageId (HTTP {status_code})"),
                    status_code,
                )
            })?;

            Ok(DeliveryResult::with_response(
                message_id,
                serde_json::json!({
                    "provider": "amazon_ses",
                    "request_id": request_id,
                }),
            ))
        } else {
            Err(
                match xml.map(parse_ses_error).unwrap_or(SesErrorParse::Invalid) {
                    SesErrorParse::KnownCode(code) => MailError::provider_with_code(
                        "amazon_ses",
                        code,
                        format!("[{code}] SES request rejected (HTTP {status_code})"),
                        Some(status_code),
                    ),
                    SesErrorParse::UnknownCode => MailError::provider_with_status(
                        "amazon_ses",
                        format!("SES request rejected (HTTP {status_code})"),
                        status_code,
                    ),
                    SesErrorParse::Invalid => MailError::provider_with_status(
                        "amazon_ses",
                        format!("Invalid SES error response (HTTP {status_code})"),
                        status_code,
                    ),
                },
            )
        }
    }

    fn provider_name(&self) -> &'static str {
        "amazon_ses"
    }
}

fn parse_ses_success(xml: &str) -> Option<(String, String)> {
    let response = xml_root(xml, "SendRawEmailResponse")?;
    let result = xml_child(response, "SendRawEmailResult")?;
    let message_id = xml_text(xml_child(result, "MessageId")?)?;
    if message_id.trim().is_empty() {
        return None;
    }
    let request_id = xml_child(response, "ResponseMetadata")
        .and_then(|metadata| xml_child(metadata, "RequestId"))
        .and_then(xml_text)
        .unwrap_or_default();
    Some((message_id, request_id))
}

#[derive(Debug, PartialEq, Eq)]
enum SesErrorParse {
    KnownCode(&'static str),
    UnknownCode,
    Invalid,
}

fn known_ses_error_code(raw: &str) -> Option<&'static str> {
    match raw.trim() {
        "AccessDenied" => Some("AccessDenied"),
        "AccessDeniedException" => Some("AccessDeniedException"),
        "AccountSendingPaused" => Some("AccountSendingPaused"),
        "AccountSendingPausedException" => Some("AccountSendingPausedException"),
        "AlreadyExistsException" => Some("AlreadyExistsException"),
        "AuthFailure" => Some("AuthFailure"),
        "Blocked" => Some("Blocked"),
        "CannotDeleteException" => Some("CannotDeleteException"),
        "ConfigurationSetDoesNotExist" => Some("ConfigurationSetDoesNotExist"),
        "ConfigurationSetDoesNotExistException" => Some("ConfigurationSetDoesNotExistException"),
        "ConfigurationSetSendingPaused" => Some("ConfigurationSetSendingPaused"),
        "ConfigurationSetSendingPausedException" => Some("ConfigurationSetSendingPausedException"),
        "DryRunOperation" => Some("DryRunOperation"),
        "ExpiredToken" => Some("ExpiredToken"),
        "ExpiredTokenException" => Some("ExpiredTokenException"),
        "IdempotentParameterMismatch" => Some("IdempotentParameterMismatch"),
        "IncompleteSignature" => Some("IncompleteSignature"),
        "InternalError" => Some("InternalError"),
        "InternalFailure" => Some("InternalFailure"),
        "InvalidAction" => Some("InvalidAction"),
        "InvalidClientTokenId" => Some("InvalidClientTokenId"),
        "InvalidConfigurationSetException" => Some("InvalidConfigurationSetException"),
        "InvalidParameterCombination" => Some("InvalidParameterCombination"),
        "InvalidParameterValue" => Some("InvalidParameterValue"),
        "InvalidQueryParameter" => Some("InvalidQueryParameter"),
        "InvalidRenderingParameterException" => Some("InvalidRenderingParameterException"),
        "InvalidSignatureException" => Some("InvalidSignatureException"),
        "InvalidTemplateException" => Some("InvalidTemplateException"),
        "LimitExceeded" => Some("LimitExceeded"),
        "LimitExceededException" => Some("LimitExceededException"),
        "MailFromDomainNotVerified" => Some("MailFromDomainNotVerified"),
        "MailFromDomainNotVerifiedException" => Some("MailFromDomainNotVerifiedException"),
        "MalformedQueryString" => Some("MalformedQueryString"),
        "MessageRejected" => Some("MessageRejected"),
        "MissingAction" => Some("MissingAction"),
        "MissingAuthenticationToken" => Some("MissingAuthenticationToken"),
        "MissingParameter" => Some("MissingParameter"),
        "NotAuthorized" => Some("NotAuthorized"),
        "OptInRequired" => Some("OptInRequired"),
        "RequestExpired" => Some("RequestExpired"),
        "RequestThrottled" => Some("RequestThrottled"),
        "RuleSetDoesNotExistException" => Some("RuleSetDoesNotExistException"),
        "ServiceUnavailable" => Some("ServiceUnavailable"),
        "SignatureDoesNotMatch" => Some("SignatureDoesNotMatch"),
        "TemplateDoesNotExistException" => Some("TemplateDoesNotExistException"),
        "Throttling" => Some("Throttling"),
        "ThrottlingException" => Some("ThrottlingException"),
        "UnrecognizedClientException" => Some("UnrecognizedClientException"),
        "ValidationError" => Some("ValidationError"),
        "ValidationException" => Some("ValidationException"),
        _ => None,
    }
}

fn parse_ses_error(xml: &str) -> SesErrorParse {
    let Some(response) = xml_root(xml, "ErrorResponse") else {
        return SesErrorParse::Invalid;
    };
    let Some(("Error", fields, metadata)) = take_xml_element(response) else {
        return SesErrorParse::Invalid;
    };
    let Some(metadata) = skip_xml_misc(metadata) else {
        return SesErrorParse::Invalid;
    };
    if !metadata.is_empty() {
        let Some(("RequestId", request_id, tail)) = take_xml_element(metadata) else {
            return SesErrorParse::Invalid;
        };
        if xml_text(request_id).is_none()
            || !skip_xml_misc(tail).is_some_and(|rest| rest.is_empty())
        {
            return SesErrorParse::Invalid;
        }
    }

    let mut code = None;
    let mut has_message = false;
    let Some(mut fields) = skip_xml_misc(fields) else {
        return SesErrorParse::Invalid;
    };
    while !fields.is_empty() {
        let Some((tag, value, tail)) = take_xml_element(fields) else {
            return SesErrorParse::Invalid;
        };
        let Some(value) = xml_text(value) else {
            return SesErrorParse::Invalid;
        };
        match tag {
            "Code" if code.is_none() && !value.trim().is_empty() => code = Some(value),
            "Message" if !has_message && !value.trim().is_empty() => has_message = true,
            "Type" | "Detail" => (),
            _ => return SesErrorParse::Invalid,
        }
        let Some(next) = skip_xml_misc(tail) else {
            return SesErrorParse::Invalid;
        };
        fields = next;
    }
    let (Some(code), true) = (code, has_message) else {
        return SesErrorParse::Invalid;
    };

    match known_ses_error_code(&code) {
        Some(known) => SesErrorParse::KnownCode(known),
        None => SesErrorParse::UnknownCode,
    }
}

fn xml_root<'xml>(xml: &'xml str, expected: &str) -> Option<&'xml str> {
    let xml = strip_xml_declaration(xml)?;
    let (tag, content, tail) = take_xml_element(xml)?;
    (tag == expected && skip_xml_misc(tail)?.is_empty()).then_some(content)
}

fn xml_child<'xml>(mut xml: &'xml str, expected: &str) -> Option<&'xml str> {
    loop {
        let (tag, content, tail) = take_xml_element(xml)?;
        if tag == expected {
            return Some(content);
        }
        xml = tail;
    }
}

fn strip_xml_declaration(document: &str) -> Option<&str> {
    let xml = document.strip_prefix('\u{feff}').unwrap_or(document);
    let Some(declaration) = xml
        .strip_prefix("<?xml")
        .filter(|tail| tail.starts_with(xml_space))
    else {
        return Some(xml);
    };
    let ("version", "1.0", mut rest) = take_xml_attribute(declaration)? else {
        return None;
    };
    if let Some(("encoding", encoding, tail)) = take_xml_attribute(rest) {
        let supported = encoding.eq_ignore_ascii_case("UTF-8")
            || (encoding.eq_ignore_ascii_case("US-ASCII") && document.is_ascii());
        if !supported {
            return None;
        }
        rest = tail;
    }
    if let Some(("standalone", "yes" | "no", tail)) = take_xml_attribute(rest) {
        rest = tail;
    }
    rest.trim_start_matches(xml_space).strip_prefix("?>")
}

fn skip_xml_misc(mut xml: &str) -> Option<&str> {
    loop {
        xml = xml.trim_start_matches(xml_space);
        if !xml.starts_with("<!--") && !xml.starts_with("<?") {
            return Some(xml);
        }
        xml = skip_xml_markup(xml)?;
    }
}

fn skip_xml_markup(xml: &str) -> Option<&str> {
    if let Some(comment) = xml.strip_prefix("<!--") {
        let (content, tail) = comment.split_once("-->")?;
        return (!content.contains("--")
            && !content.ends_with('-')
            && content.chars().all(xml_char))
        .then_some(tail);
    }
    let (instruction, tail) = xml.strip_prefix("<?")?.split_once("?>")?;
    let target = instruction.split(xml_space).next()?;
    (xml_name(target) && !target.eq_ignore_ascii_case("xml") && instruction.chars().all(xml_char))
        .then_some(tail)
}

// shortcut: SES responses use shallow, unprefixed elements without CDATA or DTDs.
fn take_xml_element(xml: &str) -> Option<(&str, &str, &str)> {
    xml_element(skip_xml_misc(xml)?, 4)
}

fn xml_element(xml: &str, depth: usize) -> Option<(&str, &str, &str)> {
    let xml = xml.strip_prefix('<')?;
    let (tag, mut rest) = xml.split_at(xml.find(|ch| xml_space(ch) || ch == '>' || ch == '/')?);
    if !xml_name(tag) {
        return None;
    }
    let mut names = HashSet::new();
    while let Some((name, value, tail)) = take_xml_attribute(rest) {
        if !names.insert(name) {
            return None;
        }
        decode_xml_entities(value)?;
        rest = tail;
    }
    let rest = rest.trim_start_matches(xml_space);
    if let Some(tail) = rest.strip_prefix("/>") {
        return Some((tag, "", tail));
    }
    let content = rest.strip_prefix('>')?;
    let mut rest = content;
    loop {
        let (text, markup) = rest.split_at(rest.find('<')?);
        decode_xml_text(text)?;
        if let Some(close) = markup.strip_prefix("</") {
            let tail = close
                .strip_prefix(tag)?
                .trim_start_matches(xml_space)
                .strip_prefix('>')?;
            return Some((tag, &content[..content.len() - markup.len()], tail));
        }
        rest = if markup.starts_with("<!--") || markup.starts_with("<?") {
            skip_xml_markup(markup)?
        } else {
            xml_element(markup, depth.checked_sub(1)?)?.2
        };
    }
}

fn take_xml_attribute(rest: &str) -> Option<(&str, &str, &str)> {
    let rest = rest.strip_prefix(xml_space)?.trim_start_matches(xml_space);
    if rest.starts_with(['>', '/', '?']) {
        return None;
    }
    let (name, quoted) = rest.split_once('=')?;
    let name = name.trim_end_matches(xml_space);
    if !xml_name(name) {
        return None;
    }
    let quoted = quoted.trim_start_matches(xml_space);
    let quote = quoted
        .chars()
        .next()
        .filter(|ch| matches!(ch, '\'' | '"'))?;
    let (value, tail) = quoted[1..].split_once(quote)?;
    Some((name, value, tail))
}

fn xml_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\r' | '\n')
}

fn xml_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let start = |byte: u8| byte.is_ascii_alphabetic() || matches!(byte, b'_' | b':');
    bytes.next().is_some_and(start)
        && bytes.all(|byte| start(byte) || byte.is_ascii_digit() || matches!(byte, b'-' | b'.'))
}

fn xml_char(ch: char) -> bool {
    matches!(ch, '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
}

fn xml_text(mut xml: &str) -> Option<String> {
    let mut text = String::new();
    while let Some(pos) = xml.find('<') {
        text.push_str(&decode_xml_text(&xml[..pos])?);
        xml = skip_xml_markup(&xml[pos..])?;
    }
    text.push_str(&decode_xml_text(xml)?);
    Some(text)
}

fn decode_xml_text(value: &str) -> Option<String> {
    if value.contains("]]>") {
        return None;
    }
    decode_xml_entities(value)
}

fn decode_xml_entities(mut value: &str) -> Option<String> {
    if value.contains('<') || !value.chars().all(xml_char) {
        return None;
    }
    let mut decoded = String::new();
    while let Some(pos) = value.find('&') {
        decoded.push_str(&value[..pos]);
        let (entity, rest) = value[pos + 1..].split_once(';')?;
        let ch = match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let digits = entity.strip_prefix('#')?;
                let (digits, radix) = digits
                    .strip_prefix('x')
                    .map_or((digits, 10), |hex| (hex, 16));
                if digits.starts_with('+') {
                    return None;
                }
                let number = u32::from_str_radix(digits, radix).ok()?;
                char::from_u32(number).filter(|&ch| xml_char(ch))?
            }
        };
        decoded.push(ch);
        value = rest;
    }
    decoded.push_str(value);
    Some(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Attachment, Email};

    fn email() -> Email {
        Email::new()
            .from("sender@example.com")
            .to("recipient@example.com")
            .subject("Hello")
            .text_body("Hello")
    }

    #[tokio::test]
    async fn build_mime_rejects_subject_header_injection() {
        let email = email().subject("Hello\r\nBcc: attacker@example.com");
        let err = build_mime_message(&email).await.unwrap_err();

        assert!(matches!(err, MailError::BuildError(message) if message.contains("Subject")));
    }

    #[tokio::test]
    async fn build_mime_rejects_custom_header_injection() {
        let email = email().header("X-Test", "ok\r\nBcc: attacker@example.com");
        let err = build_mime_message(&email).await.unwrap_err();

        assert!(matches!(err, MailError::BuildError(message) if message.contains("X-Test")));
    }

    #[tokio::test]
    async fn build_mime_encodes_non_ascii_subject_and_display_name() {
        let email = email().from(("José", "sender@example.com")).subject("Olá");

        let raw = String::from_utf8(build_mime_message(&email).await.unwrap()).unwrap();

        assert!(raw.contains("From: =?UTF-8?B?Sm9zw6k=?= <sender@example.com>\r\n"));
        assert!(raw.contains("Subject: =?UTF-8?B?T2zDoQ==?=\r\n"));
    }

    #[tokio::test]
    async fn build_mime_rejects_attachment_filename_injection() {
        let attachment =
            Attachment::from_bytes("report.pdf\r\nContent-Type: text/html", b"hello".to_vec());
        let email = email().attachment(attachment);

        let err = build_mime_message(&email).await.unwrap_err();

        assert!(
            matches!(err, MailError::BuildError(message) if message.contains("attachment filename"))
        );
    }

    #[tokio::test]
    async fn build_mime_round_trips_body_bytes_in_each_attachment_layout() {
        let text = "Olá\nhttps://example.com/?a=3D&b=42\n".repeat(3);
        let html = r#"<a href="https://example.com/?a=3D&amp;b=42" title="Olá">Résumé</a>"#;

        for (text, html) in [
            (Some(text.as_str()), None),
            (None, Some(html)),
            (Some(text.as_str()), Some(html)),
        ] {
            for (inline, regular) in [(false, false), (true, false), (false, true), (true, true)] {
                let mut email = email();
                email.text_body = text.map(str::to_owned);
                email.html_body = html.map(str::to_owned);
                if inline {
                    email = email.attachment(
                        Attachment::from_bytes("logo.png", b"image".to_vec())
                            .inline()
                            .content_id("logo"),
                    );
                }
                if regular {
                    email =
                        email.attachment(Attachment::from_bytes("report.pdf", b"report".to_vec()));
                }
                let raw = String::from_utf8(build_mime_message(&email).await.unwrap()).unwrap();
                for (kind, expected) in [("plain", text), ("html", html)] {
                    let Some(expected) = expected else { continue };
                    let headers = format!(
                        "Content-Type: text/{kind}; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n"
                    );
                    let (_, body) = raw.split_once(&headers).unwrap();
                    let encoded = body
                        .split("\r\n--")
                        .next()
                        .unwrap()
                        .trim_end_matches("\r\n");
                    assert_eq!(encoded.split("\r\n").next().unwrap().len(), 76);
                    assert!(encoded.split("\r\n").all(|line| line.len() <= 76));
                    let decoded = base64::engine::general_purpose::STANDARD
                        .decode(encoded.replace("\r\n", ""))
                        .unwrap();
                    assert_eq!(decoded, expected.as_bytes());
                }
            }
        }
    }

    #[tokio::test]
    async fn build_mime_wraps_attachment_base64_lines() {
        let attachment = Attachment::from_bytes("report.txt", vec![b'a'; 80]);
        let email = email().attachment(attachment);

        let raw = String::from_utf8(build_mime_message(&email).await.unwrap()).unwrap();

        for line in raw.lines() {
            if line
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '+' || ch == '/' || ch == '=')
                && line.len() > 76
            {
                panic!("base64 line exceeded 76 characters: {line}");
            }
        }
    }

    #[test]
    fn parse_ses_success_decodes_the_real_message_id_once() {
        let xml = r#"<?xml-stylesheet href="example"?>
            <SendRawEmailResponse><SendRawEmailResult>
                <MessageIdOther>not an ID</MessageIdOther>
                <!-- </SendRawEmailResult> <MessageId>not an ID</MessageId> -->
                <?note <MessageId>not an ID</MessageId>?>
                <MessageId attr="x > y">a&amp;&lt;&gt;&quot;&apos;&#233;&#x1f600;&amp;lt;</MessageId>
            </SendRawEmailResult></SendRawEmailResponse>"#;

        assert_eq!(
            parse_ses_success(xml),
            Some(("a&<>\"'é😀&lt;".into(), String::new()))
        );
        assert_eq!(xml_text("&bogus;"), None);
        assert_eq!(xml_text("&#0;"), None);
    }

    #[test]
    fn xml_allows_cdata_terminator_in_quoted_attributes_only() {
        let xml = r#"<SendRawEmailResponse trace="]]>"><SendRawEmailResult><MessageId>id</MessageId></SendRawEmailResult></SendRawEmailResponse>"#;
        assert_eq!(parse_ses_success(xml), Some(("id".into(), String::new())));
        assert_eq!(xml_text("]]>"), None);
    }

    #[test]
    fn parse_ses_error_extracts_only_allowlisted_code_without_echoing_message() {
        let valid = "<ErrorResponse><Error><Code>MessageRejected</Code><Message>Unverified address: secret@example.com</Message></Error></ErrorResponse>";
        assert_eq!(
            parse_ses_error(valid),
            SesErrorParse::KnownCode("MessageRejected")
        );

        let credential = "<ErrorResponse><Error><Code>re_live_secret_token_1234567890</Code><Message>Denied</Message></Error></ErrorResponse>";
        assert_eq!(parse_ses_error(credential), SesErrorParse::UnknownCode);

        let pii_code = "<ErrorResponse><Error><Code>secret@example.com</Code><Message>Denied</Message></Error></ErrorResponse>";
        assert_eq!(parse_ses_error(pii_code), SesErrorParse::UnknownCode);
    }

    #[test]
    fn parse_ses_error_rejects_invalid_xml_declaration() {
        let xml = "<?xml encoding='UTF-8'?><ErrorResponse><Error><Code>AccessDenied</Code><Message>Denied</Message></Error></ErrorResponse>";
        assert_eq!(parse_ses_error(xml), SesErrorParse::Invalid);
    }

    #[tokio::test]
    async fn build_body_includes_explicit_destinations_for_bcc() {
        let mailer = AmazonSesMailer::new("us-east-1", "key", "secret");
        let email = email().cc("cc@example.com").bcc("blind@example.com");

        let body = mailer.build_body(&email).await.unwrap();

        assert!(body.contains("Destinations.member.1=recipient%40example.com"));
        assert!(body.contains("Destinations.member.2=cc%40example.com"));
        assert!(body.contains("Destinations.member.3=blind%40example.com"));
    }

    #[tokio::test]
    async fn build_mime_keeps_text_only_inline_attachments() {
        let attachment = Attachment::from_bytes("logo.png", b"image".to_vec())
            .inline()
            .content_id("logo");
        let email = email().attachment(attachment);

        let raw = String::from_utf8(build_mime_message(&email).await.unwrap()).unwrap();

        assert!(raw.contains("Content-Disposition: inline; filename=\"logo.png\"\r\n"));
        assert!(raw.contains("Content-ID: <logo>\r\n"));
        assert!(!raw.contains("Content-Disposition: attachment; filename=\"logo.png\"\r\n"));
    }

    #[tokio::test]
    async fn build_mime_keeps_empty_body_inline_attachments() {
        let attachment = Attachment::from_bytes("logo.png", b"image".to_vec())
            .inline()
            .content_id("logo");
        let email = Email::new()
            .from("sender@example.com")
            .to("recipient@example.com")
            .subject("Hello")
            .attachment(attachment);

        let raw = String::from_utf8(build_mime_message(&email).await.unwrap()).unwrap();

        assert!(raw.contains("Content-Disposition: inline; filename=\"logo.png\"\r\n"));
        assert!(raw.contains("Content-ID: <logo>\r\n"));
        assert!(!raw.contains("Content-Disposition: attachment; filename=\"logo.png\"\r\n"));
    }

    #[tokio::test]
    async fn build_body_deduplicates_destinations_and_headers_with_to_cc_bcc_precedence() {
        let mailer = AmazonSesMailer::new("us-east-1", "key", "secret");
        let email = Email::new()
            .from("sender@example.com")
            .to(("Alice Primary", "alice@Example.COM"))
            .to("Alice@example.com")
            .to("user@例え.jp")
            .cc("alice@example.com")
            .cc("bob@example.com")
            .bcc("alice@EXAMPLE.com")
            .bcc("bob@Example.COM")
            .bcc("user@xn--r8jz45g.jp")
            .bcc("blind@example.com")
            .subject("Dedup test")
            .text_body("Hello");

        let body = mailer.build_body(&email).await.unwrap();

        assert!(body.contains("Destinations.member.1=alice%40example.com"));
        assert!(body.contains("Destinations.member.2=Alice%40example.com"));
        assert!(body.contains("Destinations.member.3=user%40xn--r8jz45g.jp"));
        assert!(body.contains("Destinations.member.4=bob%40example.com"));
        assert!(body.contains("Destinations.member.5=blind%40example.com"));
        assert!(!body.contains("Destinations.member.6="));

        let raw = String::from_utf8(build_mime_message(&email).await.unwrap()).unwrap();
        assert!(raw.contains(
            "To: \"Alice Primary\" <alice@example.com>, Alice@example.com, user@xn--r8jz45g.jp\r\n"
        ));
        assert!(raw.contains("Cc: bob@example.com\r\n"));
        assert!(!raw.contains("Bcc:"));
    }

    #[test]
    fn amz_date_and_datetime_format_utc_for_sigv4() {
        let ts: Timestamp = "2026-11-28T04:50:00Z".parse().unwrap();
        assert_eq!(amz_date(ts), "20261128");
        assert_eq!(amz_datetime(ts), "20261128T045000Z");

        let padded: Timestamp = "2024-01-05T03:04:05Z".parse().unwrap();
        assert_eq!(amz_date(padded), "20240105");
        assert_eq!(amz_datetime(padded), "20240105T030405Z");
    }

    #[test]
    fn sign_request_sets_sigv4_date_headers_and_credential_scope() {
        let mailer = AmazonSesMailer::new("us-east-1", "AKIAIOSFODNN7EXAMPLE", "secret");
        let ts: Timestamp = "2026-11-28T04:50:00Z".parse().unwrap();
        let headers = mailer
            .sign_request("Action=SendRawEmail", ts, None)
            .unwrap();

        let amz_date_header = headers
            .iter()
            .find(|(name, _)| name == "X-Amz-Date")
            .map(|(_, value)| value.as_str());
        assert_eq!(amz_date_header, Some("20261128T045000Z"));

        let authorization = headers
            .iter()
            .find(|(name, _)| name == "Authorization")
            .map(|(_, value)| value.as_str())
            .unwrap();
        assert!(authorization.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20261128/us-east-1/ses/aws4_request, SignedHeaders=content-length;content-type;host;x-amz-date, Signature="
        ));
    }
}
