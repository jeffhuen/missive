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
const MAX_ERROR_MESSAGE_CHARS: usize = 256;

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

        let mut message = SocketLabsMessage {
            from: SocketLabsAddress::from_address(from)?,
            to: email
                .to
                .iter()
                .map(SocketLabsAddress::from_address)
                .collect::<Result<_, _>>()?,
            cc: if email.cc.is_empty() {
                None
            } else {
                Some(
                    email
                        .cc
                        .iter()
                        .map(SocketLabsAddress::from_address)
                        .collect::<Result<_, _>>()?,
                )
            },
            bcc: if email.bcc.is_empty() {
                None
            } else {
                Some(
                    email
                        .bcc
                        .iter()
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
        if let Some(api_template) = email.provider_options.get("api_template") {
            message.api_template = api_template.as_str().map(|s| s.to_string());
        }
        if let Some(message_id) = email.provider_options.get("message_id") {
            message.message_id = message_id.as_str().map(|s| s.to_string());
        }
        if let Some(mailing_id) = email.provider_options.get("mailing_id") {
            message.mailing_id = mailing_id.as_str().map(|s| s.to_string());
        }
        if let Some(charset) = email.provider_options.get("charset") {
            message.charset = charset.as_str().map(|s| s.to_string());
        }
        if let Some(amp_body) = email.provider_options.get("amp_body") {
            message.amp_body = amp_body.as_str().map(|s| s.to_string());
        }
        if let Some(merge_data) = email.provider_options.get("merge_data") {
            message.merge_data = Some(merge_data.clone());
        }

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
            .header("Content-Type", "application/json")
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("User-Agent", format!("missive/{}", crate::VERSION))
            .json(&request)
            .send()
            .await?;

        let status = response.status();
        let status_code = status.as_u16();

        if status.is_success() {
            let result: SocketLabsResponse = response.json().await?;

            // SocketLabs returns "Success" for successful requests
            if result.error_code == "Success" {
                if let Some(reason) = result
                    .message_results
                    .as_deref()
                    .into_iter()
                    .flatten()
                    .find_map(message_failure_reason)
                {
                    return Err(MailError::provider_with_status(
                        "socketlabs",
                        reason,
                        status_code,
                    ));
                }

                let Some(receipt) = result
                    .transaction_receipt
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                else {
                    return Err(MailError::provider_with_status(
                        "socketlabs",
                        "[Success] missing transaction receipt in response",
                        status_code,
                    ));
                };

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
                    .unwrap_or_else(|| "Unknown error".to_string());
                Err(MailError::provider_with_status(
                    "socketlabs",
                    format!(
                        "[{}] {}",
                        sanitize_provider_message(&result.error_code),
                        detail
                    ),
                    status_code,
                ))
            }
        } else {
            let error: SocketLabsResponse =
                response
                    .json()
                    .await
                    .unwrap_or_else(|_| SocketLabsResponse {
                        error_code: "UnknownError".to_string(),
                        message_results: None,
                        transaction_receipt: None,
                    });
            Err(MailError::provider_with_status(
                "socketlabs",
                format!(
                    "[{}] Request failed",
                    sanitize_provider_message(&error.error_code)
                ),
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
            .header("Content-Type", "application/json")
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("User-Agent", format!("missive/{}", crate::VERSION))
            .json(&request)
            .send()
            .await?;

        let status = response.status();
        let status_code = status.as_u16();

        if status.is_success() {
            let result: SocketLabsResponse = response.json().await?;
            let receipt = result
                .transaction_receipt
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let message_results = result.message_results.unwrap_or_default();

            if message_results.is_empty() {
                if result.error_code == "Success" {
                    let Some(receipt) = receipt else {
                        return Err(MailError::provider_with_status(
                            "socketlabs",
                            "[Success] missing transaction receipt in response",
                            status_code,
                        ));
                    };

                    return Ok((0..emails.len())
                        .map(|i| {
                            DeliveryResult::with_response(
                                format!("{}-{}", receipt, i),
                                serde_json::json!({
                                    "provider": "socketlabs",
                                    "error_code": "Success",
                                }),
                            )
                        })
                        .collect());
                }

                return Err(MailError::provider_with_status(
                    "socketlabs",
                    format!(
                        "[{}] Batch request failed",
                        sanitize_provider_message(&result.error_code)
                    ),
                    status_code,
                ));
            }

            let batch_len = emails.len();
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
                    Some(mr) => match (message_failure_reason(&mr), receipt) {
                        (None, Some(receipt)) => Ok(DeliveryResult::with_response(
                            format!("{}-{}", receipt, idx),
                            serde_json::json!({
                                "provider": "socketlabs",
                                "error_code": mr.error_code,
                            }),
                        )),
                        (Some(reason), _) => Err(MailError::provider_with_status(
                            "socketlabs",
                            reason,
                            status_code,
                        )),
                        (None, None) => Err(MailError::provider_with_status(
                            "socketlabs",
                            "[Success] missing transaction receipt in response",
                            status_code,
                        )),
                    },
                    None => Err(MailError::provider_with_status(
                        "socketlabs",
                        format!(
                            "[{}] missing message result for index {}",
                            sanitize_provider_message(&result.error_code),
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
            } else if result.error_code != "Success" {
                Err(MailError::provider_with_status(
                    "socketlabs",
                    format!(
                        "[{}] Batch request failed",
                        sanitize_provider_message(&result.error_code)
                    ),
                    status_code,
                ))
            } else {
                outcomes.into_iter().collect()
            }
        } else {
            let error: SocketLabsResponse =
                response
                    .json()
                    .await
                    .unwrap_or_else(|_| SocketLabsResponse {
                        error_code: "UnknownError".to_string(),
                        message_results: None,
                        transaction_receipt: None,
                    });
            Err(MailError::provider_with_status(
                "socketlabs",
                format!(
                    "[{}] Request failed",
                    sanitize_provider_message(&error.error_code)
                ),
                status_code,
            ))
        }
    }

    fn provider_name(&self) -> &'static str {
        "socketlabs"
    }
}

fn failed_address_error_codes(addresses: Option<&[SocketLabsAddressResult]>) -> Vec<String> {
    let Some(addresses) = addresses else {
        return Vec::new();
    };

    addresses
        .iter()
        .filter_map(|addr| {
            let code = addr
                .error_code
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty());
            let rejected = addr.accepted == Some(false);
            let bad_code = code.is_some_and(|c| c != "Success");
            if rejected || bad_code {
                let label = match code {
                    Some(c) if c != "Success" => sanitize_provider_message(c),
                    _ => "Rejected".to_string(),
                };
                Some(label)
            } else {
                None
            }
        })
        .collect()
}

fn message_failure_reason(mr: &SocketLabsMessageResult) -> Option<String> {
    let failed_addrs = failed_address_error_codes(mr.address_result.as_deref());
    let msg_code = mr
        .error_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let reason = match msg_code {
        Some("Success") if failed_addrs.is_empty() => return None,
        Some("Success") => format!("[Success] address errors: {}", failed_addrs.join(", ")),
        Some(code) if failed_addrs.is_empty() => {
            format!(
                "[{}] message delivery failed",
                sanitize_provider_message(code)
            )
        }
        Some(code) => format!(
            "[{}] address errors: {}",
            sanitize_provider_message(code),
            failed_addrs.join(", ")
        ),
        None if failed_addrs.is_empty() => {
            "[UnknownError] missing message error code in response".to_string()
        }
        None => format!("[UnknownError] address errors: {}", failed_addrs.join(", ")),
    };

    Some(sanitize_provider_message(&reason))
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
    merge_data: Option<Value>,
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
    error_code: String,
    #[serde(default)]
    message_results: Option<Vec<SocketLabsMessageResult>>,
    #[serde(default)]
    transaction_receipt: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
struct SocketLabsMessageResult {
    #[serde(default)]
    index: Option<i32>,
    #[serde(default)]
    error_code: Option<String>,
    #[serde(default, alias = "AddressResults")]
    address_result: Option<Vec<SocketLabsAddressResult>>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
struct SocketLabsAddressResult {
    #[serde(default)]
    accepted: Option<bool>,
    #[serde(default)]
    error_code: Option<String>,
}
