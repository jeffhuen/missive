//! Unsent API provider.
//!
//! # Example
//!
//! ```rust,ignore
//! use missive::providers::UnsentMailer;
//!
//! let mailer = UnsentMailer::new("unsent_xxxxx");
//! ```

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::email::{Email, PreparedEmail};
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

const UNSENT_API_URL: &str = "https://api.unsend.dev/v1";

/// Unsent API email provider.
#[must_use = "UnsentMailer configuration methods return a modified mailer; chain or assign the returned value"]
pub struct UnsentMailer {
    api_key: String,
    client: super::HttpClient,
    base_url: String,
}

impl UnsentMailer {
    /// Create a new Unsent mailer with the given API key.
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            client: super::default_http_client(),
            base_url: UNSENT_API_URL.to_string(),
        }
    }

    /// Create with a custom reqwest client.
    pub fn with_client(api_key: impl Into<String>, client: Client) -> Self {
        Self {
            api_key: api_key.into(),
            client: client.into(),
            base_url: UNSENT_API_URL.to_string(),
        }
    }

    /// Set a custom base URL (for testing).
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }

    fn build_request(&self, email: &Email) -> Result<UnsentRequest, MailError> {
        let from = email.from.as_ref().ok_or(MailError::MissingField("from"))?;

        if email.to.is_empty() {
            return Err(MailError::MissingField("to"));
        }

        if !email.attachments.is_empty() {
            return Err(MailError::UnsupportedFeature(
                "Unsent does not support attachments".into(),
            ));
        }

        if !email.headers.is_empty() {
            return Err(MailError::UnsupportedFeature(
                "Unsent does not support custom headers".into(),
            ));
        }

        let recipients = email.deduplicated_recipients();

        Ok(UnsentRequest {
            from: from.formatted_rfc5322_ascii()?,
            to: recipients
                .to
                .into_iter()
                .map(|a| a.formatted_rfc5322_ascii())
                .collect::<Result<_, _>>()?,
            subject: email.subject.clone(),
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
        })
    }
}

fn validate_unsent_email(email: &Email) -> Result<(), MailError> {
    if email.from.is_none() {
        return Err(MailError::MissingField("from"));
    }

    if email.to.is_empty() {
        return Err(MailError::MissingField("to"));
    }

    if !email.attachments.is_empty() {
        return Err(MailError::UnsupportedFeature(
            "Unsent does not support attachments".into(),
        ));
    }

    if !email.headers.is_empty() {
        return Err(MailError::UnsupportedFeature(
            "Unsent does not support custom headers".into(),
        ));
    }

    Ok(())
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for UnsentMailer {
    fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
        PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
        for email in emails {
            validate_unsent_email(email)?;
        }
        Ok(())
    }

    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let request = self.build_request(email)?;

        let url = format!("{}/emails", self.base_url);
        let response = self
            .client
            .post(&url)
            .bearer_auth(&self.api_key)
            .json(&request)
            .send()
            .await?;

        let status = response.status();

        if status.is_success() {
            let result: UnsentResponse = super::read_bounded_json(response, "unsent").await?;
            Ok(DeliveryResult::with_response(
                result.email_id,
                serde_json::json!({ "provider": "unsent" }),
            ))
        } else {
            let bytes = super::read_bounded_bytes(response, "unsent").await?;
            Err(parse_unsent_error(&bytes, status.as_u16()))
        }
    }

    fn provider_name(&self) -> &'static str {
        "unsent"
    }
}

// ============================================================================
// Unsent API Types
// ============================================================================

#[derive(Debug, Serialize)]
struct UnsentRequest {
    from: String,
    to: Vec<String>,
    subject: String,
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
}

fn known_unsent_error_code(raw: Option<&str>) -> Option<&'static str> {
    match raw?.trim() {
        "BAD_REQUEST" => Some("BAD_REQUEST"),
        "UNAUTHORIZED" => Some("UNAUTHORIZED"),
        "FORBIDDEN" => Some("FORBIDDEN"),
        "NOT_FOUND" => Some("NOT_FOUND"),
        "METHOD_NOT_ALLOWED" => Some("METHOD_NOT_ALLOWED"),
        "CONFLICT" => Some("CONFLICT"),
        "PAYLOAD_TOO_LARGE" => Some("PAYLOAD_TOO_LARGE"),
        "UNPROCESSABLE_ENTITY" => Some("UNPROCESSABLE_ENTITY"),
        "TOO_MANY_REQUESTS" => Some("TOO_MANY_REQUESTS"),
        "RATE_LIMIT_EXCEEDED" => Some("RATE_LIMIT_EXCEEDED"),
        "VALIDATION_ERROR" => Some("VALIDATION_ERROR"),
        "INVALID_API_KEY" => Some("INVALID_API_KEY"),
        "MISSING_API_KEY" => Some("MISSING_API_KEY"),
        "INVALID_PARAMETER" => Some("INVALID_PARAMETER"),
        "MISSING_REQUIRED_FIELD" => Some("MISSING_REQUIRED_FIELD"),
        "INVALID_FROM_ADDRESS" => Some("INVALID_FROM_ADDRESS"),
        "INVALID_RECIPIENT" => Some("INVALID_RECIPIENT"),
        "DOMAIN_NOT_VERIFIED" => Some("DOMAIN_NOT_VERIFIED"),
        "QUOTA_EXCEEDED" => Some("QUOTA_EXCEEDED"),
        "DAILY_QUOTA_EXCEEDED" => Some("DAILY_QUOTA_EXCEEDED"),
        "MONTHLY_QUOTA_EXCEEDED" => Some("MONTHLY_QUOTA_EXCEEDED"),
        "INTERNAL_SERVER_ERROR" => Some("INTERNAL_SERVER_ERROR"),
        "SERVICE_UNAVAILABLE" => Some("SERVICE_UNAVAILABLE"),
        _ => None,
    }
}

fn parse_unsent_error(bytes: &[u8], status_code: u16) -> MailError {
    let Ok(err) = serde_json::from_slice::<UnsentError>(bytes) else {
        return super::unparseable_json_error("unsent", status_code);
    };

    let code = known_unsent_error_code(err.code.as_deref())
        .or_else(|| known_unsent_error_code(err.name.as_deref()))
        .or_else(|| {
            err.error.as_ref().and_then(|detail| {
                known_unsent_error_code(detail.code.as_deref())
                    .or_else(|| known_unsent_error_code(detail.name.as_deref()))
            })
        });

    match code {
        Some(code) => MailError::provider_with_code(
            "unsent",
            code,
            format!("[{code}] request rejected (HTTP {status_code})"),
            Some(status_code),
        ),
        None => MailError::provider_with_status(
            "unsent",
            format!("request rejected (HTTP {status_code})"),
            status_code,
        ),
    }
}

#[derive(Debug, Deserialize)]
struct UnsentResponse {
    #[serde(rename = "emailId")]
    email_id: String,
}

#[derive(Debug, Deserialize)]
struct UnsentError {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    error: Option<UnsentErrorDetail>,
}

#[derive(Debug, Deserialize)]
struct UnsentErrorDetail {
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    name: Option<String>,
}
