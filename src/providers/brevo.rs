//! Brevo API provider (formerly Sendinblue).
//!
//! For reference: [Brevo API docs](https://developers.brevo.com/reference/sendtransacemail)
//!
//! # Example
//!
//! ```rust,ignore
//! use missive::providers::BrevoMailer;
//!
//! let mailer = BrevoMailer::new("your-api-key");
//! ```
//!
//! ## Provider Options
//!
//! Brevo-specific options can be set via `provider_option`:
//!
//! ```rust,ignore
//! use jiff::{SignedDuration, Timestamp};
//!
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .subject("Hello")
//!     .provider_option("sender_id", 42)
//!     .provider_option("template_id", 123)
//!     .provider_option("params", json!({"name": "John", "order_id": 456}))
//!     .provider_option("tags", vec!["welcome", "onboarding"])
//!     .provider_option("schedule_at", (Timestamp::now() + SignedDuration::from_hours(1)).to_string());
//! ```
//!
//! Brevo attachments expose only a filename and content; inline disposition and
//! custom content IDs are not represented in its transactional email API.
//!
//! ## Provider Options Reference
//!
//! * `sender_id` (integer) - Use a sender ID instead of email address
//! * `template_id` (integer) - ID of the active transactional email template
//! * `params` (map) - Key/value attributes to customize the template
//! * `tags` (list[string]) - Tags for filtering in Brevo dashboard
//! * `schedule_at` (string) - RFC3339 UTC datetime to schedule the email
//!
//! ## Using Template Default Sender
//!
//! When using a template, you can omit the sender and use the template's
//! default sender by setting the from email to "TEMPLATE":
//!
//! ```rust,ignore
//! let email = Email::new()
//!     .from(("", "TEMPLATE"))  // Uses template's default sender
//!     .to("recipient@example.com")
//!     .provider_option("template_id", 123);
//! ```

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::address::Address;
use crate::email::{Email, PreparedEmail};
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

const BREVO_BASE_URL: &str = "https://api.brevo.com/v3";
const BREVO_API_ENDPOINT: &str = "/smtp/email";

/// Brevo API email provider.
#[must_use = "BrevoMailer configuration methods return a modified mailer; chain or assign the returned value"]
pub struct BrevoMailer {
    api_key: String,
    base_url: String,
    client: super::HttpClient,
}

impl BrevoMailer {
    /// Create a new Brevo mailer with the given API key.
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            base_url: BREVO_BASE_URL.to_string(),
            client: super::default_http_client(),
        }
    }

    /// Create with a custom reqwest client.
    pub fn with_client(api_key: impl Into<String>, client: Client) -> Self {
        Self {
            api_key: api_key.into(),
            base_url: BREVO_BASE_URL.to_string(),
            client: client.into(),
        }
    }

    /// Set a custom base URL (for testing or EU endpoint).
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }

    async fn build_request(&self, email: &Email) -> Result<BrevoRequest, MailError> {
        let from = email.from.as_ref().ok_or(MailError::MissingField("from"))?;

        if email.to.is_empty() {
            return Err(MailError::MissingField("to"));
        }

        let recipients = email.deduplicated_recipients();
        let sender_id = super::option_i64(email, "sender_id")?;

        let mut request = BrevoRequest {
            sender: prepare_sender(from, sender_id)?,
            to: recipients
                .to
                .into_iter()
                .map(prepare_recipient)
                .collect::<Result<_, _>>()?,
            cc: if recipients.cc.is_empty() {
                None
            } else {
                Some(
                    recipients
                        .cc
                        .into_iter()
                        .map(prepare_recipient)
                        .collect::<Result<_, _>>()?,
                )
            },
            bcc: if recipients.bcc.is_empty() {
                None
            } else {
                Some(
                    recipients
                        .bcc
                        .into_iter()
                        .map(prepare_recipient)
                        .collect::<Result<_, _>>()?,
                )
            },
            reply_to: email.reply_to.first().map(prepare_recipient).transpose()?,
            subject: if email.subject.is_empty() {
                None
            } else {
                Some(email.subject.clone())
            },
            text_content: email.text_body.clone(),
            html_content: email.html_body.clone(),
            template_id: super::option_i64(email, "template_id")?,
            headers: super::OrderedHeaders::from_unique_headers(&email.headers, "Brevo")?,
            params: super::option_object(email, "params")?.cloned(),
            tags: super::option_string_list(email, "tags")?,
            attachment: None,
            scheduled_at: super::option_str(email, "schedule_at")?.map(str::to_owned),
        };

        // Add attachments
        if !email.attachments.is_empty() {
            let mut attachments = Vec::with_capacity(email.attachments.len());
            for a in &email.attachments {
                attachments.push(BrevoAttachment {
                    name: a.filename.clone(),
                    content: a.base64_data_async().await?,
                });
            }
            request.attachment = Some(attachments);
        }

        Ok(request)
    }
}

/// Check if sender should use template default (email is "TEMPLATE").
fn is_template_sender(from: &crate::Address) -> bool {
    from.email == "TEMPLATE"
}

fn prepare_sender(
    from: &crate::Address,
    sender_id: Option<i64>,
) -> Result<Option<BrevoSender>, MailError> {
    // When from email is "TEMPLATE", don't send sender - use template default
    if is_template_sender(from) {
        return Ok(None);
    }

    if let Some(id) = sender_id {
        return Ok(Some(BrevoSender {
            id: Some(id),
            email: Some(from.to_ascii()?),
            name: None,
        }));
    }

    Ok(Some(BrevoSender {
        id: None,
        email: Some(from.to_ascii()?),
        name: from.name.clone(),
    }))
}

fn attachments_equal(lhs: &[crate::Attachment], rhs: &[crate::Attachment]) -> bool {
    lhs.len() == rhs.len()
        && lhs.iter().zip(rhs.iter()).all(|(a, b)| {
            a.filename == b.filename
                && a.content_type == b.content_type
                && a.data.as_ref() == b.data.as_ref()
                && a.path == b.path
                && a.disposition == b.disposition
                && a.content_id == b.content_id
                && a.headers == b.headers
        })
}

fn prepare_recipient(addr: &crate::Address) -> Result<BrevoRecipient, MailError> {
    Ok(BrevoRecipient {
        email: addr.to_ascii()?,
        name: addr.name.clone(),
    })
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for BrevoMailer {
    fn prepare_email(
        &self,
        mut email: Email,
        default_from: Option<Address>,
    ) -> Result<PreparedEmail, MailError> {
        if email.from.is_none() {
            email.from = default_from;
        }

        if email.from.as_ref().is_some_and(is_template_sender) {
            PreparedEmail::with_default_from_allowing_unvalidated_from(
                email,
                None,
                self.provider_name(),
            )
        } else {
            PreparedEmail::with_default_from(email, None)
        }
    }

    fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
        PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
        for email in emails {
            super::ensure_unique_header_names(&email.headers, "Brevo")?;
        }
        Ok(())
    }

    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let request = self.build_request(email).await?;
        let url = format!("{}{}", self.base_url, BREVO_API_ENDPOINT);

        let response = self
            .client
            .post(&url)
            .header("Accept", "application/json")
            .header("Api-Key", &self.api_key)
            .json(&request)
            .send()
            .await?;

        let status = response.status();

        if status.is_success() {
            let result: BrevoResponse = super::read_bounded_json(response, "brevo").await?;
            Ok(DeliveryResult::with_response(
                result.message_id,
                serde_json::json!({ "provider": "brevo" }),
            ))
        } else {
            let bytes = super::read_bounded_bytes(response, "brevo").await?;
            Err(parse_brevo_error(&bytes, status.as_u16()))
        }
    }

    /// Send multiple emails in a single API call using Brevo's messageVersions.
    ///
    /// Global parameters (from first email): sender, attachments, tags, scheduled_at
    /// Per-email parameters: to, cc, bcc, subject, content, template_id, params, headers, reply_to
    async fn deliver_many_prepared(
        &self,
        emails: &[PreparedEmail],
    ) -> Result<Vec<DeliveryResult>, MailError> {
        self.validate_batch(emails)?;

        if emails.is_empty() {
            return Ok(vec![]);
        }

        let first_email = &emails[0];
        let first_from = first_email
            .from
            .as_ref()
            .ok_or(MailError::MissingField("from"))?;
        let first_sender_id = super::option_i64(first_email, "sender_id")?;
        let first_sender = prepare_sender(first_from, first_sender_id)?;
        let first_template_id = super::option_i64(first_email, "template_id")?;
        let first_tags = super::option_string_list(first_email, "tags")?;
        let first_schedule_at = super::option_str(first_email, "schedule_at")?;

        let first_is_template = is_template_sender(first_from);
        let first_mailbox_key = (!first_is_template).then(|| first_from.normalized_mailbox_key());

        // Validate provider options and reject unsupported per-email overrides on
        // emails 2..N before attachment I/O or network requests.
        for (idx, email) in emails.iter().enumerate().skip(1) {
            let email_from = email.from.as_ref().ok_or(MailError::MissingField("from"))?;
            let email_sender_id = super::option_i64(email, "sender_id")?;
            let email_tags = super::option_string_list(email, "tags")?;
            let email_schedule_at = super::option_str(email, "schedule_at")?;

            if email_sender_id != first_sender_id {
                return Err(MailError::UnsupportedFeature(format!(
                    "Brevo batch sends require all emails to share the same sender_id (email {})",
                    idx + 1
                )));
            }

            let email_is_template = is_template_sender(email_from);
            let sender_matches = if first_is_template || email_is_template {
                first_is_template == email_is_template
            } else {
                let mailbox_matches = first_mailbox_key.as_deref()
                    == Some(email_from.normalized_mailbox_key().as_ref());
                let name_matches = first_sender_id.is_some() || email_from.name == first_from.name;
                mailbox_matches && name_matches
            };

            if !sender_matches {
                return Err(MailError::UnsupportedFeature(format!(
                    "Brevo batch sends require all emails to share the same effective sender (email {})",
                    idx + 1
                )));
            }
            if !email.attachments.is_empty()
                && !attachments_equal(&email.attachments, &first_email.attachments)
            {
                return Err(MailError::UnsupportedFeature(format!(
                    "Brevo batch sends do not support per-email attachments differing from the first email (email {})",
                    idx + 1
                )));
            }
            if let Some(ref tags) = email_tags {
                if first_tags.as_ref() != Some(tags) {
                    return Err(MailError::UnsupportedFeature(format!(
                        "Brevo batch sends do not support per-email tags differing from the first email (email {})",
                        idx + 1
                    )));
                }
            }
            if let Some(schedule_at) = email_schedule_at {
                if first_schedule_at != Some(schedule_at) {
                    return Err(MailError::UnsupportedFeature(format!(
                        "Brevo batch sends do not support per-email schedule_at differing from the first email (email {})",
                        idx + 1
                    )));
                }
            }
        }

        let message_versions = emails
            .iter()
            .map(|email| prepare_message_version(email.as_email()))
            .collect::<Result<Vec<_>, _>>()?;

        // If first email has no subject but template_id, that's fine
        if first_email.subject.is_empty() && first_template_id.is_none() {
            // Check if any email has a subject
            if !emails.iter().any(|e| !e.subject.is_empty()) {
                return Err(MailError::MissingField("subject"));
            }
        }

        // Build batch request with messageVersions
        let attachments = if first_email.attachments.is_empty() {
            None
        } else {
            let mut attachments = Vec::with_capacity(first_email.attachments.len());
            for a in &first_email.attachments {
                attachments.push(BrevoAttachment {
                    name: a.filename.clone(),
                    content: a.base64_data_async().await?,
                });
            }
            Some(attachments)
        };

        let batch_request = BrevoBatchRequest {
            sender: first_sender,
            subject: if first_email.subject.is_empty() {
                None
            } else {
                Some(first_email.subject.clone())
            },
            text_content: first_email.text_body.clone(),
            html_content: first_email.html_body.clone(),
            template_id: first_template_id,
            tags: first_tags,
            attachment: attachments,
            scheduled_at: first_schedule_at.map(str::to_owned),
            message_versions,
        };

        let url = format!("{}{}", self.base_url, BREVO_API_ENDPOINT);

        let response = self
            .client
            .post(&url)
            .header("Accept", "application/json")
            .header("Api-Key", &self.api_key)
            .json(&batch_request)
            .send()
            .await?;

        let status = response.status();

        if status.is_success() {
            let result: BrevoBatchResponse = super::read_bounded_json(response, "brevo").await?;
            Ok(result
                .message_ids
                .into_iter()
                .map(|id| {
                    DeliveryResult::with_response(id, serde_json::json!({ "provider": "brevo" }))
                })
                .collect())
        } else {
            let bytes = super::read_bounded_bytes(response, "brevo").await?;
            Err(parse_brevo_error(&bytes, status.as_u16()))
        }
    }

    fn provider_name(&self) -> &'static str {
        "brevo"
    }
}

fn prepare_message_version(email: &Email) -> Result<BrevoMessageVersion, MailError> {
    let recipients = email.deduplicated_recipients();

    Ok(BrevoMessageVersion {
        to: recipients
            .to
            .into_iter()
            .map(prepare_recipient)
            .collect::<Result<_, _>>()?,
        cc: if recipients.cc.is_empty() {
            None
        } else {
            Some(
                recipients
                    .cc
                    .into_iter()
                    .map(prepare_recipient)
                    .collect::<Result<_, _>>()?,
            )
        },
        bcc: if recipients.bcc.is_empty() {
            None
        } else {
            Some(
                recipients
                    .bcc
                    .into_iter()
                    .map(prepare_recipient)
                    .collect::<Result<_, _>>()?,
            )
        },
        reply_to: email.reply_to.first().map(prepare_recipient).transpose()?,
        subject: if email.subject.is_empty() {
            None
        } else {
            Some(email.subject.clone())
        },
        text_content: email.text_body.clone(),
        html_content: email.html_body.clone(),
        template_id: super::option_i64(email, "template_id")?,
        headers: super::OrderedHeaders::from_unique_headers(&email.headers, "Brevo")?,
        params: super::option_object(email, "params")?.cloned(),
    })
}

// ============================================================================
// Brevo API Types
// ============================================================================

#[derive(Debug, Serialize)]
struct BrevoSender {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Debug, Serialize)]
struct BrevoRecipient {
    email: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BrevoRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    sender: Option<BrevoSender>,
    to: Vec<BrevoRecipient>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cc: Option<Vec<BrevoRecipient>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bcc: Option<Vec<BrevoRecipient>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<BrevoRecipient>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text_content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    html_content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    template_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    headers: Option<super::OrderedHeaders>,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachment: Option<Vec<BrevoAttachment>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scheduled_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BrevoBatchRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    sender: Option<BrevoSender>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text_content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    html_content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    template_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachment: Option<Vec<BrevoAttachment>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scheduled_at: Option<String>,
    message_versions: Vec<BrevoMessageVersion>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BrevoMessageVersion {
    to: Vec<BrevoRecipient>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cc: Option<Vec<BrevoRecipient>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bcc: Option<Vec<BrevoRecipient>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<BrevoRecipient>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text_content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    html_content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    template_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    headers: Option<super::OrderedHeaders>,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<serde_json::Map<String, serde_json::Value>>,
}

#[derive(Debug, Serialize)]
struct BrevoAttachment {
    name: String,
    content: String, // Base64 encoded
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrevoResponse {
    message_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrevoBatchResponse {
    #[serde(default)]
    message_ids: Vec<String>,
}

fn known_brevo_error_code(raw: Option<&str>) -> Option<&'static str> {
    match raw?.trim() {
        "invalid_parameter" => Some("invalid_parameter"),
        "missing_parameter" => Some("missing_parameter"),
        "out_of_range" => Some("out_of_range"),
        "campaign_processing" => Some("campaign_processing"),
        "campaign_sent" => Some("campaign_sent"),
        "document_not_found" => Some("document_not_found"),
        "reseller_permission_denied" => Some("reseller_permission_denied"),
        "not_enough_credits" => Some("not_enough_credits"),
        "permission_denied" => Some("permission_denied"),
        "duplicate_parameter" => Some("duplicate_parameter"),
        "duplicate_request" => Some("duplicate_request"),
        "method_not_allowed" => Some("method_not_allowed"),
        "unauthorized" => Some("unauthorized"),
        "account_under_validation" => Some("account_under_validation"),
        "not_acceptable" => Some("not_acceptable"),
        "bad_request" => Some("bad_request"),
        "forbidden" => Some("forbidden"),
        "not_found" => Some("not_found"),
        "too_many_requests" => Some("too_many_requests"),
        "internal_server_error" => Some("internal_server_error"),
        "service_unavailable" => Some("service_unavailable"),
        _ => None,
    }
}

fn parse_brevo_error(bytes: &[u8], status_code: u16) -> MailError {
    let Ok(error) = serde_json::from_slice::<BrevoError>(bytes) else {
        return super::unparseable_json_error("brevo", status_code);
    };

    match known_brevo_error_code(error.code.as_deref()) {
        Some(code) => MailError::provider_with_code(
            "brevo",
            code,
            format!("[{code}] request rejected (HTTP {status_code})"),
            Some(status_code),
        ),
        None => MailError::provider_with_status(
            "brevo",
            format!("request rejected (HTTP {status_code})"),
            status_code,
        ),
    }
}

#[derive(Debug, Deserialize)]
struct BrevoError {
    #[serde(default)]
    code: Option<String>,
}
