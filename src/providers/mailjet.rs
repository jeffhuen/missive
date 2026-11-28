//! Mailjet API provider.
//!
//! For reference: [Mailjet API docs](https://dev.mailjet.com/guides/#send-api-v3-1)
//!
//! # Example
//!
//! ```rust,ignore
//! use missive::providers::MailjetMailer;
//!
//! let mailer = MailjetMailer::new("api_key", "secret_key");
//! ```
//!
//! ## Provider Options
//!
//! Mailjet-specific options can be set via `provider_option`:
//!
//! ```rust,ignore
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .subject("Hello")
//!     .provider_option("template_id", 123)
//!     .provider_option("template_error_deliver", true)
//!     .provider_option("template_error_reporting", "developer@example.com")
//!     .provider_option("variables", json!({"firstname": "John", "lastname": "Doe"}))
//!     .provider_option("custom_id", "my-custom-id")
//!     .provider_option("event_payload", "custom-payload-string")
//!     .provider_option("track_opens", false)
//!     .provider_option("track_clicks", false)
//!     .provider_option("url_tags", "utm_source=transactional");
//! ```
//!
//! ## Provider Options Reference
//!
//! * `template_id` (integer) - ID of the template to use
//! * `template_error_deliver` (boolean) - Send even if template has errors
//! * `template_error_reporting` (string) - Email address to notify on template errors
//! * `variables` (map) - Key/value variables for template substitution
//! * `custom_id` (string) - Custom ID for tracking
//! * `event_payload` (string or map) - Custom payload for webhook events
//! * `track_opens` (boolean) - Enable or disable open tracking
//! * `track_clicks` (boolean) - Enable or disable click tracking
//! * `url_tags` (string) - URL query parameters to append to message links

use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::email::{Email, PreparedEmail};
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

const MAILJET_API_URL: &str = "https://api.mailjet.com/v3.1";
const MAX_ERROR_MESSAGE_CHARS: usize = 256;

/// Mailjet API email provider.
#[must_use = "MailjetMailer configuration methods return a modified mailer; chain or assign the returned value"]
pub struct MailjetMailer {
    api_key: String,
    secret_key: String,
    client: super::HttpClient,
    base_url: String,
}

impl MailjetMailer {
    /// Create a new Mailjet mailer with the given API key and secret key.
    pub fn new(api_key: impl Into<String>, secret_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            secret_key: secret_key.into(),
            client: super::default_http_client(),
            base_url: MAILJET_API_URL.to_string(),
        }
    }

    /// Create with a custom reqwest client.
    pub fn with_client(
        api_key: impl Into<String>,
        secret_key: impl Into<String>,
        client: Client,
    ) -> Self {
        Self {
            api_key: api_key.into(),
            secret_key: secret_key.into(),
            client: client.into(),
            base_url: MAILJET_API_URL.to_string(),
        }
    }

    /// Set a custom base URL (for testing).
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }

    fn auth_header(&self) -> String {
        let credentials = format!("{}:{}", self.api_key, self.secret_key);
        format!("Basic {}", BASE64.encode(credentials.as_bytes()))
    }

    async fn build_message(&self, email: &Email) -> Result<MailjetMessage, MailError> {
        let from = email.from.as_ref().ok_or(MailError::MissingField("from"))?;

        if email.to.is_empty() {
            return Err(MailError::MissingField("to"));
        }

        let mut message = MailjetMessage {
            from: MailjetAddress {
                email: from.to_ascii()?,
                name: from.name.clone().unwrap_or_default(),
            },
            to: email
                .to
                .iter()
                .map(|a| {
                    Ok(MailjetAddress {
                        email: a.to_ascii()?,
                        name: a.name.clone().unwrap_or_default(),
                    })
                })
                .collect::<Result<_, MailError>>()?,
            cc: if email.cc.is_empty() {
                None
            } else {
                Some(
                    email
                        .cc
                        .iter()
                        .map(|a| {
                            Ok(MailjetAddress {
                                email: a.to_ascii()?,
                                name: a.name.clone().unwrap_or_default(),
                            })
                        })
                        .collect::<Result<_, MailError>>()?,
                )
            },
            bcc: if email.bcc.is_empty() {
                None
            } else {
                Some(
                    email
                        .bcc
                        .iter()
                        .map(|a| {
                            Ok(MailjetAddress {
                                email: a.to_ascii()?,
                                name: a.name.clone().unwrap_or_default(),
                            })
                        })
                        .collect::<Result<_, MailError>>()?,
                )
            },
            reply_to: match email.reply_to.first() {
                Some(a) => Some(MailjetAddress {
                    email: a.to_ascii()?,
                    name: a.name.clone().unwrap_or_default(),
                }),
                None => None,
            },
            subject: email.subject.clone(),
            text_part: email.text_body.clone(),
            html_part: email.html_body.clone(),
            headers: if email.headers.is_empty() {
                None
            } else {
                Some(email.headers.clone())
            },
            attachments: None,
            inlined_attachments: None,
            template_id: None,
            template_language: None,
            template_error_deliver: None,
            template_error_reporting: None,
            variables: None,
            custom_id: None,
            event_payload: None,
            track_opens: None,
            track_clicks: None,
            url_tags: None,
        };

        // Add attachments
        if !email.attachments.is_empty() {
            let (inline, regular): (Vec<_>, Vec<_>) = email
                .attachments
                .iter()
                .partition(|a| a.disposition == crate::attachment::AttachmentType::Inline);

            if !regular.is_empty() {
                let mut attachments = Vec::with_capacity(regular.len());
                for a in regular {
                    attachments.push(MailjetAttachment {
                        content_type: a.content_type.clone(),
                        filename: a.filename.clone(),
                        base64_content: a.base64_data_async().await?,
                        content_id: a.content_id.clone().unwrap_or_else(|| a.filename.clone()),
                    });
                }
                message.attachments = Some(attachments);
            }

            if !inline.is_empty() {
                let mut attachments = Vec::with_capacity(inline.len());
                for a in inline {
                    attachments.push(MailjetAttachment {
                        content_type: a.content_type.clone(),
                        filename: a.filename.clone(),
                        base64_content: a.base64_data_async().await?,
                        content_id: a.content_id.clone().unwrap_or_else(|| a.filename.clone()),
                    });
                }
                message.inlined_attachments = Some(attachments);
            }
        }

        // Provider-specific options
        if let Some(template_id) = email.provider_options.get("template_id") {
            message.template_id = template_id.as_i64();
            message.template_language = Some(true);

            // Template error handling
            if let Some(deliver) = email.provider_options.get("template_error_deliver") {
                message.template_error_deliver = deliver.as_bool();
            }

            if let Some(reporting) = email.provider_options.get("template_error_reporting") {
                if let Some(email_str) = reporting.as_str() {
                    message.template_error_reporting = Some(MailjetAddress {
                        email: email_str.to_string(),
                        name: String::new(),
                    });
                }
            }
        }

        if let Some(variables) = email.provider_options.get("variables") {
            message.variables = Some(variables.clone());
        }

        if let Some(custom_id) = email.provider_options.get("custom_id") {
            message.custom_id = custom_id.as_str().map(|s| s.to_string());
        }

        if let Some(event_payload) = email.provider_options.get("event_payload") {
            if let Some(s) = event_payload.as_str() {
                message.event_payload = Some(s.to_string());
            } else {
                // Serialize map to JSON string
                message.event_payload = Some(serde_json::to_string(event_payload)?);
            }
        }

        if let Some(track_opens) = email.provider_options.get("track_opens") {
            message.track_opens = track_opens.as_bool();
        }

        if let Some(track_clicks) = email.provider_options.get("track_clicks") {
            message.track_clicks = track_clicks.as_bool();
        }

        if let Some(url_tags) = email.provider_options.get("url_tags") {
            message.url_tags = url_tags.as_str().map(ToOwned::to_owned);
        }

        Ok(message)
    }

    fn parse_message_result(
        msg: &MailjetMessageResult,
        status_code: u16,
        include_status: bool,
    ) -> Result<DeliveryResult, MailError> {
        if msg.status == "success" && msg.errors.is_none() {
            if let Some(message_id) = msg
                .to
                .as_ref()
                .and_then(|to| to.first())
                .and_then(|t| t.message_id)
                .filter(|&id| id > 0)
            {
                let provider_response = if include_status {
                    serde_json::json!({
                        "provider": "mailjet",
                        "status": msg.status,
                    })
                } else {
                    serde_json::json!({ "provider": "mailjet" })
                };
                return Ok(DeliveryResult::with_response(
                    message_id.to_string(),
                    provider_response,
                ));
            }

            return Err(MailError::provider_with_status(
                "mailjet",
                "missing MessageID in response",
                status_code,
            ));
        }

        let error_msg = match msg.errors.as_deref() {
            Some(errors) if !errors.is_empty() => format_mailjet_errors(errors),
            Some(_) => "provider returned error details on message".to_string(),
            None if msg.status.trim().is_empty() => {
                "missing message status in response".to_string()
            }
            None => format!(
                "unexpected message status: {}",
                sanitize_provider_message(&msg.status)
            ),
        };

        Err(MailError::provider_with_status(
            "mailjet",
            error_msg,
            status_code,
        ))
    }

    fn parse_error_response(body: &MailjetResponse, status_code: u16) -> MailError {
        for msg in &body.messages {
            if let Some(errors) = msg.errors.as_deref() {
                if !errors.is_empty() {
                    return MailError::provider_with_status(
                        "mailjet",
                        format_mailjet_errors(errors),
                        status_code,
                    );
                }
            }
        }

        let error_msg = match (
            body.error_code
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty()),
            body.error_message
                .as_deref()
                .map(str::trim)
                .filter(|m| !m.is_empty()),
        ) {
            (Some(code), Some(msg)) => format!(
                "[{}] {}",
                sanitize_provider_message(code),
                sanitize_provider_message(msg)
            ),
            (None, Some(msg)) => sanitize_provider_message(msg),
            (Some(code), None) => format!("[{}] Request failed", sanitize_provider_message(code)),
            (None, None) => "Unknown error".to_string(),
        };

        MailError::provider_with_status("mailjet", error_msg, status_code)
    }
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for MailjetMailer {
    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let message = self.build_message(email).await?;
        let request = MailjetRequest {
            messages: vec![message],
        };

        let url = format!("{}/send", self.base_url);
        let response = self
            .client
            .post(&url)
            .header("Authorization", self.auth_header())
            .header("Content-Type", "application/json")
            .header("User-Agent", format!("missive/{}", crate::VERSION))
            .json(&request)
            .send()
            .await?;

        let status = response.status();
        let status_code = status.as_u16();

        if status.is_success() {
            let body: MailjetResponse = response.json().await?;
            let Some(msg) = body.messages.first() else {
                return Err(MailError::provider_with_status(
                    "mailjet",
                    "empty messages array in response",
                    status_code,
                ));
            };
            Self::parse_message_result(msg, status_code, false)
        } else {
            let body: MailjetResponse = response.json().await.unwrap_or_default();
            Err(Self::parse_error_response(&body, status_code))
        }
    }

    async fn deliver_many_prepared(
        &self,
        emails: &[PreparedEmail],
    ) -> Result<Vec<DeliveryResult>, MailError> {
        self.validate_batch(emails)?;

        if emails.is_empty() {
            return Ok(vec![]);
        }

        let mut messages = Vec::with_capacity(emails.len());
        for email in emails {
            messages.push(self.build_message(email).await?);
        }
        let request = MailjetRequest { messages };

        let url = format!("{}/send", self.base_url);
        let response = self
            .client
            .post(&url)
            .header("Authorization", self.auth_header())
            .header("Content-Type", "application/json")
            .header("User-Agent", format!("missive/{}", crate::VERSION))
            .json(&request)
            .send()
            .await?;

        let status = response.status();
        let status_code = status.as_u16();

        if status.is_success() {
            let body: MailjetResponse = response.json().await?;
            if body.messages.len() != emails.len() {
                return Err(MailError::provider_with_status(
                    "mailjet",
                    format!(
                        "batch response length mismatch: expected {}, got {}",
                        emails.len(),
                        body.messages.len()
                    ),
                    status_code,
                ));
            }

            let mut outcomes = Vec::with_capacity(body.messages.len());
            let mut has_failure = false;

            for msg in &body.messages {
                let outcome = Self::parse_message_result(msg, status_code, true);
                if outcome.is_err() {
                    has_failure = true;
                }
                outcomes.push(outcome);
            }

            if has_failure {
                Err(MailError::batch_failure("mailjet", outcomes))
            } else {
                outcomes.into_iter().collect()
            }
        } else {
            let body: MailjetResponse = response.json().await.unwrap_or_default();
            Err(Self::parse_error_response(&body, status_code))
        }
    }

    fn provider_name(&self) -> &'static str {
        "mailjet"
    }
}

fn format_mailjet_errors(errors: &[MailjetError]) -> String {
    let parts: Vec<String> = errors
        .iter()
        .filter_map(|e| {
            let msg = sanitize_provider_message(&e.error_message);
            match e
                .error_code
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty())
            {
                Some(code) => Some(format!("[{}] {}", sanitize_provider_message(code), msg)),
                None if !e.error_message.trim().is_empty() => Some(msg),
                None => None,
            }
        })
        .collect();

    if parts.is_empty() {
        "Unknown error".to_string()
    } else {
        sanitize_provider_message(&parts.join("; "))
    }
}

fn is_token_delimiter(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | ':'
        )
}

fn looks_like_email(token: &str) -> bool {
    let trimmed = token.trim_matches(|c: char| matches!(c, '.' | '!' | '?' | '\''));
    let Some((local, domain)) = trimmed.split_once('@') else {
        return false;
    };
    !local.is_empty() && !domain.is_empty()
}

fn sanitize_provider_message(raw: &str) -> String {
    fn push_bounded(out: &mut String, count: &mut usize, text: &str) -> bool {
        for ch in text.chars() {
            if *count >= MAX_ERROR_MESSAGE_CHARS {
                return true;
            }
            out.push(ch);
            *count += 1;
        }
        false
    }

    let mut out = String::with_capacity(raw.len().min(MAX_ERROR_MESSAGE_CHARS));
    let mut count = 0usize;
    let mut pending_space = false;
    let mut truncated = false;
    let mut chars = raw.char_indices().peekable();

    while let Some((start, ch)) = chars.next() {
        if ch.is_control() || ch.is_whitespace() {
            if count > 0 {
                pending_space = true;
            }
            continue;
        }

        if pending_space {
            if push_bounded(&mut out, &mut count, " ") {
                truncated = true;
                break;
            }
            pending_space = false;
        }

        if is_token_delimiter(ch) {
            let mut buf = [0u8; 4];
            if push_bounded(&mut out, &mut count, ch.encode_utf8(&mut buf)) {
                truncated = true;
                break;
            }
            continue;
        }

        let mut end = start + ch.len_utf8();
        while let Some(&(next_idx, next_ch)) = chars.peek() {
            if next_ch.is_control() || is_token_delimiter(next_ch) {
                break;
            }
            end = next_idx + next_ch.len_utf8();
            chars.next();
        }

        let token = &raw[start..end];
        if looks_like_email(token) {
            let lead_trimmed = token.trim_start_matches(['.', '!', '?', '\'']);
            let lead_len = token.len() - lead_trimmed.len();
            let core = lead_trimmed.trim_end_matches(['.', '!', '?', '\'']);
            let trail_start = lead_len + core.len();
            if push_bounded(&mut out, &mut count, &token[..lead_len])
                || push_bounded(&mut out, &mut count, "[redacted]")
                || push_bounded(&mut out, &mut count, &token[trail_start..])
            {
                truncated = true;
                break;
            }
        } else if push_bounded(&mut out, &mut count, token) {
            truncated = true;
            break;
        }
    }

    if out.is_empty() {
        "Unknown error".to_string()
    } else if truncated {
        format!("{}...", out.trim_end())
    } else {
        out
    }
}

// ============================================================================
// Mailjet API Types
// ============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct MailjetRequest {
    messages: Vec<MailjetMessage>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct MailjetMessage {
    from: MailjetAddress,
    to: Vec<MailjetAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cc: Option<Vec<MailjetAddress>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bcc: Option<Vec<MailjetAddress>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<MailjetAddress>,
    subject: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    text_part: Option<String>,
    #[serde(rename = "HTMLPart", skip_serializing_if = "Option::is_none")]
    html_part: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    headers: Option<std::collections::HashMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachments: Option<Vec<MailjetAttachment>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    inlined_attachments: Option<Vec<MailjetAttachment>>,
    #[serde(rename = "TemplateID", skip_serializing_if = "Option::is_none")]
    template_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    template_language: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    template_error_deliver: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    template_error_reporting: Option<MailjetAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    variables: Option<Value>,
    #[serde(rename = "CustomID", skip_serializing_if = "Option::is_none")]
    custom_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    event_payload: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    track_opens: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    track_clicks: Option<bool>,
    #[serde(rename = "URLTags", skip_serializing_if = "Option::is_none")]
    url_tags: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct MailjetAddress {
    email: String,
    name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct MailjetAttachment {
    content_type: String,
    filename: String,
    #[serde(rename = "Base64Content")]
    base64_content: String,
    #[serde(rename = "ContentId")]
    content_id: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct MailjetResponse {
    #[serde(default)]
    messages: Vec<MailjetMessageResult>,
    #[serde(default)]
    error_message: Option<String>,
    #[serde(default)]
    error_code: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct MailjetMessageResult {
    #[serde(default)]
    status: String,
    #[serde(default)]
    to: Option<Vec<MailjetRecipientResult>>,
    #[serde(default)]
    errors: Option<Vec<MailjetError>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct MailjetRecipientResult {
    #[serde(default, rename = "MessageID")]
    message_id: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct MailjetError {
    #[serde(default)]
    error_code: Option<String>,
    #[serde(default)]
    error_message: String,
}
