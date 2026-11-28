//! Resend API provider.
//!
//! # Example
//!
//! ```rust,ignore
//! use missive::providers::ResendMailer;
//!
//! let mailer = ResendMailer::new("re_xxxxx");
//! ```
//!
//! ## Provider Options
//!
//! Resend-specific options should be set via [`ResendEmailExt`]:
//!
//! ```rust,ignore
//! use chrono::Utc;
//! use missive::providers::ResendEmailExt;
//!
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .subject("Hello")
//!     .resend_tag("category", "welcome")
//!     .resend_scheduled_at(Utc::now())
//!     .resend_idempotency_key("unique-key-123");
//! ```
//!
//! ## Template Support
//!
//! Send emails using Resend templates:
//!
//! ```rust,ignore
//! // Template without variables
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .provider_option("template", json!({"id": "welcome-template"}));
//!
//! // Template with variables
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .provider_option("template", json!({
//!         "id": "welcome-template",
//!         "variables": {
//!             "name": "John",
//!             "action_url": "https://example.com/activate"
//!         }
//!     }));
//! ```

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::email::{Email, PreparedEmail};
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

const RESEND_API_URL: &str = "https://api.resend.com";

/// Resend API email provider.
#[must_use = "ResendMailer configuration methods return a modified mailer; chain or assign the returned value"]
pub struct ResendMailer {
    api_key: String,
    client: super::HttpClient,
    base_url: String,
}

/// Typed extension methods for Resend-specific email options.
pub trait ResendEmailExt: Sized {
    /// Add a Resend analytics tag.
    #[must_use = "resend_tag returns a modified email; chain or assign the returned value"]
    fn resend_tag<N, V>(self, name: N, value: V) -> Self
    where
        N: Into<String>,
        V: Into<String>;

    /// Schedule a Resend email for a future time.
    #[must_use = "resend_scheduled_at returns a modified email; chain or assign the returned value"]
    fn resend_scheduled_at(self, scheduled_at: DateTime<Utc>) -> Self;

    /// Set the Resend idempotency key request header.
    #[must_use = "resend_idempotency_key returns a modified email; chain or assign the returned value"]
    fn resend_idempotency_key<K>(self, key: K) -> Self
    where
        K: Into<String>;

    /// Set a Resend template payload.
    #[must_use = "resend_template returns a modified email; chain or assign the returned value"]
    fn resend_template<T>(self, template: T) -> Result<Self, MailError>
    where
        T: Serialize;
}

impl ResendEmailExt for Email {
    fn resend_tag<N, V>(mut self, name: N, value: V) -> Self
    where
        N: Into<String>,
        V: Into<String>,
    {
        let tag = serde_json::json!({
            "name": name.into(),
            "value": value.into(),
        });

        match self.provider_options.get_mut("tags") {
            Some(Value::Array(tags)) => tags.push(tag),
            _ => {
                self.provider_options
                    .insert("tags".to_string(), Value::Array(vec![tag]));
            }
        }
        self
    }

    fn resend_scheduled_at(mut self, scheduled_at: DateTime<Utc>) -> Self {
        self.provider_options.insert(
            "scheduled_at".to_string(),
            Value::String(scheduled_at.to_rfc3339()),
        );
        self
    }

    fn resend_idempotency_key<K>(mut self, key: K) -> Self
    where
        K: Into<String>,
    {
        self.provider_options
            .insert("idempotency_key".to_string(), Value::String(key.into()));
        self
    }

    fn resend_template<T>(mut self, template: T) -> Result<Self, MailError>
    where
        T: Serialize,
    {
        self.provider_options
            .insert("template".to_string(), serde_json::to_value(template)?);
        Ok(self)
    }
}

impl ResendMailer {
    /// Create a new Resend mailer with the given API key.
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            client: super::default_http_client(),
            base_url: RESEND_API_URL.to_string(),
        }
    }

    /// Create with a custom reqwest client.
    pub fn with_client(api_key: impl Into<String>, client: Client) -> Self {
        Self {
            api_key: api_key.into(),
            client: client.into(),
            base_url: RESEND_API_URL.to_string(),
        }
    }

    /// Set a custom base URL (for testing).
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }

    async fn build_request(&self, email: &Email) -> Result<ResendRequest, MailError> {
        let from = email.from.as_ref().ok_or(MailError::MissingField("from"))?;

        if email.to.is_empty() {
            return Err(MailError::MissingField("to"));
        }

        let recipients = email.deduplicated_recipients();

        let mut request = ResendRequest {
            from: from.formatted_rfc5322_ascii()?,
            to: recipients
                .to
                .into_iter()
                .map(|a| a.formatted_rfc5322_ascii())
                .collect::<Result<_, _>>()?,
            subject: if email.subject.is_empty() {
                None
            } else {
                Some(email.subject.clone())
            },
            html: email.html_body.clone(),
            text: email.text_body.clone(),
            cc: if recipients.cc.is_empty() {
                None
            } else {
                Some(
                    recipients
                        .cc
                        .into_iter()
                        .map(|a| a.formatted_rfc5322_ascii())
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
                        .map(|a| a.formatted_rfc5322_ascii())
                        .collect::<Result<_, _>>()?,
                )
            },
            reply_to: email
                .reply_to
                .first()
                .map(|a| a.formatted_rfc5322_ascii())
                .transpose()?,
            headers: if email.headers.is_empty() {
                None
            } else {
                Some(
                    email
                        .headers
                        .iter()
                        .map(|(k, v)| ResendHeader {
                            name: k.clone(),
                            value: v.clone(),
                        })
                        .collect(),
                )
            },
            attachments: None,
            tags: None,
            scheduled_at: None,
            template: None,
        };

        // Add attachments
        if !email.attachments.is_empty() {
            let mut attachments = Vec::with_capacity(email.attachments.len());
            for a in &email.attachments {
                // Only include content_id for inline attachments
                let content_id = if a.is_inline() {
                    Some(a.content_id.as_deref().unwrap_or(&a.filename).to_owned())
                } else {
                    None
                };
                attachments.push(ResendAttachment {
                    filename: a.filename.clone(),
                    content: a.base64_data_async().await?,
                    content_type: Some(a.content_type.clone()),
                    content_id,
                });
            }
            request.attachments = Some(attachments);
        }

        // Add provider-specific options
        request.tags = super::option_name_value_list(email, "tags")?.map(|tags| {
            tags.into_iter()
                .map(|(name, value)| ResendTag { name, value })
                .collect()
        });
        request.scheduled_at = super::option_str(email, "scheduled_at")?.map(str::to_owned);
        request.template = parse_resend_template(email)?;

        Ok(request)
    }
}

fn is_resend_template_var_map(value: &Value) -> bool {
    matches!(
        value,
        Value::Object(map)
            if map
                .values()
                .all(|v| matches!(v, Value::String(_) | Value::Number(_)))
    )
}

fn parse_resend_template(
    email: &Email,
) -> Result<Option<serde_json::Map<String, Value>>, MailError> {
    const EXPECTED: &str =
        "JSON object with non-empty string `id` and optional `variables` mapping to strings or numbers";
    let Some(map) = super::option_object(email, "template")? else {
        return Ok(None);
    };
    let Some(Value::String(id)) = map.get("id") else {
        return Err(super::invalid_provider_option("template", EXPECTED));
    };
    if id.is_empty() {
        return Err(super::invalid_provider_option("template", EXPECTED));
    }
    if let Some(variables) = map.get("variables") {
        if !is_resend_template_var_map(variables) {
            return Err(super::invalid_provider_option("template", EXPECTED));
        }
    }
    if let Some(data) = map.get("data") {
        if !is_resend_template_var_map(data) {
            return Err(super::invalid_provider_option("template", EXPECTED));
        }
    }
    Ok(Some(map.clone()))
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for ResendMailer {
    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let idempotency_key = super::option_str(email, "idempotency_key")?;
        let request = self.build_request(email).await?;

        let url = format!("{}/emails", self.base_url);
        let mut req = self.client.post(&url).bearer_auth(&self.api_key);

        // Add idempotency key header if provided
        if let Some(key) = idempotency_key {
            req = req.header("Idempotency-Key", key);
        }

        let response = req.json(&request).send().await?;

        let status = response.status();

        if status.is_success() {
            let result: ResendResponse = super::read_bounded_json(response, "resend").await?;
            Ok(DeliveryResult::with_response(
                result.id,
                serde_json::json!({ "provider": "resend" }),
            ))
        } else {
            let bytes = super::read_bounded_bytes(response, "resend").await?;
            Err(parse_resend_error(&bytes, status.as_u16()))
        }
    }

    /// Validate emails for Resend batch API limitations and provider option types.
    ///
    /// Resend's batch API does not support:
    /// - `scheduled_at` option
    /// - Attachments
    fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
        PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
        for (i, email) in emails.iter().enumerate() {
            let _ = super::option_name_value_list(email, "tags")?;
            let scheduled_at = super::option_str(email, "scheduled_at")?;
            let _ = parse_resend_template(email)?;
            let _ = super::option_str(email, "idempotency_key")?;

            if scheduled_at.is_some() {
                return Err(MailError::UnsupportedFeature(format!(
                    "scheduled_at is not supported in batch sends (email {})",
                    i + 1
                )));
            }
            if !email.attachments.is_empty() {
                return Err(MailError::UnsupportedFeature(format!(
                    "attachments are not supported in Resend batch sends (email {})",
                    i + 1
                )));
            }
        }
        Ok(())
    }

    async fn deliver_many_prepared(
        &self,
        emails: &[PreparedEmail],
    ) -> Result<Vec<DeliveryResult>, MailError> {
        if emails.is_empty() {
            return Ok(vec![]);
        }

        // Validate batch restrictions
        self.validate_batch(emails)?;

        // Build requests and validate provider option types on every batch email
        let mut requests = Vec::with_capacity(emails.len());
        for email in emails {
            let _ = super::option_str(email, "idempotency_key")?;
            requests.push(self.build_request(email).await?);
        }

        let url = format!("{}/emails/batch", self.base_url);
        let response = self
            .client
            .post(&url)
            .bearer_auth(&self.api_key)
            .json(&requests)
            .send()
            .await?;

        let status = response.status();

        if status.is_success() {
            let result: ResendBatchResponse = super::read_bounded_json(response, "resend").await?;
            Ok(result
                .data
                .into_iter()
                .map(|r| {
                    DeliveryResult::with_response(r.id, serde_json::json!({ "provider": "resend" }))
                })
                .collect())
        } else {
            let bytes = super::read_bounded_bytes(response, "resend").await?;
            Err(parse_resend_error(&bytes, status.as_u16()))
        }
    }

    fn provider_name(&self) -> &'static str {
        "resend"
    }
}

// ============================================================================
// Resend API Types
// ============================================================================

#[derive(Debug, Serialize)]
struct ResendRequest {
    from: String,
    to: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    html: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cc: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bcc: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    headers: Option<Vec<ResendHeader>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachments: Option<Vec<ResendAttachment>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tags: Option<Vec<ResendTag>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    scheduled_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    template: Option<serde_json::Map<String, Value>>,
}

#[derive(Debug, Serialize)]
struct ResendHeader {
    name: String,
    value: String,
}

#[derive(Debug, Serialize)]
struct ResendAttachment {
    filename: String,
    content: String, // Base64 encoded
    #[serde(skip_serializing_if = "Option::is_none")]
    content_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResendTag {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Deserialize)]
struct ResendResponse {
    id: String,
}

#[derive(Debug, Deserialize)]
struct ResendBatchResponse {
    data: Vec<ResendResponse>,
}

fn known_resend_error_code(raw: Option<&str>) -> Option<&'static str> {
    match raw?.trim() {
        "missing_required_field" => Some("missing_required_field"),
        "invalid_idempotency_key" => Some("invalid_idempotency_key"),
        "invalid_idempotent_request" => Some("invalid_idempotent_request"),
        "concurrent_idempotent_requests" => Some("concurrent_idempotent_requests"),
        "invalid_access" => Some("invalid_access"),
        "invalid_parameter" => Some("invalid_parameter"),
        "invalid_region" => Some("invalid_region"),
        "rate_limit_exceeded" => Some("rate_limit_exceeded"),
        "missing_api_key" => Some("missing_api_key"),
        "invalid_api_key" => Some("invalid_api_key"),
        "invalid_from_address" => Some("invalid_from_address"),
        "validation_error" => Some("validation_error"),
        "not_found" => Some("not_found"),
        "method_not_allowed" => Some("method_not_allowed"),
        "application_error" => Some("application_error"),
        "internal_server_error" => Some("internal_server_error"),
        "restricted_api_key" => Some("restricted_api_key"),
        "security_error" => Some("security_error"),
        "invalid_attachment" => Some("invalid_attachment"),
        "daily_quota_exceeded" => Some("daily_quota_exceeded"),
        "monthly_quota_exceeded" => Some("monthly_quota_exceeded"),
        "suspended_account" => Some("suspended_account"),
        "invalid_domain" => Some("invalid_domain"),
        "forbidden" => Some("forbidden"),
        "unauthorized" => Some("unauthorized"),
        "unprocessable_entity" => Some("unprocessable_entity"),
        "bad_request" => Some("bad_request"),
        _ => None,
    }
}

fn parse_resend_error(bytes: &[u8], status_code: u16) -> MailError {
    let Ok(error) = serde_json::from_slice::<ResendError>(bytes) else {
        return super::unparseable_json_error("resend", status_code);
    };

    match known_resend_error_code(error.name.as_deref()) {
        Some(code) => MailError::provider_with_code(
            "resend",
            code,
            format!("[{code}] request rejected (HTTP {status_code})"),
            Some(status_code),
        ),
        None => MailError::provider_with_status(
            "resend",
            format!("request rejected (HTTP {status_code})"),
            status_code,
        ),
    }
}

#[derive(Debug, Deserialize)]
struct ResendError {
    #[serde(default)]
    name: Option<String>,
}
