//! SocketLabs Injection API provider.
//!
//! For reference: [SocketLabs API docs](https://docs.socketlabs.com/)
//!
//! # Example
//!
//! ```rust,ignore
//! use missive::providers::SocketLabsMailer;
//!
//! // The API key from SocketLabs dashboard is used as a Bearer token
//! let mailer = SocketLabsMailer::new("12345", "your-api-key");
//! ```
//!
//! ## Provider Options
//!
//! SocketLabs-specific options can be set via `provider_option`:
//!
//! ```rust,ignore
//! use serde_json::json;
//!
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .subject("Hello")
//!     .provider_option("api_template", "template-id")
//!     .provider_option("mailing_id", "batch-001")
//!     .provider_option("message_id", "msg-001")
//!     .provider_option("charset", "UTF-8")
//!     .provider_option("amp_body", "<html amp4email>...</html>")
//!     .provider_option("merge_data", json!({
//!         "PerMessage": [{"key": "value"}],
//!         "Global": {"global_key": "global_value"}
//!     }));
//! ```
//!
//! ## Provider Options Reference
//!
//! | Option | Type | Description |
//! |--------|------|-------------|
//! | `api_template` | string | Template identifier from Email Content Manager |
//! | `mailing_id` | string | Special header for tracking email batches |
//! | `message_id` | string | Special header for tracking individual messages |
//! | `charset` | string | Character encoding (default: UTF-8) |
//! | `amp_body` | string | AMP HTML content for dynamic emails |
//! | `merge_data` | object | Data for inline merge feature |

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::email::{Email, PreparedEmail};
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

const SOCKETLABS_API_URL: &str = "https://inject-cx.socketlabs.com/api/v1";
const MAX_ADDRESS_ERROR_CODES: usize = 8;

/// SocketLabs Injection API email provider.
#[must_use = "SocketLabsMailer configuration methods return a modified mailer; chain or assign the returned value"]
pub struct SocketLabsMailer {
    server_id: String,
    api_key: String,
    client: super::HttpClient,
    base_url: String,
}

impl SocketLabsMailer {
    /// Create a new SocketLabs mailer with the given server ID and API key.
    ///
    /// # Arguments
    ///
    /// * `server_id` - Your SocketLabs server ID
    /// * `api_key` - Your SocketLabs API key
    pub fn new(server_id: impl Into<String>, api_key: impl Into<String>) -> Self {
        Self {
            server_id: server_id.into(),
            api_key: api_key.into(),
            client: super::default_http_client(),
            base_url: SOCKETLABS_API_URL.to_string(),
        }
    }

    /// Create with a custom reqwest client.
    pub fn with_client(
        server_id: impl Into<String>,
        api_key: impl Into<String>,
        client: Client,
    ) -> Self {
        Self {
            server_id: server_id.into(),
            api_key: api_key.into(),
            client: client.into(),
            base_url: SOCKETLABS_API_URL.to_string(),
        }
    }

    /// Set a custom base URL (for testing).
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }

    async fn build_message(&self, email: &Email) -> Result<SocketLabsMessage, MailError> {
        let from = email.from.as_ref().ok_or(MailError::MissingField("from"))?;

        if email.to.is_empty() {
            return Err(MailError::MissingField("to"));
        }

        let recipients = email.deduplicated_recipients();

        let mut message = SocketLabsMessage {
            from: SocketLabsAddress::from_address(from)?,
            to: recipients
                .to
                .into_iter()
                .map(SocketLabsAddress::from_address)
                .collect::<Result<_, _>>()?,
            cc: if recipients.cc.is_empty() {
                None
            } else {
                Some(
                    recipients
                        .cc
                        .into_iter()
                        .map(SocketLabsAddress::from_address)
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
                        .map(SocketLabsAddress::from_address)
                        .collect::<Result<_, _>>()?,
                )
            },
            subject: email.subject.clone(),
            html_body: email.html_body.clone(),
            text_body: email.text_body.clone(),
            amp_body: None,
            reply_to: email
                .reply_to
                .first()
                .map(SocketLabsAddress::from_address)
                .transpose()?,
            attachments: None,
            custom_headers: None,
            api_template: None,
            message_id: None,
            mailing_id: None,
            charset: None,
            merge_data: None,
        };

        // Add attachments
        if !email.attachments.is_empty() {
            let mut attachments = Vec::with_capacity(email.attachments.len());
            for a in &email.attachments {
                attachments.push(SocketLabsAttachment {
                    name: a.filename.clone(),
                    content_type: a.content_type.clone(),
                    content: a.base64_data_async().await?,
                    // Use filename as ContentId for inline attachments
                    content_id: if a.is_inline() {
                        a.content_id.clone().unwrap_or_else(|| a.filename.clone())
                    } else {
                        a.filename.clone()
                    },
                });
            }
            message.attachments = Some(attachments);
        }

        // Custom headers
        if !email.headers.is_empty() {
            message.custom_headers = Some(
                email
                    .headers
                    .iter()
                    .map(|(k, v)| SocketLabsCustomHeader {
                        name: k.clone(),
                        value: v.clone(),
                    })
                    .collect(),
            );
        }

        // Provider-specific options
        message.api_template = super::option_str(email, "api_template")?.map(str::to_owned);
        message.message_id = super::option_str(email, "message_id")?.map(str::to_owned);
        message.mailing_id = super::option_str(email, "mailing_id")?.map(str::to_owned);
        message.charset = super::option_str(email, "charset")?.map(str::to_owned);
        message.amp_body = super::option_str(email, "amp_body")?.map(str::to_owned);
        message.merge_data = parse_merge_data(email)?;

        Ok(message)
    }

    fn build_request(
        &self,
        messages: Vec<SocketLabsMessage>,
    ) -> Result<SocketLabsRequest, MailError> {
        let server_id: i64 = self.server_id.parse().map_err(|_| {
            MailError::Configuration(format!("Invalid server_id: {}", self.server_id))
        })?;

        Ok(SocketLabsRequest {
            server_id,
            messages,
        })
    }

    fn map_batch_response(
        result: SocketLabsResponse,
        batch_len: usize,
        status_code: u16,
        http_success: bool,
    ) -> Result<Vec<DeliveryResult>, MailError> {
        let receipt = result
            .transaction_receipt
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let message_results = result.message_results.unwrap_or_default();

        if message_results.is_empty() {
            if http_success && result.error_code == "Success" {
                return Ok((0..batch_len)
                    .map(|idx| {
                        DeliveryResult::with_response(
                            batch_message_id(receipt, idx),
                            serde_json::json!({
                                "provider": "socketlabs",
                                "error_code": "Success",
                            }),
                        )
                    })
                    .collect());
            }

            return Err(provider_error_from_code(
                &result.error_code,
                format!(
                    "[{}] Batch request failed",
                    safe_error_code(&result.error_code)
                ),
                status_code,
            ));
        }

        let mut slots: Vec<Option<SocketLabsMessageResult>> =
            (0..batch_len).map(|_| None).collect();

        for (pos, mr) in message_results.into_iter().enumerate() {
            let slot_idx = match mr.index {
                Some(raw_idx) => {
                    let Ok(idx) = usize::try_from(raw_idx) else {
                        return Err(MailError::provider_with_status(
                            "socketlabs",
                            format!(
                                "invalid message result index {} for batch of size {}",
                                raw_idx, batch_len
                            ),
                            status_code,
                        ));
                    };
                    if idx >= batch_len {
                        return Err(MailError::provider_with_status(
                            "socketlabs",
                            format!(
                                "invalid message result index {} for batch of size {}",
                                idx, batch_len
                            ),
                            status_code,
                        ));
                    }
                    idx
                }
                None => {
                    if pos >= batch_len {
                        return Err(MailError::provider_with_status(
                            "socketlabs",
                            format!(
                                "batch response length mismatch: expected {}, got more results",
                                batch_len
                            ),
                            status_code,
                        ));
                    }
                    pos
                }
            };

            if slots[slot_idx].is_some() {
                return Err(MailError::provider_with_status(
                    "socketlabs",
                    format!("duplicate message result index {}", slot_idx),
                    status_code,
                ));
            }
            slots[slot_idx] = Some(mr);
        }

        let mut outcomes = Vec::with_capacity(batch_len);
        let mut has_failure = false;

        for (idx, slot) in slots.into_iter().enumerate() {
            let outcome = match slot {
                Some(mr) => match message_failure_reason(&mr) {
                    None => Ok(DeliveryResult::with_response(
                        batch_message_id(receipt, idx),
                        serde_json::json!({
                            "provider": "socketlabs",
                            "error_code": "Success",
                        }),
                    )),
                    Some((code, reason)) => Err(match code {
                        Some(code) => MailError::provider_with_code(
                            "socketlabs",
                            code,
                            reason,
                            Some(status_code),
                        ),
                        None => MailError::provider_with_status("socketlabs", reason, status_code),
                    }),
                },
                None => Err(provider_error_from_code(
                    &result.error_code,
                    format!(
                        "[{}] missing message result for index {}",
                        safe_error_code(&result.error_code),
                        idx
                    ),
                    status_code,
                )),
            };

            if outcome.is_err() {
                has_failure = true;
            }
            outcomes.push(outcome);
        }

        if has_failure {
            Err(MailError::batch_failure("socketlabs", outcomes))
        } else if !http_success || result.error_code != "Success" {
            Err(provider_error_from_code(
                &result.error_code,
                format!(
                    "[{}] Batch request failed",
                    safe_error_code(&result.error_code)
                ),
                status_code,
            ))
        } else {
            outcomes.into_iter().collect()
        }
    }
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for SocketLabsMailer {
    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let message = self.build_message(email).await?;
        let request = self.build_request(vec![message])?;

        let url = format!("{}/email", self.base_url);
        let response = self
            .client
            .post(&url)
            .bearer_auth(&self.api_key)
            .json(&request)
            .send()
            .await?;

        let status = response.status();
        let status_code = status.as_u16();

        if status.is_success() {
            let result: SocketLabsResponse =
                super::read_bounded_json(response, "socketlabs").await?;

            // SocketLabs returns "Success" for successful requests
            if result.error_code == "Success" {
                if let Some((code, reason)) = result
                    .message_results
                    .as_deref()
                    .into_iter()
                    .flatten()
                    .find_map(message_failure_reason)
                {
                    return Err(match code {
                        Some(code) => MailError::provider_with_code(
                            "socketlabs",
                            code,
                            reason,
                            Some(status_code),
                        ),
                        None => MailError::provider_with_status("socketlabs", reason, status_code),
                    });
                }

                let receipt = result
                    .transaction_receipt
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_default();

                Ok(DeliveryResult::with_response(
                    receipt.to_string(),
                    serde_json::json!({
                        "provider": "socketlabs",
                        "error_code": result.error_code,
                        "message_results": result.message_results,
                    }),
                ))
            } else {
                let detail = result
                    .message_results
                    .as_deref()
                    .and_then(|r| r.first())
                    .and_then(message_failure_reason)
                    .map(|(_, reason)| reason);
                let message = match detail {
                    Some(detail) => format!("[{}] {}", safe_error_code(&result.error_code), detail),
                    None => format!(
                        "[{}] delivery rejected",
                        safe_error_code(&result.error_code)
                    ),
                };
                Err(provider_error_from_code(
                    &result.error_code,
                    message,
                    status_code,
                ))
            }
        } else {
            let bytes = super::read_bounded_bytes(response, "socketlabs").await?;
            let Ok(error) = serde_json::from_slice::<SocketLabsResponse>(&bytes) else {
                return Err(super::unparseable_json_error("socketlabs", status_code));
            };
            let detail = error
                .message_results
                .as_deref()
                .and_then(|r| r.first())
                .and_then(message_failure_reason)
                .map(|(_, reason)| reason);
            let message = match detail {
                Some(detail) => format!("[{}] {}", safe_error_code(&error.error_code), detail),
                None => format!("[{}] Request failed", safe_error_code(&error.error_code)),
            };
            Err(provider_error_from_code(
                &error.error_code,
                message,
                status_code,
            ))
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

        // Build all messages
        let mut messages = Vec::with_capacity(emails.len());
        for email in emails {
            messages.push(self.build_message(email).await?);
        }

        let request = self.build_request(messages)?;

        let url = format!("{}/email", self.base_url);
        let response = self
            .client
            .post(&url)
            .bearer_auth(&self.api_key)
            .json(&request)
            .send()
            .await?;

        let status = response.status();
        let status_code = status.as_u16();

        if status.is_success() {
            let result: SocketLabsResponse =
                super::read_bounded_json(response, "socketlabs").await?;
            Self::map_batch_response(result, emails.len(), status_code, true)
        } else {
            let bytes = super::read_bounded_bytes(response, "socketlabs").await?;
            let Ok(error) = serde_json::from_slice::<SocketLabsResponse>(&bytes) else {
                return Err(super::unparseable_json_error("socketlabs", status_code));
            };
            if status == reqwest::StatusCode::BAD_REQUEST
                && error.error_code == "Warning"
                && error
                    .message_results
                    .as_deref()
                    .is_some_and(|r| !r.is_empty())
            {
                Self::map_batch_response(error, emails.len(), status_code, false)
            } else {
                Err(provider_error_from_code(
                    &error.error_code,
                    format!("[{}] Request failed", safe_error_code(&error.error_code)),
                    status_code,
                ))
            }
        }
    }

    fn provider_name(&self) -> &'static str {
        "socketlabs"
    }
}

fn is_socketlabs_merge_entry(value: &Value) -> bool {
    let Value::Object(map) = value else {
        return false;
    };
    let field = map.get("Field").or_else(|| map.get("field"));
    let val = map.get("Value").or_else(|| map.get("value"));
    map.len() == 2
        && matches!(field, Some(Value::String(_)))
        && matches!(val, Some(Value::String(_)))
}

fn is_string_object(value: &Value) -> bool {
    matches!(value, Value::Object(map) if map.values().all(Value::is_string))
}

fn parse_merge_data(email: &Email) -> Result<Option<serde_json::Map<String, Value>>, MailError> {
    const EXPECTED: &str = "JSON object with optional `PerMessage` and `Global` merge data";
    let Some(map) = super::option_object(email, "merge_data")? else {
        return Ok(None);
    };

    for (key, value) in map {
        match key.as_str() {
            "PerMessage" => {
                let Value::Array(items) = value else {
                    return Err(super::invalid_provider_option("merge_data", EXPECTED));
                };
                let valid = items.iter().all(|item| match item {
                    Value::Array(entries) => entries.iter().all(is_socketlabs_merge_entry),
                    Value::Object(_) => is_string_object(item),
                    _ => false,
                });
                if !valid {
                    return Err(super::invalid_provider_option("merge_data", EXPECTED));
                }
            }
            "Global" => {
                let valid = match value {
                    Value::Array(entries) => entries.iter().all(is_socketlabs_merge_entry),
                    Value::Object(_) => is_string_object(value),
                    _ => false,
                };
                if !valid {
                    return Err(super::invalid_provider_option("merge_data", EXPECTED));
                }
            }
            _ => return Err(super::invalid_provider_option("merge_data", EXPECTED)),
        }
    }

    Ok(Some(map.clone()))
}

fn batch_message_id(receipt: Option<&str>, index: usize) -> String {
    match receipt {
        Some(receipt) => format!("{receipt}-{index}"),
        None => String::new(),
    }
}

fn known_socketlabs_error_code(raw: Option<&str>) -> Option<&'static str> {
    match raw?.trim() {
        "Warning" => Some("Warning"),
        "InternalError" => Some("InternalError"),
        "EmptyMessage" => Some("EmptyMessage"),
        "EmptyMessages" => Some("EmptyMessages"),
        "EmptySubject" => Some("EmptySubject"),
        "EmptyToAddress" => Some("EmptyToAddress"),
        "InvalidFrom" => Some("InvalidFrom"),
        "InvalidFromAddress" => Some("InvalidFromAddress"),
        "InvalidToAddress" => Some("InvalidToAddress"),
        "InvalidRecipients" => Some("InvalidRecipients"),
        "InvalidAddress" => Some("InvalidAddress"),
        "InvalidAuthentication" => Some("InvalidAuthentication"),
        "AuthenticationFailed" => Some("AuthenticationFailed"),
        "AuthenticationValidationFailed" => Some("AuthenticationValidationFailed"),
        "InvalidServerId" => Some("InvalidServerId"),
        "AccountDisabled" => Some("AccountDisabled"),
        "TooManyMessages" => Some("TooManyMessages"),
        "InvalidJson" => Some("InvalidJson"),
        "InvalidReplyTo" => Some("InvalidReplyTo"),
        "InvalidReplyToAddress" => Some("InvalidReplyToAddress"),
        "InvalidCcAddress" => Some("InvalidCcAddress"),
        "InvalidBccAddress" => Some("InvalidBccAddress"),
        "InvalidAttachment" => Some("InvalidAttachment"),
        "InvalidCustomHeaders" => Some("InvalidCustomHeaders"),
        "InvalidMetadata" => Some("InvalidMetadata"),
        "InvalidTags" => Some("InvalidTags"),
        "InvalidCharset" => Some("InvalidCharset"),
        "InvalidMergeData" => Some("InvalidMergeData"),
        "InvalidApiTemplate" => Some("InvalidApiTemplate"),
        "MessageTooLarge" => Some("MessageTooLarge"),
        "NoValidRecipients" => Some("NoValidRecipients"),
        "InvalidMessage" => Some("InvalidMessage"),
        "InvalidApiKey" => Some("InvalidApiKey"),
        "ServerDisabled" => Some("ServerDisabled"),
        "ServerNotFound" => Some("ServerNotFound"),
        "TooManyRecipients" => Some("TooManyRecipients"),
        "RecipientValidationMaxExceeded" => Some("RecipientValidationMaxExceeded"),
        "RecipientValidationNoneAccepted" => Some("RecipientValidationNoneAccepted"),
        "EmailAddressValidationMissingAt" => Some("EmailAddressValidationMissingAt"),
        "EmailAddressValidationMissingDomain" => Some("EmailAddressValidationMissingDomain"),
        "EmailAddressValidationInvalid" => Some("EmailAddressValidationInvalid"),
        "EmailAddressValidationFailed" => Some("EmailAddressValidationFailed"),
        "Rejected" => Some("Rejected"),
        "SuppressionList" => Some("SuppressionList"),
        "InvalidTemplateId" => Some("InvalidTemplateId"),
        "TemplateNotFound" => Some("TemplateNotFound"),
        "ApiKeyNotFound" => Some("ApiKeyNotFound"),
        "Timeout" => Some("Timeout"),
        "UnknownError" => Some("UnknownError"),
        _ => None,
    }
}

fn safe_error_code(raw: &str) -> &'static str {
    known_socketlabs_error_code(Some(raw)).unwrap_or("UnknownError")
}

fn provider_error_from_code(raw_code: &str, message: String, status_code: u16) -> MailError {
    match known_socketlabs_error_code(Some(raw_code)) {
        Some(code) => MailError::provider_with_code("socketlabs", code, message, Some(status_code)),
        None => MailError::provider_with_status("socketlabs", message, status_code),
    }
}

fn failed_address_error_codes(
    addresses: Option<&[SocketLabsAddressResult]>,
) -> Vec<(&'static str, Option<&'static str>)> {
    let Some(addresses) = addresses else {
        return Vec::new();
    };

    addresses
        .iter()
        .filter_map(|addr| {
            let raw_code = addr
                .error_code
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty());
            let rejected = addr.accepted == Some(false);
            let bad_code = raw_code.is_some_and(|c| c != "Success");
            if rejected || bad_code {
                let real_code = match raw_code {
                    Some(c) if c != "Success" => known_socketlabs_error_code(Some(c)),
                    _ => None,
                };
                let label = real_code.unwrap_or("Rejected");
                Some((label, real_code))
            } else {
                None
            }
        })
        .take(MAX_ADDRESS_ERROR_CODES)
        .collect()
}

fn message_failure_reason(mr: &SocketLabsMessageResult) -> Option<(Option<&'static str>, String)> {
    let failed_addrs = failed_address_error_codes(mr.address_result.as_deref());
    let failed_labels: Vec<&'static str> = failed_addrs.iter().map(|(label, _)| *label).collect();
    let first_addr_code = failed_addrs.iter().find_map(|(_, code)| *code);
    let raw_code = mr
        .error_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    match raw_code {
        Some("Success") if failed_labels.is_empty() => None,
        Some("Success") => Some((
            first_addr_code,
            format!("[Success] address errors: {}", failed_labels.join(", ")),
        )),
        Some(code) if failed_labels.is_empty() => {
            let structured = known_socketlabs_error_code(Some(code));
            Some((
                structured,
                format!("[{}] message delivery failed", safe_error_code(code)),
            ))
        }
        Some(code) => {
            let structured = known_socketlabs_error_code(Some(code)).or(first_addr_code);
            Some((
                structured,
                format!(
                    "[{}] address errors: {}",
                    safe_error_code(code),
                    failed_labels.join(", ")
                ),
            ))
        }
        None if failed_labels.is_empty() => Some((
            None,
            "[UnknownError] missing message error code in response".to_string(),
        )),
        None => Some((
            first_addr_code,
            format!(
                "[UnknownError] address errors: {}",
                failed_labels.join(", ")
            ),
        )),
    }
}

// ============================================================================
// SocketLabs API Types
// ============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct SocketLabsRequest {
    #[serde(rename = "serverId")]
    server_id: i64,
    #[serde(rename = "Messages")]
    messages: Vec<SocketLabsMessage>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct SocketLabsMessage {
    from: SocketLabsAddress,
    to: Vec<SocketLabsAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "CC")]
    cc: Option<Vec<SocketLabsAddress>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "BCC")]
    bcc: Option<Vec<SocketLabsAddress>>,
    subject: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    html_body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text_body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    amp_body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<SocketLabsAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachments: Option<Vec<SocketLabsAttachment>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_headers: Option<Vec<SocketLabsCustomHeader>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    api_template: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mailing_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    charset: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    merge_data: Option<serde_json::Map<String, Value>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SocketLabsAddress {
    email_address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    friendly_name: Option<String>,
}

impl SocketLabsAddress {
    fn from_address(addr: &crate::Address) -> Result<Self, MailError> {
        Ok(Self {
            email_address: addr.to_ascii()?,
            friendly_name: addr.name.clone(),
        })
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct SocketLabsAttachment {
    name: String,
    content_type: String,
    content: String, // Base64 encoded
    content_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
struct SocketLabsCustomHeader {
    name: String,
    value: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SocketLabsResponse {
    #[serde(alias = "errorCode")]
    error_code: String,
    #[serde(default, alias = "messageResults")]
    message_results: Option<Vec<SocketLabsMessageResult>>,
    #[serde(default, alias = "transactionReceipt")]
    transaction_receipt: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
struct SocketLabsMessageResult {
    #[serde(default, alias = "index")]
    index: Option<i32>,
    #[serde(default, alias = "errorCode")]
    error_code: Option<String>,
    #[serde(
        default,
        alias = "AddressResults",
        alias = "addressResult",
        alias = "addressResults"
    )]
    address_result: Option<Vec<SocketLabsAddressResult>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
struct SocketLabsAddressResult {
    #[serde(default, alias = "accepted")]
    accepted: Option<bool>,
    #[serde(default, alias = "errorCode")]
    error_code: Option<String>,
}
