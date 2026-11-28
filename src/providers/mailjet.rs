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
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::email::{Email, PreparedEmail};
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

const MAILJET_API_URL: &str = "https://api.mailjet.com/v3.1";
const MAX_ERROR_ITEMS: usize = 8;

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

    async fn build_message(&self, email: &Email) -> Result<MailjetMessage, MailError> {
        let from = email.from.as_ref().ok_or(MailError::MissingField("from"))?;

        if email.to.is_empty() {
            return Err(MailError::MissingField("to"));
        }

        let recipients = email.deduplicated_recipients();

        let mut message = MailjetMessage {
            from: MailjetAddress {
                email: from.to_ascii()?,
                name: from.name.clone().unwrap_or_default(),
            },
            to: recipients
                .to
                .into_iter()
                .map(|a| {
                    Ok(MailjetAddress {
                        email: a.to_ascii()?,
                        name: a.name.clone().unwrap_or_default(),
                    })
                })
                .collect::<Result<_, MailError>>()?,
            cc: if recipients.cc.is_empty() {
                None
            } else {
                Some(
                    recipients
                        .cc
                        .into_iter()
                        .map(|a| {
                            Ok(MailjetAddress {
                                email: a.to_ascii()?,
                                name: a.name.clone().unwrap_or_default(),
                            })
                        })
                        .collect::<Result<_, MailError>>()?,
                )
            },
            bcc: if recipients.bcc.is_empty() {
                None
            } else {
                Some(
                    recipients
                        .bcc
                        .into_iter()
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
            headers: super::OrderedHeaders::from_unique_headers(&email.headers, "Mailjet")?,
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
        let template_id = super::option_i64(email, "template_id")?;
        let template_error_deliver = super::option_bool(email, "template_error_deliver")?;
        let template_error_reporting = super::option_str(email, "template_error_reporting")?;

        if let Some(template_id) = template_id {
            message.template_id = Some(template_id);
            message.template_language = Some(true);
            message.template_error_deliver = template_error_deliver;

            if let Some(email_str) = template_error_reporting {
                message.template_error_reporting = Some(MailjetAddress {
                    email: email_str.to_string(),
                    name: String::new(),
                });
            }
        }

        message.variables = super::option_object(email, "variables")?.cloned();
        message.custom_id = super::option_str(email, "custom_id")?.map(str::to_owned);

        if let Some(event_payload) = email.provider_options.get("event_payload") {
            match event_payload {
                Value::String(s) => message.event_payload = Some(s.clone()),
                Value::Object(_) => {
                    // Serialize map to JSON string
                    message.event_payload = Some(serde_json::to_string(event_payload)?);
                }
                _ => {
                    return Err(super::invalid_provider_option(
                        "event_payload",
                        "string or JSON object",
                    ));
                }
            }
        }

        message.track_opens = super::option_bool(email, "track_opens")?;
        message.track_clicks = super::option_bool(email, "track_clicks")?;
        message.url_tags = super::option_str(email, "url_tags")?.map(str::to_owned);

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

        let (error_code, error_msg) = match msg.errors.as_deref() {
            Some(errors) if !errors.is_empty() => (
                first_mailjet_error_code(errors),
                format_mailjet_errors(errors),
            ),
            Some(_) => (
                None,
                "provider returned error details on message".to_string(),
            ),
            None if msg.status.trim().is_empty() => {
                (None, "missing message status in response".to_string())
            }
            None => match known_mailjet_status(&msg.status) {
                Some(status) => (None, format!("unexpected message status: {status}")),
                None => (None, "unexpected message status".to_string()),
            },
        };

        Err(match error_code {
            Some(code) => {
                MailError::provider_with_code("mailjet", code, error_msg, Some(status_code))
            }
            None => MailError::provider_with_status("mailjet", error_msg, status_code),
        })
    }

    fn map_batch_outcomes(
        messages: &[MailjetMessageResult],
        status_code: u16,
    ) -> (Vec<Result<DeliveryResult, MailError>>, bool) {
        let mut outcomes = Vec::with_capacity(messages.len());
        let mut has_failure = false;

        for msg in messages {
            let outcome = Self::parse_message_result(msg, status_code, true);
            if outcome.is_err() {
                has_failure = true;
            }
            outcomes.push(outcome);
        }

        (outcomes, has_failure)
    }

    fn parse_error_response(body: &MailjetResponse, status_code: u16) -> MailError {
        for msg in body.messages.as_deref().unwrap_or(&[]) {
            if let Some(errors) = msg.errors.as_deref() {
                if !errors.is_empty() {
                    let message = format_mailjet_errors(errors);
                    return match first_mailjet_error_code(errors) {
                        Some(code) => MailError::provider_with_code(
                            "mailjet",
                            code,
                            message,
                            Some(status_code),
                        ),
                        None => MailError::provider_with_status("mailjet", message, status_code),
                    };
                }
            }
        }

        match known_mailjet_error_code(body.error_code.as_deref()) {
            Some(code) => MailError::provider_with_code(
                "mailjet",
                code,
                format!("[{code}] request rejected (HTTP {status_code})"),
                Some(status_code),
            ),
            None => MailError::provider_with_status(
                "mailjet",
                format!("request rejected (HTTP {status_code})"),
                status_code,
            ),
        }
    }
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for MailjetMailer {
    fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
        PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
        for email in emails {
            super::ensure_unique_header_names(&email.headers, "Mailjet")?;
        }
        Ok(())
    }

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
            .basic_auth(&self.api_key, Some(&self.secret_key))
            .json(&request)
            .send()
            .await?;

        let status = response.status();
        let status_code = status.as_u16();

        if status.is_success() {
            let body: MailjetResponse = super::read_bounded_json(response, "mailjet").await?;
            let messages = body.messages.as_deref().unwrap_or(&[]);
            let [msg] = messages else {
                return Err(MailError::provider_with_status(
                    "mailjet",
                    format!(
                        "unexpected messages array length in response: expected 1, got {}",
                        messages.len()
                    ),
                    status_code,
                ));
            };
            Self::parse_message_result(msg, status_code, false)
        } else {
            let bytes = super::read_bounded_bytes(response, "mailjet").await?;
            let Ok(body) = serde_json::from_slice::<MailjetResponse>(&bytes) else {
                return Err(super::unparseable_json_error("mailjet", status_code));
            };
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
            .basic_auth(&self.api_key, Some(&self.secret_key))
            .json(&request)
            .send()
            .await?;

        let status = response.status();
        let status_code = status.as_u16();

        if status.is_success() {
            let body: MailjetResponse = super::read_bounded_json(response, "mailjet").await?;
            let messages = body.messages.as_deref().unwrap_or(&[]);
            if messages.len() != emails.len() {
                return Err(MailError::provider_with_status(
                    "mailjet",
                    format!(
                        "batch response length mismatch: expected {}, got {}",
                        emails.len(),
                        messages.len()
                    ),
                    status_code,
                ));
            }

            let (outcomes, has_failure) = Self::map_batch_outcomes(messages, status_code);
            if has_failure {
                Err(MailError::batch_failure("mailjet", outcomes))
            } else {
                outcomes.into_iter().collect()
            }
        } else {
            let bytes = super::read_bounded_bytes(response, "mailjet").await?;
            let Ok(body) = serde_json::from_slice::<MailjetResponse>(&bytes) else {
                return Err(super::unparseable_json_error("mailjet", status_code));
            };
            let messages = body.messages.as_deref().unwrap_or(&[]);
            if !messages.is_empty() && messages.len() == emails.len() {
                let (outcomes, has_failure) = Self::map_batch_outcomes(messages, status_code);
                if has_failure {
                    return Err(MailError::batch_failure("mailjet", outcomes));
                }
            }
            Err(Self::parse_error_response(&body, status_code))
        }
    }

    fn provider_name(&self) -> &'static str {
        "mailjet"
    }
}

fn known_mailjet_status(raw: &str) -> Option<&'static str> {
    match raw.trim() {
        "success" => Some("success"),
        "error" => Some("error"),
        _ => None,
    }
}

fn known_mailjet_error_code(raw: Option<&str>) -> Option<&'static str> {
    match raw?.trim() {
        "mj-0001" => Some("mj-0001"),
        "mj-0002" => Some("mj-0002"),
        "mj-0003" => Some("mj-0003"),
        "mj-0004" => Some("mj-0004"),
        "mj-0005" => Some("mj-0005"),
        "mj-0006" => Some("mj-0006"),
        "mj-0007" => Some("mj-0007"),
        "mj-0008" => Some("mj-0008"),
        "mj-0009" => Some("mj-0009"),
        "mj-0010" => Some("mj-0010"),
        "mj-0011" => Some("mj-0011"),
        "mj-0012" => Some("mj-0012"),
        "mj-0013" => Some("mj-0013"),
        "mj-0014" => Some("mj-0014"),
        "mj-0015" => Some("mj-0015"),
        "mj-0016" => Some("mj-0016"),
        "mj-0017" => Some("mj-0017"),
        "mj-0018" => Some("mj-0018"),
        "mj-0019" => Some("mj-0019"),
        "mj-0020" => Some("mj-0020"),
        "mj-0021" => Some("mj-0021"),
        "mj-0022" => Some("mj-0022"),
        "mj-0023" => Some("mj-0023"),
        "mj-0024" => Some("mj-0024"),
        "mj-0025" => Some("mj-0025"),
        "mj-0026" => Some("mj-0026"),
        "mj-0027" => Some("mj-0027"),
        "mj-0028" => Some("mj-0028"),
        "mj-0029" => Some("mj-0029"),
        "mj-0030" => Some("mj-0030"),
        "send-0001" => Some("send-0001"),
        "send-0002" => Some("send-0002"),
        "send-0003" => Some("send-0003"),
        "send-0004" => Some("send-0004"),
        "send-0005" => Some("send-0005"),
        "send-0006" => Some("send-0006"),
        "send-0007" => Some("send-0007"),
        "send-0008" => Some("send-0008"),
        "send-0009" => Some("send-0009"),
        "send-0010" => Some("send-0010"),
        _ => None,
    }
}

fn first_mailjet_error_code(errors: &[MailjetError]) -> Option<&'static str> {
    errors
        .iter()
        .take(MAX_ERROR_ITEMS)
        .find_map(|err| known_mailjet_error_code(err.error_code.as_deref()))
}

fn format_mailjet_errors(errors: &[MailjetError]) -> String {
    let mut parts = Vec::new();
    for err in errors.iter().take(MAX_ERROR_ITEMS) {
        let code = known_mailjet_error_code(err.error_code.as_deref());
        match (code, err.status_code) {
            (Some(code), _) => parts.push(format!("[{code}]")),
            (None, Some(status)) => parts.push(format!("status={status}")),
            (None, None) => {}
        }
    }

    if parts.is_empty() {
        "message rejected".to_string()
    } else {
        format!("{} message rejected", parts.join("; "))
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
    headers: Option<super::OrderedHeaders>,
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
    variables: Option<serde_json::Map<String, Value>>,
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
    messages: Option<Vec<MailjetMessageResult>>,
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
    status_code: Option<u16>,
}
