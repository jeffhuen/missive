//! Explicit environment configuration helpers.

use std::borrow::Cow;
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
use std::env;
use std::fmt;
use std::sync::Arc;
#[cfg(all(
    feature = "smtp",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
use std::time::Duration;

use crate::address::Address;
use crate::client::EmailClient;
use crate::error::MailError;
use crate::mailer::Mailer;
use crate::providers::{self, LoggerVerbosity};

const REDACTED: &str = "[REDACTED]";

#[cfg(any(
    feature = "resend",
    feature = "amazon_ses",
    feature = "mailtrap",
    feature = "mailjet",
    feature = "socketlabs",
    all(
        feature = "mailgun",
        not(all(target_family = "wasm", target_os = "unknown"))
    )
))]
struct RedactedOptional<'a, T>(&'a Option<T>);

#[cfg(any(
    feature = "resend",
    feature = "amazon_ses",
    feature = "mailtrap",
    feature = "mailjet",
    feature = "socketlabs",
    all(
        feature = "mailgun",
        not(all(target_family = "wasm", target_os = "unknown"))
    )
))]
impl<T> fmt::Debug for RedactedOptional<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(_) => f.debug_tuple("Some").field(&REDACTED).finish(),
            None => f.write_str("None"),
        }
    }
}

macro_rules! impl_redacted_debug {
    (
        $name:ident,
        visible: [$($visible:ident),* $(,)?],
        $(opt_secret: [$($opt_secret:ident),* $(,)?],)?
        secret: [$($secret:ident),* $(,)?]
    ) => {
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                let mut debug = f.debug_struct(stringify!($name));
                $(debug.field(stringify!($visible), &self.$visible);)*
                $($(debug.field(stringify!($opt_secret), &RedactedOptional(&self.$opt_secret));)*)?
                $(debug.field(stringify!($secret), &REDACTED);)*
                debug.finish()
            }
        }
    };
}

/// Typed configuration for building a mailer from environment-like input.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum MailerConfig {
    /// SMTP transport configuration.
    #[cfg(all(
        feature = "smtp",
        not(all(target_family = "wasm", target_os = "unknown"))
    ))]
    Smtp(SmtpConfig),
    /// Resend API configuration.
    #[cfg(feature = "resend")]
    Resend(ResendConfig),
    /// Unsent API configuration.
    #[cfg(feature = "unsent")]
    Unsent(ApiKeyConfig),
    /// Postmark API configuration.
    #[cfg(feature = "postmark")]
    Postmark(ApiKeyConfig),
    /// SendGrid API configuration.
    #[cfg(feature = "sendgrid")]
    SendGrid(ApiKeyConfig),
    /// Brevo API configuration.
    #[cfg(feature = "brevo")]
    Brevo(ApiKeyConfig),
    /// Mailgun API configuration.
    #[cfg(all(
        feature = "mailgun",
        not(all(target_family = "wasm", target_os = "unknown"))
    ))]
    Mailgun(MailgunConfig),
    /// Amazon SES API configuration.
    #[cfg(feature = "amazon_ses")]
    AmazonSes(AmazonSesConfig),
    /// Mailtrap API configuration.
    #[cfg(feature = "mailtrap")]
    Mailtrap(MailtrapConfig),
    /// Mailjet API configuration.
    #[cfg(feature = "mailjet")]
    Mailjet(MailjetConfig),
    /// SocketLabs Injection API configuration.
    #[cfg(feature = "socketlabs")]
    SocketLabs(SocketLabsConfig),
    /// Gmail API configuration.
    #[cfg(all(
        feature = "gmail",
        not(all(target_family = "wasm", target_os = "unknown"))
    ))]
    Gmail(ApiKeyConfig),
    /// Proton Mail Bridge SMTP configuration.
    #[cfg(all(
        feature = "protonbridge",
        not(all(target_family = "wasm", target_os = "unknown"))
    ))]
    ProtonBridge(ProtonBridgeConfig),
    /// JMAP submission configuration.
    #[cfg(feature = "jmap")]
    Jmap(JmapConfig),
    /// In-memory local mailer configuration.
    #[cfg(feature = "local")]
    Local,
    /// Tracing logger mailer configuration.
    Logger {
        /// Logging detail level emitted by [`providers::LoggerMailer`].
        verbosity: LoggerVerbosity,
    },
}

impl MailerConfig {
    /// Build mailer configuration from process environment variables.
    ///
    /// If `EMAIL_PROVIDER` is not set, auto-detection checks providers in this
    /// order when their feature is enabled: Resend, SendGrid, Postmark, Unsent,
    /// Brevo, Mailgun, Amazon SES, Mailtrap, Mailjet, SocketLabs, Gmail,
    /// Proton Bridge, JMAP, SMTP, Local.
    pub fn from_env() -> Result<Self, MailError> {
        cfg_select! {
            all(target_family = "wasm", target_os = "unknown") => {
                Err(MailError::UnsupportedFeature(
                    "MailerConfig::from_env() requires process environment variables; use MailerConfig::from_env_with() on wasm32-unknown-unknown".into(),
                ))
            }
            _ => {
                Self::from_env_with(|key| env::var(key).ok())
            }
        }
    }

    /// Build mailer configuration from a testable environment source.
    pub fn from_env_with<F>(mut get: F) -> Result<Self, MailError>
    where
        F: FnMut(&str) -> Option<String>,
    {
        Self::from_env_with_ref(&mut get)
    }

    pub(crate) fn from_env_with_ref<F>(get: &mut F) -> Result<Self, MailError>
    where
        F: FnMut(&str) -> Option<String> + ?Sized,
    {
        let provider = match optional_var(get, "EMAIL_PROVIDER") {
            Some(provider) => Cow::Owned(provider.to_lowercase()),
            None => detect_provider_with(get)
                .ok_or_else(|| {
                    MailError::Configuration(
                        "EMAIL_PROVIDER not set and could not auto-detect. Set EMAIL_PROVIDER or ensure an API key is configured."
                            .into(),
                    )
                })?
                .into(),
        };

        Self::for_provider_from_env(provider.as_ref(), get)
    }

    fn for_provider_from_env<F>(provider: &str, get: &mut F) -> Result<Self, MailError>
    where
        F: FnMut(&str) -> Option<String> + ?Sized,
    {
        let _ = &get;
        match provider {
            #[cfg(all(
                feature = "smtp",
                not(all(target_family = "wasm", target_os = "unknown"))
            ))]
            "smtp" => Ok(Self::Smtp(SmtpConfig::from_env_with_ref(get)?)),
            #[cfg(any(
                not(feature = "smtp"),
                all(feature = "smtp", target_family = "wasm", target_os = "unknown")
            ))]
            "smtp" => Err(feature_disabled("smtp")),

            #[cfg(feature = "resend")]
            "resend" => Ok(Self::Resend(ResendConfig::from_env_with_ref(get)?)),
            #[cfg(not(feature = "resend"))]
            "resend" => Err(feature_disabled("resend")),

            #[cfg(feature = "unsent")]
            "unsent" => Ok(Self::Unsent(ApiKeyConfig::from_env_with_ref(
                get,
                "UNSENT_API_KEY",
            )?)),
            #[cfg(not(feature = "unsent"))]
            "unsent" => Err(feature_disabled("unsent")),

            #[cfg(feature = "postmark")]
            "postmark" => Ok(Self::Postmark(ApiKeyConfig::from_env_with_ref(
                get,
                "POSTMARK_API_KEY",
            )?)),
            #[cfg(not(feature = "postmark"))]
            "postmark" => Err(feature_disabled("postmark")),

            #[cfg(feature = "sendgrid")]
            "sendgrid" => Ok(Self::SendGrid(ApiKeyConfig::from_env_with_ref(
                get,
                "SENDGRID_API_KEY",
            )?)),
            #[cfg(not(feature = "sendgrid"))]
            "sendgrid" => Err(feature_disabled("sendgrid")),

            #[cfg(feature = "brevo")]
            "brevo" => Ok(Self::Brevo(ApiKeyConfig::from_env_with_ref(
                get,
                "BREVO_API_KEY",
            )?)),
            #[cfg(not(feature = "brevo"))]
            "brevo" => Err(feature_disabled("brevo")),

            #[cfg(all(
                feature = "mailgun",
                not(all(target_family = "wasm", target_os = "unknown"))
            ))]
            "mailgun" => Ok(Self::Mailgun(MailgunConfig::from_env_with_ref(get)?)),
            #[cfg(any(
                not(feature = "mailgun"),
                all(feature = "mailgun", target_family = "wasm", target_os = "unknown")
            ))]
            "mailgun" => Err(feature_disabled("mailgun")),

            #[cfg(feature = "amazon_ses")]
            "amazon_ses" => Ok(Self::AmazonSes(AmazonSesConfig::from_env_with_ref(get)?)),
            #[cfg(not(feature = "amazon_ses"))]
            "amazon_ses" => Err(feature_disabled("amazon_ses")),

            #[cfg(feature = "mailtrap")]
            "mailtrap" => Ok(Self::Mailtrap(MailtrapConfig::from_env_with_ref(get)?)),
            #[cfg(not(feature = "mailtrap"))]
            "mailtrap" => Err(feature_disabled("mailtrap")),

            #[cfg(feature = "mailjet")]
            "mailjet" => Ok(Self::Mailjet(MailjetConfig::from_env_with_ref(get)?)),
            #[cfg(not(feature = "mailjet"))]
            "mailjet" => Err(feature_disabled("mailjet")),

            #[cfg(feature = "socketlabs")]
            "socketlabs" => Ok(Self::SocketLabs(SocketLabsConfig::from_env_with_ref(get)?)),
            #[cfg(not(feature = "socketlabs"))]
            "socketlabs" => Err(feature_disabled("socketlabs")),

            #[cfg(all(
                feature = "gmail",
                not(all(target_family = "wasm", target_os = "unknown"))
            ))]
            "gmail" => Ok(Self::Gmail(ApiKeyConfig::from_env_with_ref(
                get,
                "GMAIL_ACCESS_TOKEN",
            )?)),
            #[cfg(any(
                not(feature = "gmail"),
                all(feature = "gmail", target_family = "wasm", target_os = "unknown")
            ))]
            "gmail" => Err(feature_disabled("gmail")),

            #[cfg(all(
                feature = "protonbridge",
                not(all(target_family = "wasm", target_os = "unknown"))
            ))]
            "protonbridge" => Ok(Self::ProtonBridge(ProtonBridgeConfig::from_env_with_ref(
                get,
            )?)),
            #[cfg(any(
                not(feature = "protonbridge"),
                all(
                    feature = "protonbridge",
                    target_family = "wasm",
                    target_os = "unknown"
                )
            ))]
            "protonbridge" => Err(feature_disabled("protonbridge")),

            #[cfg(feature = "jmap")]
            "jmap" => Ok(Self::Jmap(JmapConfig::from_env_with_ref(get)?)),
            #[cfg(not(feature = "jmap"))]
            "jmap" => Err(feature_disabled("jmap")),

            #[cfg(feature = "local")]
            "local" => Ok(Self::Local),
            #[cfg(not(feature = "local"))]
            "local" => Err(feature_disabled("local")),

            "logger" => Ok(Self::Logger {
                verbosity: LoggerVerbosity::Brief,
            }),
            "logger_full" => Ok(Self::Logger {
                verbosity: LoggerVerbosity::Full,
            }),

            _ => Err(MailError::Configuration(format!(
                "Unknown EMAIL_PROVIDER: {provider}. Valid providers are: smtp, resend, unsent, postmark, sendgrid, brevo, mailgun, amazon_ses, mailtrap, mailjet, socketlabs, gmail, protonbridge, jmap, local, logger, logger_full"
            ))),
        }
    }

    /// Name of the provider selected by this config.
    pub fn provider_name(&self) -> &'static str {
        match self {
            #[cfg(all(
                feature = "smtp",
                not(all(target_family = "wasm", target_os = "unknown"))
            ))]
            Self::Smtp(_) => "smtp",
            #[cfg(feature = "resend")]
            Self::Resend(_) => "resend",
            #[cfg(feature = "unsent")]
            Self::Unsent(_) => "unsent",
            #[cfg(feature = "postmark")]
            Self::Postmark(_) => "postmark",
            #[cfg(feature = "sendgrid")]
            Self::SendGrid(_) => "sendgrid",
            #[cfg(feature = "brevo")]
            Self::Brevo(_) => "brevo",
            #[cfg(all(
                feature = "mailgun",
                not(all(target_family = "wasm", target_os = "unknown"))
            ))]
            Self::Mailgun(_) => "mailgun",
            #[cfg(feature = "amazon_ses")]
            Self::AmazonSes(_) => "amazon_ses",
            #[cfg(feature = "mailtrap")]
            Self::Mailtrap(_) => "mailtrap",
            #[cfg(feature = "mailjet")]
            Self::Mailjet(_) => "mailjet",
            #[cfg(feature = "socketlabs")]
            Self::SocketLabs(_) => "socketlabs",
            #[cfg(all(
                feature = "gmail",
                not(all(target_family = "wasm", target_os = "unknown"))
            ))]
            Self::Gmail(_) => "gmail",
            #[cfg(all(
                feature = "protonbridge",
                not(all(target_family = "wasm", target_os = "unknown"))
            ))]
            Self::ProtonBridge(_) => "protonbridge",
            #[cfg(feature = "jmap")]
            Self::Jmap(_) => "jmap",
            #[cfg(feature = "local")]
            Self::Local => "local",
            Self::Logger {
                verbosity: LoggerVerbosity::Brief,
            } => "logger",
            Self::Logger {
                verbosity: LoggerVerbosity::Full,
            } => "logger_full",
        }
    }

    /// Build the configured mailer.
    pub fn into_mailer(self) -> Result<Arc<dyn Mailer>, MailError> {
        match self {
            #[cfg(all(
                feature = "smtp",
                not(all(target_family = "wasm", target_os = "unknown"))
            ))]
            Self::Smtp(config) => Ok(Arc::new(config.into_mailer()?)),
            #[cfg(feature = "resend")]
            Self::Resend(config) => Ok(Arc::new(config.into_mailer())),
            #[cfg(feature = "unsent")]
            Self::Unsent(config) => Ok(Arc::new(providers::UnsentMailer::new(config.api_key))),
            #[cfg(feature = "postmark")]
            Self::Postmark(config) => Ok(Arc::new(providers::PostmarkMailer::new(config.api_key))),
            #[cfg(feature = "sendgrid")]
            Self::SendGrid(config) => Ok(Arc::new(providers::SendGridMailer::new(config.api_key))),
            #[cfg(feature = "brevo")]
            Self::Brevo(config) => Ok(Arc::new(providers::BrevoMailer::new(config.api_key))),
            #[cfg(all(
                feature = "mailgun",
                not(all(target_family = "wasm", target_os = "unknown"))
            ))]
            Self::Mailgun(config) => Ok(Arc::new(config.into_mailer())),
            #[cfg(feature = "amazon_ses")]
            Self::AmazonSes(config) => Ok(Arc::new(config.into_mailer())),
            #[cfg(feature = "mailtrap")]
            Self::Mailtrap(config) => Ok(Arc::new(config.into_mailer())),
            #[cfg(feature = "mailjet")]
            Self::Mailjet(config) => Ok(Arc::new(config.into_mailer())),
            #[cfg(feature = "socketlabs")]
            Self::SocketLabs(config) => Ok(Arc::new(config.into_mailer())),
            #[cfg(all(
                feature = "gmail",
                not(all(target_family = "wasm", target_os = "unknown"))
            ))]
            Self::Gmail(config) => Ok(Arc::new(providers::GmailMailer::new(config.api_key))),
            #[cfg(all(
                feature = "protonbridge",
                not(all(target_family = "wasm", target_os = "unknown"))
            ))]
            Self::ProtonBridge(config) => Ok(Arc::new(config.into_mailer()?)),
            #[cfg(feature = "jmap")]
            Self::Jmap(config) => Ok(Arc::new(config.into_mailer()?)),
            #[cfg(feature = "local")]
            Self::Local => Ok(Arc::new(providers::LocalMailer::new())),
            Self::Logger { verbosity } => Ok(Arc::new(
                providers::LoggerMailer::new().verbosity(verbosity),
            )),
        }
    }
}

/// Configuration for providers that require one API key.
#[derive(Clone)]
pub struct ApiKeyConfig {
    #[cfg_attr(
        not(any(
            feature = "unsent",
            feature = "postmark",
            feature = "sendgrid",
            feature = "brevo",
            all(
                feature = "gmail",
                not(all(target_family = "wasm", target_os = "unknown"))
            )
        )),
        expect(
            dead_code,
            reason = "ApiKeyConfig stores the validated key even when no single-key provider feature is enabled"
        )
    )]
    api_key: String,
}

impl ApiKeyConfig {
    /// Create a validated single-API-key configuration.
    ///
    /// Rejects empty or whitespace-only API keys.
    pub fn new(api_key: impl Into<String>) -> Result<Self, MailError> {
        Self::with_field_name("api_key", api_key)
    }

    fn with_field_name(
        field_name: &'static str,
        api_key: impl Into<String>,
    ) -> Result<Self, MailError> {
        Ok(Self {
            api_key: required_value(field_name, api_key.into())?,
        })
    }

    #[cfg(any(
        feature = "unsent",
        feature = "postmark",
        feature = "sendgrid",
        feature = "brevo",
        all(
            feature = "gmail",
            not(all(target_family = "wasm", target_os = "unknown"))
        )
    ))]
    fn from_env_with_ref<F>(get: &mut F, api_key_name: &'static str) -> Result<Self, MailError>
    where
        F: FnMut(&str) -> Option<String> + ?Sized,
    {
        Self::with_field_name(api_key_name, required_var(get, api_key_name)?)
    }
}

impl_redacted_debug!(ApiKeyConfig, visible: [], secret: [api_key]);

/// Resend provider configuration.
#[cfg(feature = "resend")]
#[derive(Clone)]
pub struct ResendConfig {
    api_key: String,
    base_url: Option<String>,
}

#[cfg(feature = "resend")]
impl ResendConfig {
    /// Create a validated Resend configuration.
    ///
    /// Rejects empty or whitespace-only API keys.
    pub fn new(api_key: impl Into<String>) -> Result<Self, MailError> {
        Ok(Self {
            api_key: required_value("RESEND_API_KEY", api_key.into())?,
            base_url: None,
        })
    }

    /// Override the Resend API base URL.
    #[must_use = "with_base_url returns a modified config; chain or assign the returned value"]
    pub fn with_base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }

    /// Borrow the configured custom base URL, if set.
    pub fn base_url(&self) -> Option<&str> {
        self.base_url.as_deref()
    }

    /// Load Resend configuration from process environment variables.
    pub fn from_env() -> Result<Self, MailError> {
        #[cfg(all(target_family = "wasm", target_os = "unknown"))]
        {
            Err(MailError::UnsupportedFeature(
                "ResendConfig::from_env() requires process environment variables; use ResendConfig::from_env_with() on wasm32-unknown-unknown".into(),
            ))
        }

        #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
        {
            let mut get = |key: &str| env::var(key).ok();
            Self::from_env_with_ref(&mut get)
        }
    }

    /// Load Resend configuration from a testable environment source.
    pub fn from_env_with<F>(mut get: F) -> Result<Self, MailError>
    where
        F: FnMut(&str) -> Option<String>,
    {
        Self::from_env_with_ref(&mut get)
    }

    fn from_env_with_ref<F>(get: &mut F) -> Result<Self, MailError>
    where
        F: FnMut(&str) -> Option<String> + ?Sized,
    {
        Self::new(required_var(get, "RESEND_API_KEY")?)
    }

    fn into_mailer(self) -> providers::ResendMailer {
        let mailer = providers::ResendMailer::new(self.api_key);
        match self.base_url {
            Some(base_url) => mailer.base_url(base_url),
            None => mailer,
        }
    }
}

#[cfg(feature = "resend")]
impl_redacted_debug!(
    ResendConfig,
    visible: [],
    opt_secret: [base_url],
    secret: [api_key]
);

#[cfg(all(
    feature = "smtp",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
const DEFAULT_SMTP_PORT: u16 = 587;

/// SMTP provider configuration.
///
/// Defaults to implicit TLS ([`providers::TlsMode::Tls`]) on port 465 and
/// STARTTLS ([`providers::TlsMode::StartTls`]) on all other ports, with a
/// 30-second network timeout. When authenticating, both `username` and
/// `password` must be non-empty and non-blank.
#[cfg(all(
    feature = "smtp",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
#[derive(Clone)]
pub struct SmtpConfig {
    host: String,
    port: u16,
    username: Option<String>,
    password: Option<String>,
    tls: providers::TlsMode,
    timeout: Option<Duration>,
}

#[cfg(all(
    feature = "smtp",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
impl SmtpConfig {
    /// Create SMTP configuration for the given host and port.
    ///
    /// Rejects empty or whitespace-only hosts. Selects implicit TLS
    /// ([`providers::TlsMode::Tls`]) for port 465 and STARTTLS
    /// ([`providers::TlsMode::StartTls`]) for all other ports, with a
    /// 30-second default timeout.
    pub fn new(host: impl Into<String>, port: u16) -> Result<Self, MailError> {
        Ok(Self {
            host: required_value("SMTP_HOST", host.into())?,
            port,
            username: None,
            password: None,
            tls: providers::TlsMode::default_for_port(port),
            timeout: Some(providers::DEFAULT_SMTP_TIMEOUT),
        })
    }

    /// Set validated SMTP authentication credentials.
    ///
    /// Rejects empty or whitespace-only usernames or passwords.
    pub fn with_credentials(
        mut self,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Result<Self, MailError> {
        let username = username.into();
        let password = password.into();
        validate_smtp_credentials(Some(&username), Some(&password))?;
        self.username = Some(username);
        self.password = Some(password);
        Ok(self)
    }

    /// Set the SMTP TLS mode.
    #[must_use = "with_tls returns a modified config; chain or assign the returned value"]
    pub fn with_tls(mut self, tls: providers::TlsMode) -> Self {
        self.tls = tls;
        self
    }

    /// Set or disable the SMTP network timeout.
    #[must_use = "with_timeout returns a modified config; chain or assign the returned value"]
    pub fn with_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.timeout = timeout;
        self
    }

    /// Borrow the configured SMTP hostname.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Return the configured SMTP port.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Return the configured TLS mode.
    pub fn tls(&self) -> providers::TlsMode {
        self.tls
    }

    /// Return the configured network timeout, or `None` when disabled.
    pub fn timeout(&self) -> Option<Duration> {
        self.timeout
    }

    /// Return `true` when SMTP authentication credentials are configured.
    pub fn has_credentials(&self) -> bool {
        self.username.is_some() && self.password.is_some()
    }

    fn from_env_with_ref<F>(get: &mut F) -> Result<Self, MailError>
    where
        F: FnMut(&str) -> Option<String> + ?Sized,
    {
        let host = required_var(get, "SMTP_HOST")?;
        let port = optional_port(get, "SMTP_PORT", DEFAULT_SMTP_PORT)?;
        let mut config = Self::new(host, port)?;
        let username = get("SMTP_USERNAME");
        let password = get("SMTP_PASSWORD");
        if let Some((username, password)) =
            validate_smtp_credentials(username.as_deref(), password.as_deref())?
        {
            config = config.with_credentials(username, password)?;
        }
        config.tls = optional_smtp_tls(get, "SMTP_TLS", port)?;
        Ok(config)
    }

    fn into_mailer(self) -> Result<providers::SmtpMailer, MailError> {
        let mut builder = providers::SmtpMailer::new(&self.host, self.port).tls(self.tls);
        builder = match self.timeout {
            Some(timeout) => builder.timeout(timeout),
            None => builder.no_timeout(),
        };
        if let (Some(username), Some(password)) = (self.username, self.password) {
            builder = builder.credentials(&username, &password);
        }
        builder.build()
    }
}

#[cfg(all(
    feature = "smtp",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
impl_redacted_debug!(
    SmtpConfig,
    visible: [host, port, username, tls, timeout],
    secret: [password]
);

/// Mailgun provider configuration.
#[cfg(all(
    feature = "mailgun",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
#[derive(Clone)]
pub struct MailgunConfig {
    api_key: String,
    domain: String,
    base_url: Option<String>,
}

#[cfg(all(
    feature = "mailgun",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
impl MailgunConfig {
    /// Create a validated Mailgun configuration.
    ///
    /// Rejects empty or whitespace-only API keys or domains.
    pub fn new(api_key: impl Into<String>, domain: impl Into<String>) -> Result<Self, MailError> {
        Ok(Self {
            api_key: required_value("MAILGUN_API_KEY", api_key.into())?,
            domain: required_value("MAILGUN_DOMAIN", domain.into())?,
            base_url: None,
        })
    }

    /// Override the Mailgun API base URL (for example, for EU domains).
    #[must_use = "with_base_url returns a modified config; chain or assign the returned value"]
    pub fn with_base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }

    /// Borrow the configured Mailgun sending domain.
    pub fn domain(&self) -> &str {
        &self.domain
    }

    /// Borrow the configured custom base URL, if set.
    pub fn base_url(&self) -> Option<&str> {
        self.base_url.as_deref()
    }

    fn from_env_with_ref<F>(get: &mut F) -> Result<Self, MailError>
    where
        F: FnMut(&str) -> Option<String> + ?Sized,
    {
        let mut config = Self::new(
            required_var(get, "MAILGUN_API_KEY")?,
            required_var(get, "MAILGUN_DOMAIN")?,
        )?;
        if let Some(base_url) = optional_var(get, "MAILGUN_BASE_URL") {
            config = config.with_base_url(base_url);
        }
        Ok(config)
    }

    fn into_mailer(self) -> providers::MailgunMailer {
        let mailer = providers::MailgunMailer::new(self.api_key, self.domain);
        match self.base_url {
            Some(base_url) => mailer.base_url(base_url),
            None => mailer,
        }
    }
}

#[cfg(all(
    feature = "mailgun",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
impl_redacted_debug!(
    MailgunConfig,
    visible: [domain],
    opt_secret: [base_url],
    secret: [api_key]
);

/// Amazon SES provider configuration.
#[cfg(feature = "amazon_ses")]
#[derive(Clone)]
pub struct AmazonSesConfig {
    region: String,
    access_key_id: String,
    secret_access_key: String,
    base_url: Option<String>,
}

#[cfg(feature = "amazon_ses")]
impl AmazonSesConfig {
    /// Create a validated Amazon SES configuration.
    ///
    /// Rejects empty or whitespace-only region, access key ID, or secret access key.
    pub fn new(
        region: impl Into<String>,
        access_key_id: impl Into<String>,
        secret_access_key: impl Into<String>,
    ) -> Result<Self, MailError> {
        Ok(Self {
            region: required_value("AWS_REGION", region.into())?,
            access_key_id: required_value("AWS_ACCESS_KEY_ID", access_key_id.into())?,
            secret_access_key: required_value("AWS_SECRET_ACCESS_KEY", secret_access_key.into())?,
            base_url: None,
        })
    }

    /// Override the SES endpoint URL (for example, for testing or VPC endpoints).
    #[must_use = "with_base_url returns a modified config; chain or assign the returned value"]
    pub fn with_base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }

    /// Borrow the configured AWS region.
    pub fn region(&self) -> &str {
        &self.region
    }

    /// Borrow the configured custom endpoint base URL, if set.
    pub fn base_url(&self) -> Option<&str> {
        self.base_url.as_deref()
    }

    fn from_env_with_ref<F>(get: &mut F) -> Result<Self, MailError>
    where
        F: FnMut(&str) -> Option<String> + ?Sized,
    {
        Self::new(
            required_var(get, "AWS_REGION")?,
            required_var(get, "AWS_ACCESS_KEY_ID")?,
            required_var(get, "AWS_SECRET_ACCESS_KEY")?,
        )
    }

    fn into_mailer(self) -> providers::AmazonSesMailer {
        let mailer = providers::AmazonSesMailer::new(
            self.region,
            self.access_key_id,
            self.secret_access_key,
        );
        match self.base_url {
            Some(base_url) => mailer.host(base_url),
            None => mailer,
        }
    }
}

#[cfg(feature = "amazon_ses")]
impl_redacted_debug!(
    AmazonSesConfig,
    visible: [region],
    opt_secret: [base_url],
    secret: [access_key_id, secret_access_key]
);

/// Mailtrap provider configuration.
#[cfg(feature = "mailtrap")]
#[derive(Clone)]
pub struct MailtrapConfig {
    api_key: String,
    sandbox_inbox_id: Option<String>,
    base_url: Option<String>,
}

#[cfg(feature = "mailtrap")]
impl MailtrapConfig {
    /// Create a validated Mailtrap configuration.
    ///
    /// Rejects empty or whitespace-only API keys.
    pub fn new(api_key: impl Into<String>) -> Result<Self, MailError> {
        Ok(Self {
            api_key: required_value("MAILTRAP_API_KEY", api_key.into())?,
            sandbox_inbox_id: None,
            base_url: None,
        })
    }

    /// Configure a Mailtrap sandbox inbox ID.
    #[must_use = "with_sandbox_inbox_id returns a modified config; chain or assign the returned value"]
    pub fn with_sandbox_inbox_id(mut self, inbox_id: impl Into<String>) -> Self {
        self.sandbox_inbox_id = Some(inbox_id.into());
        self
    }

    /// Override the Mailtrap API base URL.
    #[must_use = "with_base_url returns a modified config; chain or assign the returned value"]
    pub fn with_base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }

    /// Borrow the configured sandbox inbox ID, if set.
    pub fn sandbox_inbox_id(&self) -> Option<&str> {
        self.sandbox_inbox_id.as_deref()
    }

    /// Borrow the configured custom base URL, if set.
    pub fn base_url(&self) -> Option<&str> {
        self.base_url.as_deref()
    }

    fn from_env_with_ref<F>(get: &mut F) -> Result<Self, MailError>
    where
        F: FnMut(&str) -> Option<String> + ?Sized,
    {
        let mut config = Self::new(required_var(get, "MAILTRAP_API_KEY")?)?;
        if let Some(inbox_id) = optional_var(get, "MAILTRAP_SANDBOX_INBOX_ID") {
            config = config.with_sandbox_inbox_id(inbox_id);
        }
        Ok(config)
    }

    fn into_mailer(self) -> providers::MailtrapMailer {
        let mut mailer = providers::MailtrapMailer::new(self.api_key);
        if let Some(inbox_id) = self.sandbox_inbox_id {
            mailer = mailer.sandbox_inbox_id(inbox_id);
        }
        if let Some(base_url) = self.base_url {
            mailer = mailer.base_url(base_url);
        }
        mailer
    }
}

#[cfg(feature = "mailtrap")]
impl_redacted_debug!(
    MailtrapConfig,
    visible: [sandbox_inbox_id],
    opt_secret: [base_url],
    secret: [api_key]
);

/// Mailjet provider configuration.
#[cfg(feature = "mailjet")]
#[derive(Clone)]
pub struct MailjetConfig {
    api_key: String,
    secret_key: String,
    base_url: Option<String>,
}

#[cfg(feature = "mailjet")]
impl MailjetConfig {
    /// Create a validated Mailjet configuration.
    ///
    /// Rejects empty or whitespace-only API keys or secret keys.
    pub fn new(
        api_key: impl Into<String>,
        secret_key: impl Into<String>,
    ) -> Result<Self, MailError> {
        Ok(Self {
            api_key: required_value("MAILJET_API_KEY", api_key.into())?,
            secret_key: required_value("MAILJET_SECRET_KEY", secret_key.into())?,
            base_url: None,
        })
    }

    /// Override the Mailjet API base URL.
    #[must_use = "with_base_url returns a modified config; chain or assign the returned value"]
    pub fn with_base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }

    /// Borrow the configured custom base URL, if set.
    pub fn base_url(&self) -> Option<&str> {
        self.base_url.as_deref()
    }

    fn from_env_with_ref<F>(get: &mut F) -> Result<Self, MailError>
    where
        F: FnMut(&str) -> Option<String> + ?Sized,
    {
        Self::new(
            required_var(get, "MAILJET_API_KEY")?,
            required_var(get, "MAILJET_SECRET_KEY")?,
        )
    }

    fn into_mailer(self) -> providers::MailjetMailer {
        let mailer = providers::MailjetMailer::new(self.api_key, self.secret_key);
        match self.base_url {
            Some(base_url) => mailer.base_url(base_url),
            None => mailer,
        }
    }
}

#[cfg(feature = "mailjet")]
impl_redacted_debug!(
    MailjetConfig,
    visible: [],
    opt_secret: [base_url],
    secret: [api_key, secret_key]
);

/// SocketLabs provider configuration.
#[cfg(feature = "socketlabs")]
#[derive(Clone)]
pub struct SocketLabsConfig {
    server_id: String,
    api_key: String,
    base_url: Option<String>,
}

#[cfg(feature = "socketlabs")]
impl SocketLabsConfig {
    /// Create a validated SocketLabs configuration.
    ///
    /// Rejects empty or whitespace-only server IDs or API keys.
    pub fn new(
        server_id: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Result<Self, MailError> {
        Ok(Self {
            server_id: required_value("SOCKETLABS_SERVER_ID", server_id.into())?,
            api_key: required_value("SOCKETLABS_API_KEY", api_key.into())?,
            base_url: None,
        })
    }

    /// Override the SocketLabs API base URL.
    #[must_use = "with_base_url returns a modified config; chain or assign the returned value"]
    pub fn with_base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }

    /// Borrow the configured SocketLabs server ID.
    pub fn server_id(&self) -> &str {
        &self.server_id
    }

    /// Borrow the configured custom base URL, if set.
    pub fn base_url(&self) -> Option<&str> {
        self.base_url.as_deref()
    }

    fn from_env_with_ref<F>(get: &mut F) -> Result<Self, MailError>
    where
        F: FnMut(&str) -> Option<String> + ?Sized,
    {
        Self::new(
            required_var(get, "SOCKETLABS_SERVER_ID")?,
            required_var(get, "SOCKETLABS_API_KEY")?,
        )
    }

    fn into_mailer(self) -> providers::SocketLabsMailer {
        let mailer = providers::SocketLabsMailer::new(self.server_id, self.api_key);
        match self.base_url {
            Some(base_url) => mailer.base_url(base_url),
            None => mailer,
        }
    }
}

#[cfg(feature = "socketlabs")]
impl_redacted_debug!(
    SocketLabsConfig,
    visible: [server_id],
    opt_secret: [base_url],
    secret: [api_key]
);

/// Proton Bridge provider configuration.
#[cfg(all(
    feature = "protonbridge",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
#[derive(Clone)]
pub struct ProtonBridgeConfig {
    username: String,
    password: String,
    host: Option<String>,
    port: Option<u16>,
}

#[cfg(all(
    feature = "protonbridge",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
impl ProtonBridgeConfig {
    /// Create a validated Proton Bridge configuration.
    ///
    /// Rejects empty or whitespace-only usernames or passwords.
    pub fn new(
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Result<Self, MailError> {
        Ok(Self {
            username: required_value("PROTONBRIDGE_USERNAME", username.into())?,
            password: required_value("PROTONBRIDGE_PASSWORD", password.into())?,
            host: None,
            port: None,
        })
    }

    /// Override the Proton Bridge host (default: `127.0.0.1`).
    #[must_use = "with_host returns a modified config; chain or assign the returned value"]
    pub fn with_host(mut self, host: impl Into<String>) -> Self {
        self.host = Some(host.into());
        self
    }

    /// Override the Proton Bridge SMTP port (default: `1025`).
    #[must_use = "with_port returns a modified config; chain or assign the returned value"]
    pub fn with_port(mut self, port: u16) -> Self {
        self.port = Some(port);
        self
    }

    /// Borrow the configured custom Bridge host, if set.
    pub fn host(&self) -> Option<&str> {
        self.host.as_deref()
    }

    /// Return the configured custom Bridge port, if set.
    pub fn port(&self) -> Option<u16> {
        self.port
    }

    fn from_env_with_ref<F>(get: &mut F) -> Result<Self, MailError>
    where
        F: FnMut(&str) -> Option<String> + ?Sized,
    {
        let mut config = Self::new(
            required_var(get, "PROTONBRIDGE_USERNAME")?,
            required_var(get, "PROTONBRIDGE_PASSWORD")?,
        )?;
        if let Some(host) = optional_var(get, "PROTONBRIDGE_HOST") {
            config = config.with_host(host);
        }
        if let Some(port) = optional_var(get, "PROTONBRIDGE_PORT")
            .map(|port| parse_port("PROTONBRIDGE_PORT", &port))
            .transpose()?
        {
            config = config.with_port(port);
        }
        Ok(config)
    }

    fn into_mailer(self) -> Result<providers::ProtonBridgeMailer, MailError> {
        let mut builder = providers::ProtonBridgeMailer::new(&self.username, &self.password);
        if let Some(host) = self.host {
            builder = builder.host(&host);
        }
        if let Some(port) = self.port {
            builder = builder.port(port);
        }
        builder.build()
    }
}

#[cfg(all(
    feature = "protonbridge",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
impl_redacted_debug!(
    ProtonBridgeConfig,
    visible: [username, host, port],
    secret: [password]
);

/// Non-secret authentication mode selected by [`JmapConfig`].
#[cfg(feature = "jmap")]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum JmapAuthKind {
    /// HTTP Basic authentication (username and password).
    Basic,
    /// HTTP Bearer token authentication (OAuth2).
    BearerToken,
}

/// JMAP provider configuration.
#[cfg(feature = "jmap")]
#[derive(Clone)]
pub struct JmapConfig {
    url: String,
    auth: JmapAuthConfig,
}

#[cfg(feature = "jmap")]
impl_redacted_debug!(JmapConfig, visible: [auth], secret: [url]);

#[cfg(feature = "jmap")]
#[derive(Clone)]
enum JmapAuthConfig {
    BearerToken(String),
    Basic { username: String, password: String },
}

#[cfg(feature = "jmap")]
impl fmt::Debug for JmapAuthConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BearerToken(_) => f.debug_tuple("BearerToken").field(&REDACTED).finish(),
            Self::Basic { username, .. } => f
                .debug_struct("Basic")
                .field("username", username)
                .field("password", &REDACTED)
                .finish(),
        }
    }
}

#[cfg(feature = "jmap")]
impl JmapConfig {
    /// Create a validated JMAP configuration using HTTP Basic authentication.
    ///
    /// Rejects empty or whitespace-only URL, username, or password.
    pub fn with_basic_auth(
        url: impl Into<String>,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Result<Self, MailError> {
        Ok(Self {
            url: required_value("JMAP_URL", url.into())?,
            auth: JmapAuthConfig::Basic {
                username: required_value("JMAP_USERNAME", username.into())?,
                password: required_value("JMAP_PASSWORD", password.into())?,
            },
        })
    }

    /// Create a validated JMAP configuration using HTTP Bearer token authentication.
    ///
    /// Rejects empty or whitespace-only URL or bearer token.
    pub fn with_bearer_token(
        url: impl Into<String>,
        token: impl Into<String>,
    ) -> Result<Self, MailError> {
        Ok(Self {
            url: required_value("JMAP_URL", url.into())?,
            auth: JmapAuthConfig::BearerToken(required_value("JMAP_BEARER_TOKEN", token.into())?),
        })
    }

    /// Borrow the configured JMAP server or session URL.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Return the configured authentication kind without exposing credentials.
    pub fn auth_kind(&self) -> JmapAuthKind {
        match &self.auth {
            JmapAuthConfig::Basic { .. } => JmapAuthKind::Basic,
            JmapAuthConfig::BearerToken(_) => JmapAuthKind::BearerToken,
        }
    }

    fn from_env_with_ref<F>(get: &mut F) -> Result<Self, MailError>
    where
        F: FnMut(&str) -> Option<String> + ?Sized,
    {
        let url = required_var(get, "JMAP_URL")?;
        match optional_var(get, "JMAP_BEARER_TOKEN") {
            Some(token) => Self::with_bearer_token(url, token),
            None => Self::with_basic_auth(
                url,
                required_var(get, "JMAP_USERNAME")?,
                required_var(get, "JMAP_PASSWORD")?,
            ),
        }
    }

    fn into_mailer(self) -> Result<providers::JmapMailer, MailError> {
        let builder = providers::JmapMailer::new(&self.url);
        match self.auth {
            JmapAuthConfig::BearerToken(token) => builder.bearer_token(&token).build(),
            JmapAuthConfig::Basic { username, password } => {
                builder.credentials(&username, &password).build()
            }
        }
    }
}

impl EmailClient<Arc<dyn Mailer>> {
    /// Build an explicit client from process environment variables.
    pub fn from_env() -> Result<Self, MailError> {
        #[cfg(all(target_family = "wasm", target_os = "unknown"))]
        {
            Err(MailError::UnsupportedFeature(
                "EmailClient::from_env() requires process environment variables; use EmailClient::from_env_with() on wasm32-unknown-unknown".into(),
            ))
        }

        #[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
        {
            Self::from_env_with(|key| env::var(key).ok())
        }
    }

    /// Build an explicit client from a testable environment source.
    pub fn from_env_with<F>(mut get: F) -> Result<Self, MailError>
    where
        F: FnMut(&str) -> Option<String>,
    {
        let default_from = default_from_with(&mut get);
        let mailer = MailerConfig::from_env_with_ref(&mut get)?.into_mailer()?;
        Ok(EmailClient::new(mailer).with_optional_default_from(default_from))
    }
}

pub(crate) fn default_from_with<F>(get: &mut F) -> Option<Address>
where
    F: FnMut(&str) -> Option<String> + ?Sized,
{
    let email = optional_var(get, "EMAIL_FROM")?;
    let name = optional_var(get, "EMAIL_FROM_NAME");
    Some(match name {
        Some(name) => Address::with_name(name, email),
        None => Address::new(email),
    })
}

fn detect_provider_with<F>(get: &mut F) -> Option<&'static str>
where
    F: FnMut(&str) -> Option<String> + ?Sized,
{
    let _ = &get;
    #[cfg(feature = "resend")]
    if optional_var(get, "RESEND_API_KEY").is_some() {
        return Some("resend");
    }
    #[cfg(feature = "sendgrid")]
    if optional_var(get, "SENDGRID_API_KEY").is_some() {
        return Some("sendgrid");
    }
    #[cfg(feature = "postmark")]
    if optional_var(get, "POSTMARK_API_KEY").is_some() {
        return Some("postmark");
    }
    #[cfg(feature = "unsent")]
    if optional_var(get, "UNSENT_API_KEY").is_some() {
        return Some("unsent");
    }
    #[cfg(feature = "brevo")]
    if optional_var(get, "BREVO_API_KEY").is_some() {
        return Some("brevo");
    }
    #[cfg(all(
        feature = "mailgun",
        not(all(target_family = "wasm", target_os = "unknown"))
    ))]
    if optional_var(get, "MAILGUN_API_KEY").is_some()
        && optional_var(get, "MAILGUN_DOMAIN").is_some()
    {
        return Some("mailgun");
    }
    #[cfg(feature = "amazon_ses")]
    if optional_var(get, "AWS_ACCESS_KEY_ID").is_some()
        && optional_var(get, "AWS_SECRET_ACCESS_KEY").is_some()
        && optional_var(get, "AWS_REGION").is_some()
    {
        return Some("amazon_ses");
    }
    #[cfg(feature = "mailtrap")]
    if optional_var(get, "MAILTRAP_API_KEY").is_some() {
        return Some("mailtrap");
    }
    #[cfg(feature = "mailjet")]
    if optional_var(get, "MAILJET_API_KEY").is_some()
        && optional_var(get, "MAILJET_SECRET_KEY").is_some()
    {
        return Some("mailjet");
    }
    #[cfg(feature = "socketlabs")]
    if optional_var(get, "SOCKETLABS_API_KEY").is_some()
        && optional_var(get, "SOCKETLABS_SERVER_ID").is_some()
    {
        return Some("socketlabs");
    }
    #[cfg(all(
        feature = "gmail",
        not(all(target_family = "wasm", target_os = "unknown"))
    ))]
    if optional_var(get, "GMAIL_ACCESS_TOKEN").is_some() {
        return Some("gmail");
    }
    #[cfg(all(
        feature = "protonbridge",
        not(all(target_family = "wasm", target_os = "unknown"))
    ))]
    if optional_var(get, "PROTONBRIDGE_USERNAME").is_some()
        && optional_var(get, "PROTONBRIDGE_PASSWORD").is_some()
    {
        return Some("protonbridge");
    }
    #[cfg(feature = "jmap")]
    if optional_var(get, "JMAP_URL").is_some()
        && (optional_var(get, "JMAP_BEARER_TOKEN").is_some()
            || (optional_var(get, "JMAP_USERNAME").is_some()
                && optional_var(get, "JMAP_PASSWORD").is_some()))
    {
        return Some("jmap");
    }
    #[cfg(all(
        feature = "smtp",
        not(all(target_family = "wasm", target_os = "unknown"))
    ))]
    if optional_var(get, "SMTP_HOST").is_some() {
        return Some("smtp");
    }
    cfg_select! {
        feature = "local" => Some("local"),
        _ => None,
    }
}

fn optional_var<F>(get: &mut F, name: &str) -> Option<String>
where
    F: FnMut(&str) -> Option<String> + ?Sized,
{
    get(name).filter(|value| !value.trim().is_empty())
}

#[cfg(any(
    feature = "resend",
    feature = "unsent",
    feature = "postmark",
    feature = "sendgrid",
    feature = "brevo",
    feature = "amazon_ses",
    feature = "mailtrap",
    feature = "mailjet",
    feature = "socketlabs",
    feature = "jmap",
    all(
        not(all(target_family = "wasm", target_os = "unknown")),
        any(
            feature = "smtp",
            feature = "mailgun",
            feature = "gmail",
            feature = "protonbridge",
        )
    )
))]
fn required_var<F>(get: &mut F, name: &'static str) -> Result<String, MailError>
where
    F: FnMut(&str) -> Option<String> + ?Sized,
{
    optional_var(get, name).ok_or_else(|| MailError::Configuration(format!("{name} not set")))
}

fn required_value(name: &'static str, value: String) -> Result<String, MailError> {
    if value.trim().is_empty() {
        Err(MailError::Configuration(format!(
            "{name} must not be empty"
        )))
    } else {
        Ok(value)
    }
}

#[cfg(all(
    feature = "smtp",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
fn optional_port<F>(get: &mut F, name: &'static str, default: u16) -> Result<u16, MailError>
where
    F: FnMut(&str) -> Option<String> + ?Sized,
{
    match optional_var(get, name) {
        Some(value) => parse_port(name, &value),
        None => Ok(default),
    }
}

#[cfg(all(
    feature = "smtp",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
fn validate_smtp_credentials<'a>(
    username: Option<&'a str>,
    password: Option<&'a str>,
) -> Result<Option<(&'a str, &'a str)>, MailError> {
    match (username, password) {
        (None, None) => Ok(None),
        (Some(_), None) => Err(MailError::Configuration(
            "SMTP_USERNAME is set without SMTP_PASSWORD; set both SMTP_USERNAME and SMTP_PASSWORD or omit both"
                .into(),
        )),
        (None, Some(_)) => Err(MailError::Configuration(
            "SMTP_PASSWORD is set without SMTP_USERNAME; set both SMTP_USERNAME and SMTP_PASSWORD or omit both"
                .into(),
        )),
        (Some(username), Some(password)) => {
            if username.trim().is_empty() && password.trim().is_empty() {
                Err(MailError::Configuration(
                    "SMTP_USERNAME and SMTP_PASSWORD are empty; set non-empty values for both SMTP_USERNAME and SMTP_PASSWORD or omit both"
                        .into(),
                ))
            } else if username.trim().is_empty() {
                Err(MailError::Configuration(
                    "SMTP_USERNAME is empty while SMTP_PASSWORD is set; set non-empty values for both SMTP_USERNAME and SMTP_PASSWORD or omit both"
                        .into(),
                ))
            } else if password.trim().is_empty() {
                Err(MailError::Configuration(
                    "SMTP_PASSWORD is empty while SMTP_USERNAME is set; set non-empty values for both SMTP_USERNAME and SMTP_PASSWORD or omit both"
                        .into(),
                ))
            } else {
                Ok(Some((username, password)))
            }
        }
    }
}

#[cfg(all(
    feature = "smtp",
    not(all(target_family = "wasm", target_os = "unknown"))
))]
fn optional_smtp_tls<F>(
    get: &mut F,
    name: &'static str,
    port: u16,
) -> Result<providers::TlsMode, MailError>
where
    F: FnMut(&str) -> Option<String> + ?Sized,
{
    match optional_var(get, name).map(|value| value.to_ascii_lowercase()) {
        // Default and `required`/`true` pick the secure TLS mode for the port:
        // implicit TLS on port 465 and STARTTLS on all other ports.
        None => Ok(providers::TlsMode::default_for_port(port)),
        Some(value) if matches!(value.as_str(), "required" | "true") => {
            Ok(providers::TlsMode::default_for_port(port))
        }
        Some(value) if value == "starttls" => Ok(providers::TlsMode::StartTls),
        Some(value) if matches!(value.as_str(), "tls" | "implicit") => Ok(providers::TlsMode::Tls),
        Some(value) if matches!(value.as_str(), "none" | "disabled" | "false") => {
            Ok(providers::TlsMode::None)
        }
        Some(value) if value == "opportunistic" => Err(MailError::Configuration(
            "SMTP_TLS=opportunistic is not supported because it can silently downgrade TLS; use starttls, tls, or none".into(),
        )),
        Some(value) => Err(MailError::Configuration(format!(
            "{name} must be one of starttls, tls, none, required, true, false; got {value}"
        ))),
    }
}

#[cfg(all(
    not(all(target_family = "wasm", target_os = "unknown")),
    any(feature = "smtp", feature = "protonbridge")
))]
fn parse_port(name: &'static str, value: &str) -> Result<u16, MailError> {
    value.parse::<u16>().map_err(|source| {
        MailError::Configuration(format!("{name} must be a valid port: {source}"))
    })
}

#[cfg(not(all(
    not(all(target_family = "wasm", target_os = "unknown")),
    feature = "smtp",
    feature = "resend",
    feature = "unsent",
    feature = "postmark",
    feature = "sendgrid",
    feature = "brevo",
    feature = "mailgun",
    feature = "amazon_ses",
    feature = "mailtrap",
    feature = "mailjet",
    feature = "socketlabs",
    feature = "gmail",
    feature = "protonbridge",
    feature = "jmap",
    feature = "local"
)))]
fn feature_disabled(provider: &'static str) -> MailError {
    MailError::Configuration(format!(
        "EMAIL_PROVIDER={provider} but '{provider}' feature is not enabled. Add `features = [\"{provider}\"]` to Cargo.toml"
    ))
}
