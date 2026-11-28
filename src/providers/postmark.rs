//! Postmark API provider.
//!
//! # Example
//!
//! ```rust
//! use missive::providers::PostmarkMailer;
//!
//! let mailer = PostmarkMailer::new("xxxxx-xxxx-xxxx-xxxx-xxxxxx");
//! # let _ = mailer;
//! ```
//!
//! ## Provider Options
//!
//! Postmark-specific options can be set via `provider_option`:
//!
//! ```rust
//! use missive::Email;
//! use serde_json::json;
//!
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .subject("Hello")
//!     .provider_option("tag", "welcome")
//!     .provider_option("track_opens", true)
//!     .provider_option("track_links", "HtmlAndText")
//!     .provider_option("message_stream", "outbound")
//!     .provider_option("metadata", json!({"user_id": "123"}))
//!     .provider_option("inline_css", true);
//! # assert_eq!(email.subject_line(), "Hello");
//! ```
//!
//! ## Template Support
//!
//! Send emails using Postmark templates:
//!
//! ```rust
//! use missive::Email;
//! use serde_json::json;
//!
//! // Using template ID
//! let by_id = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .provider_option("template_id", 12345)
//!     .provider_option("template_model", json!({
//!         "name": "John",
//!         "product": "Awesome App"
//!     }));
//!
//! // Using template alias
//! let by_alias = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .provider_option("template_alias", "welcome-email")
//!     .provider_option("template_model", json!({
//!         "name": "John"
//!     }));
//! # assert!(by_id.provider_options().contains_key("template_id"));
//! # assert!(by_alias.provider_options().contains_key("template_alias"));
//! ```
//!
//! ## Batch Sending
//!
//! Use `deliver_many` for batch sending (up to 500 emails per batch):
//!
//! ```rust,no_run
//! # async fn example(
//! #     mailer: &missive::providers::PostmarkMailer,
//! #     email1: missive::Email,
//! #     email2: missive::Email,
//! #     email3: missive::Email,
//! # ) -> Result<(), missive::MailError> {
//! use missive::Mailer;
//!
//! let emails = vec![email1, email2, email3];
//! let results = mailer.deliver_many(&emails).await?;
//! # let _ = results;
//! # Ok(())
//! # }
//! ```

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::email::{Email, PreparedEmail};
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

const POSTMARK_API_URL: &str = "https://api.postmarkapp.com";

/// Postmark API email provider.
#[must_use = "PostmarkMailer configuration methods return a modified mailer; chain or assign the returned value"]
pub struct PostmarkMailer {
    api_token: String,
    client: super::HttpClient,
    base_url: String,
}

impl std::fmt::Debug for PostmarkMailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PostmarkMailer")
            .field("api_token", &super::REDACTED)
            .field("base_url", &super::REDACTED)
            .finish_non_exhaustive()
    }
}

impl PostmarkMailer {
    /// Create a new Postmark mailer with the given server token.
    pub fn new(api_token: impl Into<String>) -> Self {
        Self {
            api_token: api_token.into(),
            client: super::default_http_client(),
            base_url: POSTMARK_API_URL.to_string(),
        }
    }

    /// Create with a custom reqwest client.
    pub fn with_client(api_token: impl Into<String>, client: Client) -> Self {
        Self {
            api_token: api_token.into(),
            client: client.into(),
            base_url: POSTMARK_API_URL.to_string(),
        }
    }

    /// Set a custom base URL (for testing).
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }

    /// Check if this email uses a template.
    fn is_template_email(email: &Email) -> bool {
        email.provider_options.contains_key("template_id")
            || email.provider_options.contains_key("template_alias")
    }

    async fn build_request(&self, email: &Email) -> Result<PostmarkRequest, MailError> {
        let from = email.from.as_ref().ok_or(MailError::MissingField("from"))?;

        if email.to.is_empty() {
            return Err(MailError::MissingField("to"));
        }

        let recipients = email.deduplicated_recipients();

        let mut request = PostmarkRequest {
            from: from.formatted_rfc5322_ascii()?,
            to: super::format_rfc5322_address_list(&recipients.to)?,
            subject: if email.subject.is_empty() {
                None
            } else {
                Some(email.subject.clone())
            },
            html_body: email.html_body.clone(),
            text_body: email.text_body.clone(),
            cc: super::format_optional_rfc5322_address_list(&recipients.cc)?,
            bcc: super::format_optional_rfc5322_address_list(&recipients.bcc)?,
            reply_to: email
                .reply_to
                .first()
                .map(|a| a.formatted_rfc5322_ascii())
                .transpose()?,
            tag: None,
            track_opens: None,
            track_links: None,
            message_stream: None,
            metadata: None,
            inline_css: None,
            template_id: None,
            template_alias: None,
            template_model: None,
            headers: None,
            attachments: None,
        };

        // Add attachments
        if !email.attachments.is_empty() {
            let mut attachments = Vec::with_capacity(email.attachments.len());
            for a in &email.attachments {
                let content_id = if a.is_inline() {
                    // Postmark requires "cid:" prefix for inline attachments
                    a.content_id.as_ref().map(|cid| format!("cid:{}", cid))
                } else {
                    None
                };
                attachments.push(PostmarkAttachment {
                    name: a.filename.clone(),
                    content: a.base64_data_async().await?,
                    content_type: a.content_type.clone(),
                    content_id,
                });
            }
            request.attachments = Some(attachments);
        }

        // Custom headers
        if !email.headers.is_empty() {
            request.headers = Some(
                email
                    .headers
                    .iter()
                    .map(|(name, value)| PostmarkHeader {
                        name: name.clone(),
                        value: value.clone(),
                    })
                    .collect(),
            );
        }

        // Provider-specific options
        request.tag = super::option_str(email, "tag")?.map(str::to_owned);
        request.track_opens = super::option_bool(email, "track_opens")?;
        request.track_links = super::option_str(email, "track_links")?.map(str::to_owned);
        request.message_stream = super::option_str(email, "message_stream")?.map(str::to_owned);
        request.metadata = parse_metadata(email)?;
        request.inline_css = super::option_bool(email, "inline_css")?;

        // Template options
        request.template_id = super::option_i64(email, "template_id")?;
        request.template_alias = super::option_str(email, "template_alias")?.map(str::to_owned);
        request.template_model = super::option_object(email, "template_model")?.cloned();

        Ok(request)
    }

    async fn send_request(
        &self,
        url: &str,
        body: &impl Serialize,
    ) -> Result<reqwest::Response, MailError> {
        Ok(self
            .client
            .post(url)
            .header("X-Postmark-Server-Token", &self.api_token)
            .header("Accept", "application/json")
            .json(body)
            .send()
            .await?)
    }

    fn parse_item_result(
        result: PostmarkResponse,
        status_code: u16,
        include_error_code: bool,
    ) -> Result<DeliveryResult, MailError> {
        match result.error_code {
            Some(0) => {
                let Some(message_id) = result.message_id.filter(|id| !id.trim().is_empty()) else {
                    return Err(MailError::provider_with_status(
                        "postmark",
                        "[0] missing message ID in response",
                        status_code,
                    ));
                };
                let submitted_at = result.submitted_at.unwrap_or_default();
                let provider_response = if include_error_code {
                    serde_json::json!({
                        "provider": "postmark",
                        "error_code": 0,
                        "submitted_at": submitted_at,
                    })
                } else {
                    serde_json::json!({
                        "provider": "postmark",
                        "submitted_at": submitted_at,
                    })
                };
                Ok(DeliveryResult::with_response(message_id, provider_response))
            }
            Some(code) => Err(MailError::provider_with_code(
                "postmark",
                code.to_string(),
                format!("[{code}] delivery rejected"),
                Some(status_code),
            )),
            None => Err(MailError::provider_with_status(
                "postmark",
                "missing error code in response",
                status_code,
            )),
        }
    }

    fn parse_error(status: reqwest::StatusCode, error: PostmarkError) -> MailError {
        let status_code = status.as_u16();
        match error.error_code {
            Some(code) => MailError::provider_with_code(
                "postmark",
                code.to_string(),
                format!("[{code}] request rejected (HTTP {status_code})"),
                Some(status_code),
            ),
            None => MailError::provider_with_status(
                "postmark",
                format!("request rejected (HTTP {status_code})"),
                status_code,
            ),
        }
    }
}

fn parse_metadata(email: &Email) -> Result<Option<serde_json::Map<String, Value>>, MailError> {
    let Some(map) = super::option_object(email, "metadata")? else {
        return Ok(None);
    };
    if !map.values().all(Value::is_string) {
        return Err(super::invalid_provider_option(
            "metadata",
            "JSON object with string values",
        ));
    }
    Ok(Some(map.clone()))
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for PostmarkMailer {
    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let raw = email.as_email();
        let request = self.build_request(raw).await?;

        // Use template endpoint if template_id or template_alias is set
        let url = if Self::is_template_email(raw) {
            format!("{}/email/withTemplate", self.base_url)
        } else {
            format!("{}/email", self.base_url)
        };

        let response = self.send_request(&url, &request).await?;
        let status = response.status();
        let status_code = status.as_u16();

        if status.is_success() {
            let result: PostmarkResponse = super::read_bounded_json(response, "postmark").await?;
            Self::parse_item_result(result, status_code, false)
        } else {
            let bytes = super::read_bounded_bytes(response, "postmark").await?;
            let Ok(error) = serde_json::from_slice::<PostmarkError>(&bytes) else {
                return Err(super::unparseable_json_error("postmark", status_code));
            };
            Err(Self::parse_error(status, error))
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

        // Check if any emails use templates
        let has_templates = emails
            .iter()
            .any(|email| Self::is_template_email(email.as_email()));

        // Build requests
        let mut requests = Vec::with_capacity(emails.len());
        for email in emails {
            requests.push(self.build_request(email.as_email()).await?);
        }

        // Use appropriate batch endpoint
        let url = if has_templates {
            format!("{}/email/batchWithTemplates", self.base_url)
        } else {
            format!("{}/email/batch", self.base_url)
        };

        // For template batch, wrap in Messages object
        let response = if has_templates {
            let batch = PostmarkTemplateBatchRequest { messages: requests };
            self.send_request(&url, &batch).await?
        } else {
            self.send_request(&url, &requests).await?
        };

        let status = response.status();
        let status_code = status.as_u16();

        if status.is_success() {
            let results: Vec<PostmarkResponse> =
                super::read_bounded_json(response, "postmark").await?;
            if results.len() != emails.len() {
                return Err(MailError::provider_with_status(
                    "postmark",
                    format!(
                        "batch response length mismatch: expected {}, got {}",
                        emails.len(),
                        results.len()
                    ),
                    status_code,
                ));
            }

            let mut outcomes = Vec::with_capacity(results.len());
            let mut has_failure = false;

            for r in results {
                let outcome = Self::parse_item_result(r, status_code, true);
                if outcome.is_err() {
                    has_failure = true;
                }
                outcomes.push(outcome);
            }

            if has_failure {
                Err(MailError::batch_failure("postmark", outcomes))
            } else {
                outcomes.into_iter().collect()
            }
        } else {
            let bytes = super::read_bounded_bytes(response, "postmark").await?;
            let Ok(error) = serde_json::from_slice::<PostmarkError>(&bytes) else {
                return Err(super::unparseable_json_error("postmark", status_code));
            };
            Err(Self::parse_error(status, error))
        }
    }

    fn provider_name(&self) -> &'static str {
        "postmark"
    }
}

// ============================================================================
// Postmark API Types
// ============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct PostmarkRequest {
    from: String,
    to: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    html_body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text_body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cc: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bcc: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    track_opens: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    track_links: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message_stream: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    metadata: Option<serde_json::Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    inline_css: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    template_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    template_alias: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    template_model: Option<serde_json::Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    headers: Option<Vec<PostmarkHeader>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachments: Option<Vec<PostmarkAttachment>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct PostmarkHeader {
    name: String,
    value: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct PostmarkAttachment {
    name: String,
    content: String, // Base64 encoded
    content_type: String,
    #[serde(rename = "ContentID", skip_serializing_if = "Option::is_none")]
    content_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct PostmarkTemplateBatchRequest {
    messages: Vec<PostmarkRequest>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PostmarkResponse {
    #[serde(default, rename = "MessageID")]
    message_id: Option<String>,
    #[serde(default)]
    error_code: Option<i32>,
    #[serde(default)]
    submitted_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PostmarkError {
    #[serde(default)]
    error_code: Option<i32>,
}
