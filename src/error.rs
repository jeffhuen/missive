//! Error types for missive.

use thiserror::Error;

use crate::mailer::DeliveryResult;

/// Errors that can occur when sending emails.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum MailError {
    /// Email provider is not configured.
    #[error("email provider not configured")]
    NotConfigured,

    /// Configuration error (missing env var, invalid value, etc.)
    #[error("configuration error: {0}")]
    Configuration(String),

    /// Missing required field (e.g., from address).
    #[error("missing required field: {0}")]
    MissingField(&'static str),

    /// Invalid email address format.
    #[error("invalid email address: {0}")]
    InvalidAddress(String),

    /// Error reading or processing attachment (generic).
    #[error("attachment error: {0}")]
    AttachmentError(String),

    /// Attachment has no content (neither data nor path provided).
    #[error("attachment has no content: {0}")]
    AttachmentMissingContent(String),

    /// Attachment file not found.
    #[error("attachment file not found: {0}")]
    AttachmentFileNotFound(String),

    /// Failed to read attachment file.
    #[error("failed to read attachment {path}: {source}")]
    #[non_exhaustive]
    AttachmentReadError {
        /// Attachment path that failed to read.
        path: String,
        /// Underlying IO error.
        #[source]
        source: std::io::Error,
    },

    /// Error building the email message.
    #[error("build error: {0}")]
    BuildError(String),

    /// Error sending the email.
    #[error("send error: {0}")]
    SendError(String),

    /// Unsupported feature for this adapter.
    #[error("unsupported feature: {0}")]
    UnsupportedFeature(String),

    /// Provider-specific error with details.
    #[error("provider error ({provider}): {message}")]
    #[non_exhaustive]
    ProviderError {
        /// Provider name.
        provider: &'static str,
        /// Redacted diagnostic message.
        message: String,
        /// Optional HTTP status code.
        status: Option<u16>,
        /// Optional structured provider error code.
        code: Option<String>,
    },

    /// One or more messages in a batch failed to deliver while others may have succeeded.
    #[error("batch delivery failed ({provider}): {failed} of {total} messages failed")]
    #[non_exhaustive]
    BatchFailure {
        /// Provider name.
        provider: &'static str,
        /// Number of messages that failed.
        failed: usize,
        /// Total number of messages in the batch response.
        total: usize,
        /// Per-message outcomes in input batch order.
        results: Vec<Result<DeliveryResult, MailError>>,
    },

    /// HTTP request failed.
    #[cfg(feature = "_http")]
    #[error("HTTP error: {0}")]
    HttpError(#[source] reqwest::Error),

    /// JSON serialization/deserialization error.
    #[error("JSON error: {0}")]
    JsonError(#[from] serde_json::Error),

    /// Template rendering error.
    #[error("template error: {0}")]
    TemplateError(String),

    /// Template rendering failed with a source error.
    #[cfg(feature = "templates")]
    #[error("template error: {0}")]
    TemplateRenderError(#[from] askama::Error),

    /// Email message construction failed with a lettre source error.
    #[cfg(all(
        feature = "smtp",
        not(all(target_family = "wasm", target_os = "unknown"))
    ))]
    #[error("build error: {0}")]
    LettreBuildError(#[from] lettre::error::Error),

    /// SMTP transport failed with a lettre source error.
    #[cfg(all(
        feature = "smtp",
        not(all(target_family = "wasm", target_os = "unknown"))
    ))]
    #[error("send error: {0}")]
    SmtpError(#[from] lettre::transport::smtp::Error),

    /// Lettre address parsing failed.
    #[cfg(all(
        feature = "smtp",
        not(all(target_family = "wasm", target_os = "unknown"))
    ))]
    #[error("invalid email address: {0}")]
    LettreAddressError(#[from] lettre::address::AddressError),

    /// Generic internal error.
    #[error("internal error: {0}")]
    Internal(String),
}

impl MailError {
    /// Create a provider-specific error.
    pub fn provider(provider: &'static str, message: impl Into<String>) -> Self {
        Self::ProviderError {
            provider,
            message: message.into(),
            status: None,
            code: None,
        }
    }

    /// Create a provider error with HTTP status.
    pub fn provider_with_status(
        provider: &'static str,
        message: impl Into<String>,
        status: u16,
    ) -> Self {
        Self::ProviderError {
            provider,
            message: message.into(),
            status: Some(status),
            code: None,
        }
    }

    /// Create a provider error with a structured provider error code and optional HTTP status.
    ///
    /// # Example
    ///
    /// ```
    /// use missive::MailError;
    ///
    /// let err = MailError::provider_with_code(
    ///     "resend",
    ///     "rate_limit_exceeded",
    ///     "[rate_limit_exceeded] request rejected (HTTP 429)",
    ///     Some(429),
    /// );
    /// assert_eq!(err.provider_code(), Some("rate_limit_exceeded"));
    /// assert_eq!(err.provider_status(), Some(429));
    /// ```
    pub fn provider_with_code(
        provider: &'static str,
        code: impl Into<String>,
        message: impl Into<String>,
        status: Option<u16>,
    ) -> Self {
        Self::ProviderError {
            provider,
            message: message.into(),
            status,
            code: Some(code.into()),
        }
    }

    /// Create a batch delivery failure error from per-message outcomes.
    ///
    /// Computes `failed` and `total` from `results`, which should preserve
    /// input batch order so callers can avoid re-sending already delivered
    /// messages.
    pub fn batch_failure(
        provider: &'static str,
        results: Vec<Result<DeliveryResult, MailError>>,
    ) -> Self {
        let total = results.len();
        let failed = results.iter().filter(|result| result.is_err()).count();
        Self::BatchFailure {
            provider,
            failed,
            total,
            results,
        }
    }

    /// Stable classification string for logs, metrics, and retry policies.
    pub fn kind(&self) -> &'static str {
        match self {
            MailError::NotConfigured => "not_configured",
            MailError::Configuration(_) => "configuration",
            MailError::MissingField(_) => "missing_field",
            MailError::InvalidAddress(_) => "invalid_address",
            MailError::AttachmentError(_) => "attachment_error",
            MailError::AttachmentMissingContent(_) => "attachment_missing_content",
            MailError::AttachmentFileNotFound(_) => "attachment_file_not_found",
            MailError::AttachmentReadError { .. } => "attachment_read_error",
            MailError::BuildError(_) => "build_error",
            MailError::SendError(_) => "send_error",
            MailError::UnsupportedFeature(_) => "unsupported_feature",
            MailError::ProviderError { .. } => "provider_error",
            MailError::BatchFailure { .. } => "batch_failure",
            #[cfg(feature = "_http")]
            MailError::HttpError(_) => "http_error",
            MailError::JsonError(_) => "json_error",
            MailError::TemplateError(_) => "template_error",
            #[cfg(feature = "templates")]
            MailError::TemplateRenderError(_) => "template_error",
            #[cfg(all(
                feature = "smtp",
                not(all(target_family = "wasm", target_os = "unknown"))
            ))]
            MailError::LettreBuildError(_) => "build_error",
            #[cfg(all(
                feature = "smtp",
                not(all(target_family = "wasm", target_os = "unknown"))
            ))]
            MailError::SmtpError(_) => "send_error",
            #[cfg(all(
                feature = "smtp",
                not(all(target_family = "wasm", target_os = "unknown"))
            ))]
            MailError::LettreAddressError(_) => "invalid_address",
            MailError::Internal(_) => "internal",
        }
    }

    /// HTTP status reported by a provider error, when available.
    pub fn provider_status(&self) -> Option<u16> {
        match self {
            MailError::ProviderError { status, .. } => *status,
            _ => None,
        }
    }

    /// Structured error code reported by a provider error, when available.
    pub fn provider_code(&self) -> Option<&str> {
        match self {
            MailError::ProviderError { code, .. } => code.as_deref(),
            _ => None,
        }
    }

    /// Per-message outcomes for a batch delivery failure, in input batch order.
    pub fn batch_results(&self) -> Option<&[Result<DeliveryResult, MailError>]> {
        match self {
            MailError::BatchFailure { results, .. } => Some(results.as_slice()),
            _ => None,
        }
    }
}

#[cfg(feature = "_http")]
impl From<reqwest::Error> for MailError {
    fn from(err: reqwest::Error) -> Self {
        Self::HttpError(err.without_url())
    }
}
