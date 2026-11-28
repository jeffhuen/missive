//! Mailgun API provider.
//!
//! For reference: [Mailgun API docs](https://documentation.mailgun.com/en/latest/api-sending.html#sending)
//!
//! # Example
//!
//! ```rust,ignore
//! use missive::providers::MailgunMailer;
//!
//! let mailer = MailgunMailer::new("your-api-key", "mg.yourdomain.com");
//! ```
//!
//! ## Configuration
//!
//! * `api_key` - Your Mailgun API key
//! * `domain` - Your sending domain (e.g., "mg.yourdomain.com" or sandbox domain)
//!
//! For EU domains, use `.base_url("https://api.eu.mailgun.net/v3")`.
//!
//! ## Provider Options
//!
//! Mailgun-specific options can be set via `provider_option`:
//!
//! ```rust,ignore
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .subject("Hello")
//!     .provider_option("custom_vars", json!({"user_id": "123"}))
//!     .provider_option("recipient_vars", json!({
//!         "bob@example.com": {"name": "Bob"},
//!         "alice@example.com": {"name": "Alice"}
//!     }))
//!     .provider_option("sending_options", json!({"tracking": "yes", "dkim": "yes"}))
//!     .provider_option("tags", vec!["welcome", "onboarding"])
//!     .provider_option("template_name", "welcome-template")
//!     .provider_option("template_options", json!({"version": "v2", "text": "yes"}));
//! ```
//!
//! ## Provider Options Reference
//!
//! * `custom_vars` (map) - Custom variables sent as `h:X-Mailgun-Variables` header
//! * `recipient_vars` (map) - Per-recipient variables for batch sending
//! * `sending_options` (map) - Mailgun options like `tracking`, `dkim`, `testmode`
//! * `tags` (list[string]) - Tags for analytics (max 3)
//! * `template_name` (string) - Name of stored Mailgun template
//! * `template_options` (map) - Template options like `version`, `text`

use async_trait::async_trait;
use reqwest::{
    multipart::{Form, Part},
    Client,
};
use serde::Deserialize;
use serde_json::Value;

use crate::email::{Email, PreparedEmail};
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

const MAILGUN_BASE_URL: &str = "https://api.mailgun.net/v3";

/// Mailgun API email provider.
#[must_use = "MailgunMailer configuration methods return a modified mailer; chain or assign the returned value"]
pub struct MailgunMailer {
    api_key: String,
    domain: String,
    base_url: String,
    client: super::HttpClient,
}

impl MailgunMailer {
    /// Create a new Mailgun mailer with the given API key and domain.
    pub fn new(api_key: impl Into<String>, domain: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            domain: domain.into(),
            base_url: MAILGUN_BASE_URL.to_string(),
            client: super::default_http_client(),
        }
    }

    /// Create with a custom reqwest client.
    pub fn with_client(
        api_key: impl Into<String>,
        domain: impl Into<String>,
        client: Client,
    ) -> Self {
        Self {
            api_key: api_key.into(),
            domain: domain.into(),
            base_url: MAILGUN_BASE_URL.to_string(),
            client: client.into(),
        }
    }

    /// Set a custom base URL (e.g., for EU: "https://api.eu.mailgun.net/v3").
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }

    fn messages_url(&self) -> Result<String, MailError> {
        let encoded_domain = super::encode_url_path_segment(&self.domain, "Mailgun domain")?;
        Ok(format!(
            "{}/{}/messages",
            self.base_url.trim_end_matches('/'),
            encoded_domain
        ))
    }

    async fn build_form(&self, email: &Email) -> Result<Form, MailError> {
        let from = email.from.as_ref().ok_or(MailError::MissingField("from"))?;

        if email.to.is_empty() {
            return Err(MailError::MissingField("to"));
        }

        let recipients = email.deduplicated_recipients();
        let mut form = Form::new();

        // Required fields
        form = form.text("from", from.formatted_rfc5322_ascii()?);
        form = form.text(
            "to",
            recipients
                .to
                .into_iter()
                .map(|a| a.formatted_rfc5322_ascii())
                .collect::<Result<Vec<_>, _>>()?
                .join(", "),
        );
        form = form.text("subject", email.subject.clone());

        // Optional body content
        if let Some(ref text) = email.text_body {
            form = form.text("text", text.clone());
        }
        if let Some(ref html) = email.html_body {
            form = form.text("html", html.clone());
        }

        // CC/BCC
        if !recipients.cc.is_empty() {
            form = form.text(
                "cc",
                recipients
                    .cc
                    .into_iter()
                    .map(|a| a.formatted_rfc5322_ascii())
                    .collect::<Result<Vec<_>, _>>()?
                    .join(", "),
            );
        }
        if !recipients.bcc.is_empty() {
            form = form.text(
                "bcc",
                recipients
                    .bcc
                    .into_iter()
                    .map(|a| a.formatted_rfc5322_ascii())
                    .collect::<Result<Vec<_>, _>>()?
                    .join(", "),
            );
        }

        // Reply-To (Mailgun uses h:Reply-To header)
        if let Some(reply_to) = email.reply_to.first() {
            form = form.text("h:Reply-To", reply_to.formatted_rfc5322_ascii()?);
        }

        // Custom headers
        for (name, value) in &email.headers {
            form = form.text(format!("h:{}", name), value.clone());
        }

        // Provider options: custom_vars -> h:X-Mailgun-Variables
        if let Some(custom_vars) = super::option_object(email, "custom_vars")? {
            let json_str = serde_json::to_string(custom_vars)?;
            form = form.text("h:X-Mailgun-Variables", json_str);
        }

        // Provider options: recipient_vars -> recipient-variables
        if let Some(recipient_vars) = parse_recipient_vars(email)? {
            let json_str = serde_json::to_string(recipient_vars)?;
            form = form.text("recipient-variables", json_str);
        }

        // Provider options: sending_options -> o:key
        if let Some(obj) = parse_sending_options(email)? {
            for (key, value) in obj {
                let value_str = encode_variable(value)?;
                form = form.text(format!("o:{}", key), value_str);
            }
        }

        // Provider options: tags -> o:tag (can have multiple)
        if let Some(tags) = super::option_string_list(email, "tags")? {
            for tag in tags {
                form = form.text("o:tag", tag);
            }
        }

        // Provider options: template_name -> template
        if let Some(name) = super::option_str(email, "template_name")? {
            form = form.text("template", name.to_string());
        }

        // Provider options: template_options -> t:key
        if let Some(obj) = parse_template_options(email)? {
            for (key, value) in obj {
                let value_str = encode_variable(value)?;
                form = form.text(format!("t:{}", key), value_str);
            }
        }

        // Attachments
        for attachment in &email.attachments {
            let data = attachment.get_data_async().await?;

            let field_name = match attachment.disposition {
                crate::attachment::AttachmentType::Inline => "inline",
                crate::attachment::AttachmentType::Attachment => "attachment",
            };

            let part = Part::bytes(data)
                .file_name(attachment.filename.clone())
                .mime_str(&attachment.content_type)?;

            form = form.part(field_name, part);
        }

        Ok(form)
    }
}

fn is_flat_form_scalar(value: &Value) -> bool {
    matches!(value, Value::String(_) | Value::Bool(_) | Value::Number(_))
}

fn parse_recipient_vars(
    email: &Email,
) -> Result<Option<&serde_json::Map<String, Value>>, MailError> {
    let Some(map) = super::option_object(email, "recipient_vars")? else {
        return Ok(None);
    };
    if !map.values().all(Value::is_object) {
        return Err(super::invalid_provider_option(
            "recipient_vars",
            "JSON object mapping recipients to JSON objects",
        ));
    }
    Ok(Some(map))
}

fn parse_sending_options(
    email: &Email,
) -> Result<Option<&serde_json::Map<String, Value>>, MailError> {
    let Some(map) = super::option_object(email, "sending_options")? else {
        return Ok(None);
    };
    if !map.values().all(is_flat_form_scalar) {
        return Err(super::invalid_provider_option(
            "sending_options",
            "JSON object with string, boolean, or numeric values",
        ));
    }
    Ok(Some(map))
}

fn parse_template_options(
    email: &Email,
) -> Result<Option<&serde_json::Map<String, Value>>, MailError> {
    let Some(map) = super::option_object(email, "template_options")? else {
        return Ok(None);
    };
    for (key, value) in map {
        let valid = match key.as_str() {
            "variables" => value.is_object() || value.is_string(),
            "version" => value.is_string(),
            _ => is_flat_form_scalar(value),
        };
        if !valid {
            return Err(super::invalid_provider_option(
                "template_options",
                "JSON object with valid template option values (string `version`, scalar flags, or object/string `variables`)",
            ));
        }
    }
    Ok(Some(map))
}

fn validate_mailgun_email(email: &Email) -> Result<(), MailError> {
    if email.from.is_none() {
        return Err(MailError::MissingField("from"));
    }
    if email.to.is_empty() {
        return Err(MailError::MissingField("to"));
    }
    let _ = super::option_object(email, "custom_vars")?;
    let _ = parse_recipient_vars(email)?;
    let _ = parse_sending_options(email)?;
    let _ = super::option_string_list(email, "tags")?;
    let _ = super::option_str(email, "template_name")?;
    let _ = parse_template_options(email)?;
    Ok(())
}

fn encode_variable(value: &Value) -> Result<String, MailError> {
    match value {
        Value::String(s) => Ok(s.clone()),
        Value::Bool(b) => Ok(if *b { "yes" } else { "no" }.to_string()),
        _ => Ok(serde_json::to_string(value)?),
    }
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for MailgunMailer {
    fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
        PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
        if emails.is_empty() {
            return Ok(());
        }
        let _ = self.messages_url()?;
        for email in emails {
            validate_mailgun_email(email)?;
        }
        Ok(())
    }

    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let url = self.messages_url()?;
        let form = self.build_form(email).await?;

        let response = self
            .client
            .post(&url)
            .basic_auth("api", Some(&self.api_key))
            .multipart(form)
            .send()
            .await?;

        let status = response.status();

        if status.is_success() {
            let result: MailgunResponse = super::read_bounded_json(response, "mailgun").await?;
            Ok(DeliveryResult::with_response(
                result.id,
                serde_json::json!({
                    "provider": "mailgun",
                    "message": result.message,
                }),
            ))
        } else {
            let bytes = super::read_bounded_bytes(response, "mailgun").await?;
            Err(parse_mailgun_error(&bytes, status.as_u16()))
        }
    }

    fn provider_name(&self) -> &'static str {
        "mailgun"
    }
}

// ============================================================================
// Mailgun API Types
// ============================================================================

fn parse_mailgun_error(bytes: &[u8], status_code: u16) -> MailError {
    if serde_json::from_slice::<serde_json::Map<String, Value>>(bytes).is_ok() {
        MailError::provider_with_status(
            "mailgun",
            format!("request rejected (HTTP {status_code})"),
            status_code,
        )
    } else {
        super::unparseable_json_error("mailgun", status_code)
    }
}

#[derive(Debug, Deserialize)]
struct MailgunResponse {
    id: String,
    message: String,
}
