//! SendGrid API provider.
//!
//! # Example
//!
//! ```rust
//! use missive::providers::SendGridMailer;
//!
//! let mailer = SendGridMailer::new("SG.xxxxx");
//! # let _ = mailer;
//! ```
//!
//! ## Provider Options
//!
//! SendGrid-specific options can be set via `provider_option`:
//!
//! ### Personalization Options
//!
//! ```rust
//! use missive::Email;
//! use serde_json::json;
//!
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .subject("Hello")
//!     .provider_option("dynamic_template_data", json!({"name": "John"}))
//!     .provider_option("custom_args", json!({"campaign_id": "123"}))
//!     .provider_option("substitutions", json!({"-name-": "John"}));
//! # assert_eq!(email.subject_line(), "Hello");
//! ```
//!
//! ### Body Options
//!
//! ```rust
//! use missive::Email;
//! use serde_json::json;
//!
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .subject("Hello")
//!     .provider_option("template_id", "d-xxxxx")
//!     .provider_option("categories", vec!["welcome", "user"])
//!     .provider_option("asm", json!({"group_id": 1, "groups_to_display": [1, 2, 3]}))
//!     .provider_option("mail_settings", json!({"sandbox_mode": {"enable": true}}))
//!     .provider_option("tracking_settings", json!({"click_tracking": {"enable": true}}))
//!     .provider_option("send_at", 1617260400)
//!     .provider_option("batch_id", "batch-123")
//!     .provider_option("ip_pool_name", "my-pool");
//! # assert_eq!(email.subject_line(), "Hello");
//! ```
//!
//! ### Custom Personalizations
//!
//! For advanced use cases, you can override the entire personalizations array:
//!
//! ```rust
//! use missive::Email;
//! use serde_json::json;
//!
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .subject("Hello")
//!     .provider_option("personalizations", json!([
//!         {"to": [{"email": "user1@example.com"}], "subject": "Custom 1"},
//!         {"to": [{"email": "user2@example.com"}], "subject": "Custom 2"}
//!     ]));
//! # assert!(email.provider_options().contains_key("personalizations"));
//! ```

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Write;
use std::sync::Arc;

use async_trait::async_trait;
use flate2::Compression;
use flate2::write::GzEncoder;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::address::{Address, normalize_email_to_ascii, validate_header_component};
use crate::email::{Email, PreparedEmail, validate_header_name};
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

const SENDGRID_API_URL: &str = "https://api.sendgrid.com/v3";

/// Request body compression setting for [`SendGridMailer`].
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum SendGridCompression {
    /// Send uncompressed JSON request bodies.
    #[default]
    None,
    /// Compress JSON request bodies with gzip (`Content-Encoding: gzip`).
    Gzip,
}

/// SendGrid API email provider.
#[must_use = "SendGridMailer configuration methods return a modified mailer; chain or assign the returned value"]
pub struct SendGridMailer {
    api_key: String,
    client: super::HttpClient,
    base_url: String,
    compression: SendGridCompression,
}

impl std::fmt::Debug for SendGridMailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SendGridMailer")
            .field("api_key", &super::REDACTED)
            .field("base_url", &super::REDACTED)
            .field("compression", &self.compression)
            .finish_non_exhaustive()
    }
}

impl SendGridMailer {
    /// Create a new SendGrid mailer with the given API key.
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            client: super::default_http_client(),
            base_url: SENDGRID_API_URL.to_string(),
            compression: SendGridCompression::None,
        }
    }

    /// Create with a custom reqwest client.
    pub fn with_client(api_key: impl Into<String>, client: Client) -> Self {
        Self {
            api_key: api_key.into(),
            client: client.into(),
            base_url: SENDGRID_API_URL.to_string(),
            compression: SendGridCompression::None,
        }
    }

    /// Set a custom base URL (for testing).
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }

    /// Set request body compression.
    pub fn compression(mut self, compression: SendGridCompression) -> Self {
        self.compression = compression;
        self
    }

    /// Enable gzip compression for requests.
    pub fn with_gzip(self) -> Self {
        self.compression(SendGridCompression::Gzip)
    }

    async fn build_request<'a>(
        &self,
        email: &'a PreparedEmail,
    ) -> Result<SendGridRequest<'a>, MailError> {
        let raw = email.as_email();
        let from = raw.from.as_ref().ok_or(MailError::MissingField("from"))?;

        // Reuse personalizations validated during prepare_email when available,
        // falling back to parse_personalizations if a generic PreparedEmail::new
        // was passed directly to deliver_prepared.
        let personalizations =
            if let Some(cached) = email.provider_state::<Vec<SendGridPersonalization>>() {
                let _ = parse_sendgrid_personalization_options(raw)?;
                Cow::Borrowed(cached.as_slice())
            } else if let Some(custom) = raw.provider_options.get("personalizations") {
                let _ = parse_sendgrid_personalization_options(raw)?;
                Cow::Owned(parse_personalizations(custom)?)
            } else {
                if raw.to.is_empty() {
                    return Err(MailError::MissingField("to"));
                }
                Cow::Owned(vec![self.build_personalization(raw)?])
            };

        // Build content
        let mut content = Vec::new();
        if let Some(ref text) = raw.text_body {
            content.push(SendGridContent {
                content_type: "text/plain".to_string(),
                value: text.clone(),
            });
        }
        if let Some(ref html) = raw.html_body {
            content.push(SendGridContent {
                content_type: "text/html".to_string(),
                value: html.clone(),
            });
        }

        // Build reply_to or reply_to_list
        let (reply_to, reply_to_list) = if raw.reply_to.len() > 1 {
            (
                None,
                Some(
                    raw.reply_to
                        .iter()
                        .map(sendgrid_address)
                        .collect::<Result<_, MailError>>()?,
                ),
            )
        } else {
            let reply_to = raw.reply_to.first().map(sendgrid_address).transpose()?;
            (reply_to, None)
        };

        let mut request = SendGridRequest {
            personalizations,
            from: sendgrid_address(from)?,
            reply_to,
            reply_to_list,
            subject: raw.subject.clone(),
            content: if content.is_empty() {
                None
            } else {
                Some(content)
            },
            attachments: None,
            headers: None,
            template_id: None,
            categories: None,
            asm: None,
            mail_settings: None,
            tracking_settings: None,
            send_at: None,
            batch_id: None,
            ip_pool_name: None,
        };

        // Add attachments
        if !raw.attachments.is_empty() {
            let mut attachments = Vec::with_capacity(raw.attachments.len());
            for a in &raw.attachments {
                let (disposition, content_id) = match a.disposition {
                    crate::attachment::AttachmentType::Inline => {
                        // For inline attachments, use content_id if provided, else filename
                        let cid = a.content_id.clone().unwrap_or_else(|| a.filename.clone());
                        ("inline".to_string(), Some(cid))
                    }
                    crate::attachment::AttachmentType::Attachment => {
                        ("attachment".to_string(), None)
                    }
                };
                attachments.push(SendGridAttachment {
                    content: a.base64_data_async().await?,
                    filename: a.filename.clone(),
                    content_type: Some(a.content_type.clone()),
                    disposition: Some(disposition),
                    content_id,
                });
            }
            request.attachments = Some(attachments);
        }

        // Custom headers
        request.headers = super::OrderedHeaders::from_unique_headers(&raw.headers, "SendGrid")?;

        // Provider-specific body options
        let body_options = parse_sendgrid_body_options(raw)?;
        request.template_id = body_options.template_id;
        request.categories = body_options.categories;
        request.asm = body_options.asm;
        request.mail_settings = body_options.mail_settings;
        request.tracking_settings = body_options.tracking_settings;
        request.send_at = body_options.send_at;
        request.batch_id = body_options.batch_id;
        request.ip_pool_name = body_options.ip_pool_name;

        Ok(request)
    }

    fn build_personalization(&self, email: &Email) -> Result<SendGridPersonalization, MailError> {
        let recipients = email.deduplicated_recipients();
        let options = parse_sendgrid_personalization_options(email)?;

        Ok(SendGridPersonalization {
            to: recipients
                .to
                .into_iter()
                .map(sendgrid_address)
                .collect::<Result<_, MailError>>()?,
            cc: super::map_optional_addresses(&recipients.cc, sendgrid_address)?,
            bcc: super::map_optional_addresses(&recipients.bcc, sendgrid_address)?,
            from: None,
            subject: None,
            headers: None,
            dynamic_template_data: options.dynamic_template_data,
            custom_args: options.custom_args,
            substitutions: options.substitutions,
            send_at: None,
        })
    }

    fn compress_body(&self, body: &[u8]) -> Result<Vec<u8>, MailError> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(body).map_err(|e| {
            MailError::provider("sendgrid", format!("Failed to compress body: {}", e))
        })?;
        encoder.finish().map_err(|e| {
            MailError::provider("sendgrid", format!("Failed to finish compression: {}", e))
        })
    }
}

struct SendGridBodyOptions {
    template_id: Option<String>,
    categories: Option<Vec<String>>,
    asm: Option<SendGridAsm>,
    mail_settings: Option<serde_json::Map<String, Value>>,
    tracking_settings: Option<serde_json::Map<String, Value>>,
    send_at: Option<i64>,
    batch_id: Option<String>,
    ip_pool_name: Option<String>,
}

struct SendGridPersonalizationOptions {
    dynamic_template_data: Option<serde_json::Map<String, Value>>,
    custom_args: Option<HashMap<String, String>>,
    substitutions: Option<HashMap<String, String>>,
}

fn parse_string_map_value(
    value: &Value,
    option_key: &str,
) -> Result<HashMap<String, String>, MailError> {
    let Value::Object(map) = value else {
        return Err(super::invalid_provider_option(
            option_key,
            "JSON object with string values",
        ));
    };
    let mut out = HashMap::with_capacity(map.len());
    for (k, v) in map {
        let Value::String(s) = v else {
            return Err(super::invalid_provider_option(
                option_key,
                "JSON object with string values",
            ));
        };
        out.insert(k.clone(), s.clone());
    }
    Ok(out)
}

fn parse_ordered_headers_value(
    value: &Value,
    option_key: &str,
) -> Result<Vec<(String, String)>, MailError> {
    let Value::Object(map) = value else {
        return Err(super::invalid_provider_option(
            option_key,
            "JSON object with string values",
        ));
    };
    let mut out = Vec::with_capacity(map.len());
    for (k, v) in map {
        let Value::String(s) = v else {
            return Err(super::invalid_provider_option(
                option_key,
                "JSON object with string values",
            ));
        };
        out.push((k.clone(), s.clone()));
    }
    Ok(out)
}

fn option_string_map(
    email: &Email,
    key: &str,
) -> Result<Option<HashMap<String, String>>, MailError> {
    match email.provider_options.get(key) {
        None => Ok(None),
        Some(value) => parse_string_map_value(value, key).map(Some),
    }
}

fn parse_asm(email: &Email) -> Result<Option<SendGridAsm>, MailError> {
    const EXPECTED: &str =
        "JSON object with integer `group_id` and optional integer array `groups_to_display`";
    let Some(map) = super::option_object(email, "asm")? else {
        return Ok(None);
    };
    let Some(group_id) = map.get("group_id").and_then(Value::as_i64) else {
        return Err(super::invalid_provider_option("asm", EXPECTED));
    };
    let groups_to_display = match map.get("groups_to_display") {
        None => None,
        Some(Value::Array(items)) => {
            let mut groups = Vec::with_capacity(items.len());
            for item in items {
                let Some(id) = item.as_i64() else {
                    return Err(super::invalid_provider_option("asm", EXPECTED));
                };
                groups.push(id);
            }
            Some(groups)
        }
        Some(_) => return Err(super::invalid_provider_option("asm", EXPECTED)),
    };
    if map
        .keys()
        .any(|k| k != "group_id" && k != "groups_to_display")
    {
        return Err(super::invalid_provider_option("asm", EXPECTED));
    }
    Ok(Some(SendGridAsm {
        group_id,
        groups_to_display,
    }))
}

fn validate_settings_object(
    email: &Email,
    key: &str,
    validate_entry: impl Fn(&str, &serde_json::Map<String, Value>) -> bool,
) -> Result<Option<serde_json::Map<String, Value>>, MailError> {
    const EXPECTED: &str = "JSON object of valid setting objects";
    let Some(map) = super::option_object(email, key)? else {
        return Ok(None);
    };
    for (setting_name, setting_value) in map {
        let Value::Object(entry) = setting_value else {
            return Err(super::invalid_provider_option(key, EXPECTED));
        };
        if !validate_entry(setting_name, entry) {
            return Err(super::invalid_provider_option(key, EXPECTED));
        }
    }
    Ok(Some(map.clone()))
}

fn validate_mail_setting_entry(name: &str, entry: &serde_json::Map<String, Value>) -> bool {
    match name {
        "bcc" => entry.iter().all(|(k, v)| match k.as_str() {
            "enable" => v.is_boolean(),
            "email" => v.is_string(),
            _ => false,
        }),
        "bypass_list_management"
        | "bypass_spam_management"
        | "bypass_bounce_management"
        | "bypass_unsubscribe_management"
        | "sandbox_mode" => entry.iter().all(|(k, v)| k == "enable" && v.is_boolean()),
        "footer" => entry.iter().all(|(k, v)| match k.as_str() {
            "enable" => v.is_boolean(),
            "text" | "html" => v.is_string(),
            _ => false,
        }),
        "spam_check" => entry.iter().all(|(k, v)| match k.as_str() {
            "enable" => v.is_boolean(),
            "threshold" => v.as_i64().is_some(),
            "post_to_url" => v.is_string(),
            _ => false,
        }),
        _ => entry.get("enable").is_none_or(Value::is_boolean),
    }
}

fn validate_tracking_setting_entry(name: &str, entry: &serde_json::Map<String, Value>) -> bool {
    match name {
        "click_tracking" => entry
            .iter()
            .all(|(k, v)| matches!(k.as_str(), "enable" | "enable_text") && v.is_boolean()),
        "open_tracking" => entry.iter().all(|(k, v)| match k.as_str() {
            "enable" => v.is_boolean(),
            "substitution_tag" => v.is_string(),
            _ => false,
        }),
        "subscription_tracking" => entry.iter().all(|(k, v)| match k.as_str() {
            "enable" => v.is_boolean(),
            "text" | "html" | "substitution_tag" => v.is_string(),
            _ => false,
        }),
        "ganalytics" => entry.iter().all(|(k, v)| match k.as_str() {
            "enable" => v.is_boolean(),
            "utm_source" | "utm_medium" | "utm_term" | "utm_content" | "utm_campaign" => {
                v.is_string()
            }
            _ => false,
        }),
        _ => entry.get("enable").is_none_or(Value::is_boolean),
    }
}

fn parse_sendgrid_body_options(email: &Email) -> Result<SendGridBodyOptions, MailError> {
    Ok(SendGridBodyOptions {
        template_id: super::option_str(email, "template_id")?.map(str::to_owned),
        categories: super::option_string_list(email, "categories")?,
        asm: parse_asm(email)?,
        mail_settings: validate_settings_object(
            email,
            "mail_settings",
            validate_mail_setting_entry,
        )?,
        tracking_settings: validate_settings_object(
            email,
            "tracking_settings",
            validate_tracking_setting_entry,
        )?,
        send_at: super::option_i64(email, "send_at")?,
        batch_id: super::option_str(email, "batch_id")?.map(str::to_owned),
        ip_pool_name: super::option_str(email, "ip_pool_name")?.map(str::to_owned),
    })
}

fn parse_sendgrid_personalization_options(
    email: &Email,
) -> Result<SendGridPersonalizationOptions, MailError> {
    Ok(SendGridPersonalizationOptions {
        dynamic_template_data: super::option_object(email, "dynamic_template_data")?.cloned(),
        custom_args: option_string_map(email, "custom_args")?,
        substitutions: option_string_map(email, "substitutions")?,
    })
}

fn validate_sendgrid_email(email: &PreparedEmail) -> Result<(), MailError> {
    let raw = email.as_email();
    if raw.from.is_none() {
        return Err(MailError::MissingField("from"));
    }

    if email
        .provider_state::<Vec<SendGridPersonalization>>()
        .is_none()
    {
        if let Some(custom) = raw.provider_options.get("personalizations") {
            let _ = parse_personalizations(custom)?;
        } else if raw.to.is_empty() {
            return Err(MailError::MissingField("to"));
        }
    }

    super::ensure_unique_header_names(&raw.headers, "SendGrid")?;
    let _ = parse_sendgrid_personalization_options(raw)?;
    let _ = parse_sendgrid_body_options(raw)?;
    Ok(())
}

fn sendgrid_address(addr: &Address) -> Result<SendGridAddress, MailError> {
    Ok(SendGridAddress {
        email: addr.to_ascii()?,
        name: addr.name.clone(),
    })
}

fn parse_sendgrid_address_value(value: &Value) -> Result<SendGridAddress, MailError> {
    const EXPECTED: &str = "array of personalization objects with valid address objects";
    let Value::Object(map) = value else {
        return Err(super::invalid_provider_option("personalizations", EXPECTED));
    };
    if map.keys().any(|k| k != "email" && k != "name") {
        return Err(super::invalid_provider_option("personalizations", EXPECTED));
    }
    let Some(Value::String(raw_email)) = map.get("email") else {
        return Err(super::invalid_provider_option("personalizations", EXPECTED));
    };
    let name = match map.get("name") {
        None => None,
        Some(Value::String(raw_name)) => {
            validate_header_component("display name", raw_name)?;
            Some(raw_name.clone())
        }
        Some(_) => return Err(super::invalid_provider_option("personalizations", EXPECTED)),
    };
    let email = normalize_email_to_ascii(raw_email)?.into_owned();
    Ok(SendGridAddress { email, name })
}

fn parse_sendgrid_address_array(value: &Value) -> Result<Vec<SendGridAddress>, MailError> {
    const EXPECTED: &str = "array of personalization objects with valid address arrays";
    let Value::Array(items) = value else {
        return Err(super::invalid_provider_option("personalizations", EXPECTED));
    };
    items.iter().map(parse_sendgrid_address_value).collect()
}

fn parse_personalizations(custom: &Value) -> Result<Vec<SendGridPersonalization>, MailError> {
    const EXPECTED: &str = "non-empty JSON array of valid personalization objects";
    let Value::Array(items) = custom else {
        return Err(super::invalid_provider_option("personalizations", EXPECTED));
    };

    if items.is_empty() {
        return Err(MailError::MissingField("to"));
    }

    let mut personalizations = Vec::with_capacity(items.len());
    for item in items {
        let Value::Object(map) = item else {
            return Err(super::invalid_provider_option("personalizations", EXPECTED));
        };

        for key in map.keys() {
            if !matches!(
                key.as_str(),
                "to" | "cc"
                    | "bcc"
                    | "from"
                    | "subject"
                    | "headers"
                    | "dynamic_template_data"
                    | "custom_args"
                    | "substitutions"
                    | "send_at"
            ) {
                return Err(super::invalid_provider_option("personalizations", EXPECTED));
            }
        }

        let Some(to_value) = map.get("to") else {
            return Err(super::invalid_provider_option("personalizations", EXPECTED));
        };
        let to = parse_sendgrid_address_array(to_value)?;
        if to.is_empty() {
            return Err(MailError::MissingField("to"));
        }

        let cc = map
            .get("cc")
            .map(parse_sendgrid_address_array)
            .transpose()?;
        let bcc = map
            .get("bcc")
            .map(parse_sendgrid_address_array)
            .transpose()?;
        let from = map
            .get("from")
            .map(parse_sendgrid_address_value)
            .transpose()?;

        let subject = match map.get("subject") {
            None => None,
            Some(Value::String(s)) => {
                validate_header_component("subject", s)?;
                Some(s.clone())
            }
            Some(_) => return Err(super::invalid_provider_option("personalizations", EXPECTED)),
        };

        let headers = match map.get("headers") {
            None => None,
            Some(val) => {
                let parsed = parse_ordered_headers_value(val, "personalizations")?;
                for (name, value) in &parsed {
                    validate_header_name(name)?;
                    validate_header_component("header value", value)?;
                }
                Some(super::OrderedHeaders::from_unique_pairs(
                    parsed, "SendGrid",
                )?)
            }
        };

        let dynamic_template_data = match map.get("dynamic_template_data") {
            None => None,
            Some(Value::Object(obj)) => Some(obj.clone()),
            Some(_) => return Err(super::invalid_provider_option("personalizations", EXPECTED)),
        };

        let custom_args = map
            .get("custom_args")
            .map(|val| parse_string_map_value(val, "personalizations"))
            .transpose()?;

        let substitutions = map
            .get("substitutions")
            .map(|val| parse_string_map_value(val, "personalizations"))
            .transpose()?;

        let send_at = match map.get("send_at") {
            None => None,
            Some(val) => Some(
                val.as_i64()
                    .ok_or_else(|| super::invalid_provider_option("personalizations", EXPECTED))?,
            ),
        };

        personalizations.push(SendGridPersonalization {
            to,
            cc,
            bcc,
            from,
            subject,
            headers,
            dynamic_template_data,
            custom_args,
            substitutions,
            send_at,
        });
    }

    Ok(personalizations)
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for SendGridMailer {
    fn prepare_email(
        &self,
        email: Email,
        default_from: Option<Address>,
    ) -> Result<PreparedEmail, MailError> {
        if email.provider_options.contains_key("personalizations") {
            let mut prepared = PreparedEmail::with_default_from_allowing_empty_to(
                email,
                default_from,
                self.provider_name(),
            )?;
            if let Some(custom) = prepared.provider_options().get("personalizations") {
                let personalizations = parse_personalizations(custom)?;
                prepared.set_provider_state(Arc::new(personalizations));
            }
            Ok(prepared)
        } else {
            PreparedEmail::with_default_from(email, default_from)
        }
    }

    fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
        PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
        for email in emails {
            validate_sendgrid_email(email)?;
        }
        Ok(())
    }

    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let request = self.build_request(email).await?;

        let url = format!("{}/mail/send", self.base_url);
        let req = self.client.post(&url).bearer_auth(&self.api_key);
        let response = match self.compression {
            SendGridCompression::Gzip => {
                let json_body = serde_json::to_vec(&request)?;
                let compressed = self.compress_body(&json_body)?;
                req.header("Content-Type", "application/json")
                    .header("Content-Encoding", "gzip")
                    .body(compressed)
                    .send()
                    .await?
            }
            SendGridCompression::None => req.json(&request).send().await?,
        };

        let status = response.status();

        // SendGrid returns 202 Accepted on success with no body
        if status.is_success() {
            // Extract message ID from X-Message-Id header if present
            let message_id = response
                .headers()
                .get("X-Message-Id")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string())
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

            Ok(DeliveryResult::with_response(
                message_id,
                serde_json::json!({ "provider": "sendgrid" }),
            ))
        } else {
            let bytes = super::read_bounded_bytes(response, "sendgrid").await?;
            Err(parse_sendgrid_error(&bytes, status.as_u16()))
        }
    }

    fn provider_name(&self) -> &'static str {
        "sendgrid"
    }
}

// ============================================================================
// SendGrid API Types
// ============================================================================

#[derive(Debug, Serialize)]
struct SendGridRequest<'a> {
    personalizations: Cow<'a, [SendGridPersonalization]>,
    from: SendGridAddress,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<SendGridAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to_list: Option<Vec<SendGridAddress>>,
    subject: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<Vec<SendGridContent>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachments: Option<Vec<SendGridAttachment>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    headers: Option<super::OrderedHeaders>,
    #[serde(skip_serializing_if = "Option::is_none")]
    template_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    categories: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    asm: Option<SendGridAsm>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mail_settings: Option<serde_json::Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tracking_settings: Option<serde_json::Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    send_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    batch_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ip_pool_name: Option<String>,
}

#[derive(Debug, Serialize)]
struct SendGridAsm {
    group_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    groups_to_display: Option<Vec<i64>>,
}

#[derive(Debug, Clone, Serialize)]
struct SendGridPersonalization {
    to: Vec<SendGridAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cc: Option<Vec<SendGridAddress>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bcc: Option<Vec<SendGridAddress>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<SendGridAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    headers: Option<super::OrderedHeaders>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dynamic_template_data: Option<serde_json::Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_args: Option<HashMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    substitutions: Option<HashMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    send_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
struct SendGridAddress {
    email: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Debug, Serialize)]
struct SendGridContent {
    #[serde(rename = "type")]
    content_type: String,
    value: String,
}

#[derive(Debug, Serialize)]
struct SendGridAttachment {
    content: String, // Base64 encoded
    filename: String,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    content_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    disposition: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content_id: Option<String>,
}

fn parse_sendgrid_error(bytes: &[u8], status_code: u16) -> MailError {
    let Ok(error) = serde_json::from_slice::<SendGridError>(bytes) else {
        return super::unparseable_json_error("sendgrid", status_code);
    };

    let message = if error.errors.is_empty() {
        format!("request rejected (HTTP {status_code})")
    } else {
        format!(
            "request rejected with {} error(s) (HTTP {status_code})",
            error.errors.len()
        )
    };

    MailError::provider_with_status("sendgrid", message, status_code)
}

#[derive(Debug, Deserialize)]
struct SendGridError {
    #[serde(default)]
    errors: Vec<serde::de::IgnoredAny>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::Attachment;

    fn personalization_only_email() -> Email {
        Email::new()
            .from("sender@example.com")
            .subject("Hello")
            .text_body("Body")
            .provider_option(
                "personalizations",
                json!([
                    {"to": [{"email": "user1@example.com"}], "subject": "Custom 1"},
                    {"to": [{"email": "user2@例え.jp", "name": "User Two"}]}
                ]),
            )
    }

    #[test]
    fn prepare_email_accepts_valid_personalization_only_email() {
        let mailer = SendGridMailer::new("SG.test");
        let prepared = mailer
            .prepare_email(personalization_only_email(), None)
            .unwrap();
        assert!(prepared.to_addresses().is_empty());
    }

    #[test]
    fn prepare_email_applies_default_from_for_personalization_only_email() {
        let mailer = SendGridMailer::new("SG.test");
        let email = Email::new().subject("Hello").provider_option(
            "personalizations",
            json!([{"to": [{"email": "user@example.com"}]}]),
        );

        let prepared = mailer
            .prepare_email(email, Some(Address::new("default@example.com")))
            .unwrap();
        assert_eq!(
            prepared.from_address().map(Address::email),
            Some("default@example.com")
        );
    }

    #[test]
    fn prepare_email_rejects_shared_validation_failures_with_personalizations() {
        let mailer = SendGridMailer::new("SG.test");

        let bad_from = personalization_only_email().from("not-an-email");
        assert!(matches!(
            mailer.prepare_email(bad_from, None),
            Err(MailError::InvalidAddress(_))
        ));

        let bad_subject = personalization_only_email().subject("Hi\r\nBcc: evil@example.com");
        assert!(matches!(
            mailer.prepare_email(bad_subject, None),
            Err(MailError::BuildError(_))
        ));

        let bad_header = personalization_only_email().header("X-Test", "ok\r\nEvil: 1");
        assert!(matches!(
            mailer.prepare_email(bad_header, None),
            Err(MailError::BuildError(_))
        ));

        let bad_attachment = personalization_only_email()
            .attachment(Attachment::from_bytes("bad\r\nname.txt", b"data".to_vec()));
        assert!(matches!(
            mailer.prepare_email(bad_attachment, None),
            Err(MailError::BuildError(_))
        ));

        let bad_reply_to = personalization_only_email().reply_to("bad@");
        assert!(matches!(
            mailer.prepare_email(bad_reply_to, None),
            Err(MailError::InvalidAddress(_))
        ));
    }

    #[test]
    fn prepare_email_rejects_invalid_personalization_addresses_and_headers() {
        let mailer = SendGridMailer::new("SG.test");

        let bad_to = Email::new()
            .from("sender@example.com")
            .provider_option("personalizations", json!([{"to": [{"email": "bad@"}]}]));
        assert!(matches!(
            mailer.prepare_email(bad_to, None),
            Err(MailError::InvalidAddress(_))
        ));

        let bad_cc = Email::new().from("sender@example.com").provider_option(
            "personalizations",
            json!([{
                "to": [{"email": "good@example.com"}],
                "cc": [{"email": "@example.com"}]
            }]),
        );
        assert!(matches!(
            mailer.prepare_email(bad_cc, None),
            Err(MailError::InvalidAddress(_))
        ));

        let bad_bcc = Email::new().from("sender@example.com").provider_option(
            "personalizations",
            json!([{
                "to": [{"email": "good@example.com"}],
                "bcc": [{"email": "a@b@c.com"}]
            }]),
        );
        assert!(matches!(
            mailer.prepare_email(bad_bcc, None),
            Err(MailError::InvalidAddress(_))
        ));

        let bad_name = Email::new().from("sender@example.com").provider_option(
            "personalizations",
            json!([{
                "to": [{"email": "good@example.com", "name": "Bad\r\nName"}]
            }]),
        );
        assert!(matches!(
            mailer.prepare_email(bad_name, None),
            Err(MailError::BuildError(_))
        ));

        let bad_subject = Email::new().from("sender@example.com").provider_option(
            "personalizations",
            json!([{
                "to": [{"email": "good@example.com"}],
                "subject": "Bad\r\nSubject"
            }]),
        );
        assert!(matches!(
            mailer.prepare_email(bad_subject, None),
            Err(MailError::BuildError(_))
        ));

        let bad_header = Email::new().from("sender@example.com").provider_option(
            "personalizations",
            json!([{
                "to": [{"email": "good@example.com"}],
                "headers": {"X-Bad: Name": "value"}
            }]),
        );
        assert!(matches!(
            mailer.prepare_email(bad_header, None),
            Err(MailError::BuildError(_))
        ));

        let empty_personalizations = Email::new()
            .from("sender@example.com")
            .provider_option("personalizations", json!([]));
        assert!(matches!(
            mailer.prepare_email(empty_personalizations, None),
            Err(MailError::MissingField("to"))
        ));

        let empty_to_in_personalization = Email::new()
            .from("sender@example.com")
            .provider_option("personalizations", json!([{"to": []}]));
        assert!(matches!(
            mailer.prepare_email(empty_to_in_personalization, None),
            Err(MailError::MissingField("to"))
        ));

        // Even if top-level `to` is set, invalid custom personalizations must still be rejected
        let invalid_with_top_level_to = Email::new()
            .from("sender@example.com")
            .to("top@example.com")
            .provider_option("personalizations", json!([{"to": [{"email": "invalid"}]}]));
        assert!(matches!(
            mailer.prepare_email(invalid_with_top_level_to, None),
            Err(MailError::InvalidAddress(_))
        ));
    }

    #[tokio::test]
    async fn build_request_reuses_cached_punycoded_personalizations() {
        let mailer = SendGridMailer::new("SG.test");
        let prepared = mailer
            .prepare_email(personalization_only_email(), None)
            .unwrap();

        assert!(
            prepared
                .provider_state::<Vec<SendGridPersonalization>>()
                .is_some()
        );

        let request = mailer.build_request(&prepared).await.unwrap();
        assert!(matches!(request.personalizations, Cow::Borrowed(_)));
        assert_eq!(request.personalizations.len(), 2);
        assert_eq!(
            request.personalizations[0].subject.as_deref(),
            Some("Custom 1")
        );
        assert_eq!(
            request.personalizations[1].to[0].email,
            "user2@xn--r8jz45g.jp"
        );
    }

    #[tokio::test]
    async fn build_request_validates_personalizations_from_generic_prepared_email() {
        let mailer = SendGridMailer::new("SG.test");
        let generic = PreparedEmail::new(
            Email::new()
                .from("sender@example.com")
                .to("top@example.com")
                .subject("Hello")
                .provider_option(
                    "personalizations",
                    json!([{"to": [{"email": "user@例え.jp"}]}]),
                ),
        )
        .unwrap();

        assert!(
            generic
                .provider_state::<Vec<SendGridPersonalization>>()
                .is_none()
        );

        let request = mailer.build_request(&generic).await.unwrap();
        assert!(matches!(request.personalizations, Cow::Owned(_)));
        assert_eq!(
            request.personalizations[0].to[0].email,
            "user@xn--r8jz45g.jp"
        );
    }

    #[test]
    fn malformed_personalizations_error_never_echoes_raw_pii() {
        let mailer = SendGridMailer::new("SG.test");

        for malformed in [
            json!(null),
            json!([{"to": "secret.victim@example.com"}]),
            json!({"to": "secret.victim@example.com"}),
            json!("secret.victim@example.com"),
            json!([{"to": [{"email": "good@example.com"}], "dynamic_template_data": 42}]),
            json!([{"to": [{"email": "good@example.com"}], "dynamic_template_data": null}]),
            json!([{"to": [{"email": "good@example.com", "name": null}]}]),
            json!([{"to": [{"email": 123}]}]),
            json!([{"to": [{"email": "good@example.com"}], "cc": null}]),
            json!([{"to": [{"email": "good@example.com"}], "custom_args": {"k": 123}}]),
            json!([{"to": [{"email": "good@example.com"}], "substitutions": {"k": false}}]),
            json!([{"to": [{"email": "good@example.com"}], "send_at": "123"}]),
        ] {
            let email = Email::new()
                .from("sender@example.com")
                .provider_option("personalizations", malformed.clone());
            let err = mailer.prepare_email(email, None).unwrap_err();
            assert!(
                matches!(err, MailError::BuildError(_)),
                "expected BuildError for {malformed:?}, got {err:?}"
            );
            let display = err.to_string();
            let debug = format!("{err:?}");
            assert!(
                !display.contains("secret.victim"),
                "Display leaked raw PII: {display}"
            );
            assert!(
                !debug.contains("secret.victim"),
                "Debug leaked raw PII: {debug}"
            );
        }
    }

    #[tokio::test]
    async fn build_request_rejects_malformed_personalizations_from_generic_prepared_email() {
        let mailer = SendGridMailer::new("SG.test");
        for malformed in [
            json!(null),
            json!([{"to": [{"email": "good@example.com"}], "dynamic_template_data": 42}]),
            json!([{"to": [{"email": 123}]}]),
        ] {
            let generic = PreparedEmail::new(
                Email::new()
                    .from("sender@example.com")
                    .to("top@example.com")
                    .subject("Hello")
                    .provider_option("personalizations", malformed.clone()),
            )
            .unwrap();
            let err = mailer.build_request(&generic).await.unwrap_err();
            assert!(
                matches!(err, MailError::BuildError(_)),
                "expected BuildError on direct path for {malformed:?}, got {err:?}"
            );
        }
    }
}
