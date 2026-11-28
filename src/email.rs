//! Email struct with builder pattern.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::address::{Address, ToAddress, validate_header_component, validate_no_control_chars};
use crate::attachment::Attachment;
use crate::error::MailError;

type ProviderState = Arc<dyn Any + Send + Sync>;

/// An email message.
///
/// Use the builder pattern to construct emails:
///
/// ```
/// use missive::Email;
///
/// let email = Email::new()
///     .from("sender@example.com")
///     .to("recipient@example.com")
///     .subject("Hello!")
///     .text_body("Plain text content")
///     .html_body("<h1>HTML content</h1>");
/// ```
///
/// ## Fields
///
/// - `from`, `to`, `cc`, `bcc` - Addresses
/// - `reply_to` - Reply-to addresses (supports multiple)
/// - `subject`, `text_body`, `html_body` - Content
/// - `attachments` - File attachments
/// - `headers` - Custom email headers
/// - `assigns` - Template variables (for use with templating systems)
/// - `private` - Private storage for libraries/frameworks
/// - `provider_options` - Provider-specific options (tags, templates, etc.)
///
/// ## Custom Header Semantics
///
/// Missive stores custom email headers in `headers` as an ordered
/// `Vec<(String, String)>` (exposed by [`Email::headers`],
/// [`Email::header_value`], and [`Email::header_values`]).
///
/// - [`Email::header`] appends `(name, value)` in deterministic insertion
///   order and preserves repeated header names (such as `Received` or `X-*`
///   headers).
/// - [`Email::replace_header`] removes any existing entries matching `name`
///   ASCII case-insensitively and appends `(name, value)` at the end.
/// - [`PreparedEmail`] validates every `(name, value)` pair, including all
///   duplicates.
/// - Multi-value providers (Postmark, SocketLabs, Mailgun, Amazon SES for
///   repeatable headers, and JMAP via RFC 8621 `header:<name>` /
///   `header:<name>:all` properties preserving per-name value order) emit
///   repeated headers on the wire. Amazon SES rejects duplicate AWS-restricted
///   single-occurrence headers, and JMAP rejects top-level `Content-*` headers,
///   custom headers colliding with emitted structured fields, and duplicate
///   RFC 5322 / RFC 8621 singleton headers with [`MailError::UnsupportedFeature`].
/// - Single-value providers (Resend, SendGrid, Brevo, Mailjet, Mailtrap,
///   SMTP, Proton Bridge, and Gmail) emit unique headers in deterministic
///   insertion order and reject duplicate header names (matched ASCII
///   case-insensitively) with [`MailError::UnsupportedFeature`] before sending.
/// - On `lettre`-backed transports (SMTP, Proton Bridge, Gmail), a custom
///   header that overrides a prebuilt MIME header (`From`, `Subject`, or a
///   structured `Reply-To`) replaces that prebuilt header in place at its
///   generated position (because `lettre`'s `Headers::insert_raw` replaces
///   existing headers in place). Body-managed MIME headers (`Content-Type` and
///   `MIME-Version`) are applied by `lettre` after custom headers and are not
///   covered by this in-place override guarantee. All other unique custom
///   headers and raw `To`/`Cc`/`Bcc` overrides preserve exact insertion order.
///
/// ## Duplicate-Recipient Delivery Semantics
///
/// Missive stores configured top-level recipients in `to`, `cc`, and `bcc`
/// exactly as added (exposed by [`Email::to_addresses`],
/// [`Email::cc_addresses`], [`Email::bcc_addresses`], and
/// [`Email::all_recipients`]).
///
/// When delivering a message using the email's top-level `to`, `cc`, and `bcc`
/// lists, adapters deduplicate those recipients by RFC 5321 mailbox identity so
/// each mailbox receives at most one copy and strict APIs (such as SendGrid) do
/// not reject cross-field duplicates. Provider-specific recipient overrides
/// (such as SendGrid custom `personalizations`) supply their own recipient
/// lists and are not rewritten by this rule:
///
/// - **Mailbox identity:** Two addresses represent the same mailbox when their
///   normalized ASCII mailboxes match — the local part is compared as-is
///   (case-sensitive per RFC 5321) and the domain is converted via
///   [`Address::to_ascii`] and compared ASCII case-insensitively (so
///   `alice@Example.COM` matches `alice@example.com`, and `user@例え.jp`
///   matches `user@xn--r8jz45g.jp`, while `Alice@example.com` and
///   `alice@example.com` remain distinct).
/// - **Field precedence (`To > Cc > Bcc`):** Duplicates within `to` keep their
///   first occurrence; `cc` drops addresses already seen in `to` or earlier in
///   `cc`; `bcc` drops addresses already seen in `to`, `cc`, or earlier in
///   `bcc`.
///
/// Use [`Email::unique_recipients`] to inspect the deduplicated configured
/// top-level `to`, `cc`, and `bcc` recipient list in `To -> Cc -> Bcc` order.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Email {
    /// Sender address
    pub(crate) from: Option<Address>,
    /// Primary recipients
    pub(crate) to: Vec<Address>,
    /// Carbon copy recipients
    pub(crate) cc: Vec<Address>,
    /// Blind carbon copy recipients
    pub(crate) bcc: Vec<Address>,
    /// Reply-to addresses (supports multiple)
    pub(crate) reply_to: Vec<Address>,
    /// Email subject line
    pub(crate) subject: String,
    /// Plain text body
    pub(crate) text_body: Option<String>,
    /// HTML body
    pub(crate) html_body: Option<String>,
    /// File attachments
    pub(crate) attachments: Vec<Attachment>,
    /// Custom email headers in deterministic insertion order
    #[serde(default)]
    pub(crate) headers: Vec<(String, String)>,
    /// Template variables for use with templating systems.
    pub(crate) assigns: HashMap<String, serde_json::Value>,
    /// Private storage for libraries/frameworks (e.g., template paths, metadata).
    pub(crate) private: HashMap<String, serde_json::Value>,
    /// Provider-specific options (e.g., tracking, tags, templates)
    pub(crate) provider_options: HashMap<String, serde_json::Value>,
}

pub(crate) const REDACTED_PROVIDER_OPTION: &str = "[REDACTED]";

pub(crate) fn is_sensitive_provider_option_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "security_token" | "token" | "secret" | "password" | "api_key" | "authorization"
    ) || lower.ends_with("_token")
        || lower.ends_with("_secret")
        || lower.ends_with("_key")
}

struct RedactedProviderOptions<'a>(&'a HashMap<String, serde_json::Value>);

impl std::fmt::Debug for RedactedProviderOptions<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut map = f.debug_map();
        for (key, value) in self.0 {
            if is_sensitive_provider_option_key(key) {
                map.entry(key, &REDACTED_PROVIDER_OPTION);
            } else {
                map.entry(key, value);
            }
        }
        map.finish()
    }
}

fn debug_email_metadata(debug: &mut std::fmt::DebugStruct<'_, '_>, email: &Email) {
    let mut provider_option_keys: Vec<&str> =
        email.provider_options.keys().map(String::as_str).collect();
    provider_option_keys.sort_unstable();

    debug
        .field("has_from", &email.from.is_some())
        .field("to_count", &email.to.len())
        .field("cc_count", &email.cc.len())
        .field("bcc_count", &email.bcc.len())
        .field("reply_to_count", &email.reply_to.len())
        .field("attachment_count", &email.attachments.len())
        .field("header_count", &email.headers.len())
        .field("provider_option_keys", &provider_option_keys)
        .field("has_text_body", &email.text_body.is_some())
        .field("has_html_body", &email.html_body.is_some());
}

impl std::fmt::Debug for Email {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Email")
            .field("from", &self.from)
            .field("to", &self.to)
            .field("cc", &self.cc)
            .field("bcc", &self.bcc)
            .field("reply_to", &self.reply_to)
            .field("subject", &self.subject)
            .field("text_body", &self.text_body)
            .field("html_body", &self.html_body)
            .field("attachments", &self.attachments)
            .field("headers", &self.headers)
            .field("assigns", &self.assigns)
            .field("private", &self.private)
            .field(
                "provider_options",
                &RedactedProviderOptions(&self.provider_options),
            )
            .finish()
    }
}

/// An email that has passed Missive's shared delivery validation.
///
/// Provider implementations receive `PreparedEmail` values so direct provider
/// calls, `EmailClient`, and compatibility facades all pass through Missive's
/// shared or provider-specific validation before adapter serialization runs.
///
/// ## Custom Header Semantics
///
/// `PreparedEmail` validates every `(name, value)` pair in [`Email::headers`],
/// including repeated header names, and preserves their deterministic insertion
/// order. Multi-value providers forward repeated headers in order, while
/// single-value providers reject case-insensitive duplicate header names with
/// [`MailError::UnsupportedFeature`] before performing delivery I/O.
///
/// ## Duplicate-Recipient Delivery Semantics
///
/// `PreparedEmail` preserves the raw configured top-level `to`, `cc`, and `bcc`
/// slices on the underlying [`Email`]. Where a delivery adapter uses those
/// top-level recipient lists, it applies Missive's deterministic RFC 5321
/// deduplication rules (`To > Cc > Bcc` precedence, case-sensitive local part,
/// ASCII-lowercased IDN/Punycode domain); provider-specific recipient overrides
/// (such as SendGrid custom `personalizations`) supply their own recipient
/// lists. Call [`PreparedEmail::unique_recipients`] to inspect the deduplicated
/// top-level `to`, `cc`, and `bcc` recipients in `To -> Cc -> Bcc` order.
#[derive(Clone)]
pub struct PreparedEmail {
    email: Email,
    provider_scope: Option<&'static str>,
    #[cfg_attr(
        not(any(feature = "sendgrid", test)),
        expect(
            dead_code,
            reason = "populated by providers with cached validated state"
        )
    )]
    provider_state: Option<ProviderState>,
    applied_interceptors: Vec<usize>,
}

impl std::fmt::Debug for PreparedEmail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut debug = f.debug_struct("PreparedEmail");
        debug.field("provider_scope", &self.provider_scope);
        debug_email_metadata(&mut debug, &self.email);
        debug.finish_non_exhaustive()
    }
}

/// Opaque preparation context passed through [`Mailer::prepare_with_context`](crate::Mailer::prepare_with_context).
///
/// Carries the raw [`Email`], optional default sender, and crate-internal
/// interceptor tracking state so custom [`Mailer`](crate::Mailer) middleware
/// can forward preparation without exposing or allowing callers to forge
/// interceptor IDs.
#[derive(Clone)]
pub struct PrepareContext {
    email: Email,
    default_from: Option<Address>,
    applied_interceptors: Vec<usize>,
}

impl PrepareContext {
    /// Create a fresh preparation context with no applied interceptors.
    pub fn new(email: Email, default_from: Option<Address>) -> Self {
        Self {
            email,
            default_from,
            applied_interceptors: Vec::new(),
        }
    }

    /// Borrow the email being prepared.
    pub fn email(&self) -> &Email {
        &self.email
    }

    /// Borrow the optional default sender address.
    pub fn default_from(&self) -> Option<&Address> {
        self.default_from.as_ref()
    }

    /// Consume the context and return its `(Email, Option<Address>)` parts.
    ///
    /// Drops any crate-internal interceptor tracking state so tracking state
    /// cannot be transferred to a different message.
    pub fn into_parts(self) -> (Email, Option<Address>) {
        (self.email, self.default_from)
    }

    pub(crate) fn from_prepared(prepared: &PreparedEmail) -> Self {
        Self {
            email: prepared.as_email().clone(),
            default_from: None,
            applied_interceptors: prepared.applied_interceptors().to_vec(),
        }
    }

    pub(crate) fn interceptor_applied(&self, id: usize) -> bool {
        self.applied_interceptors.contains(&id)
    }

    pub(crate) fn map_email_and_mark_applied<F>(
        mut self,
        id: usize,
        f: F,
    ) -> Result<Self, MailError>
    where
        F: FnOnce(Email) -> Result<Email, MailError>,
    {
        self.email = f(self.email)?;
        if !self.applied_interceptors.contains(&id) {
            self.applied_interceptors.push(id);
        }
        Ok(self)
    }

    pub(crate) fn into_inner(self) -> (Email, Option<Address>, Vec<usize>) {
        (self.email, self.default_from, self.applied_interceptors)
    }
}

impl std::fmt::Debug for PrepareContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut debug = f.debug_struct("PrepareContext");
        debug.field("has_default_from", &self.default_from.is_some());
        debug_email_metadata(&mut debug, &self.email);
        debug.finish_non_exhaustive()
    }
}

impl PreparedEmail {
    /// Validate an email and convert it into a prepared message.
    pub fn new(email: Email) -> Result<Self, MailError> {
        Self::with_default_from(email, None)
    }

    /// Apply an optional default sender, then validate the email.
    pub fn with_default_from(
        mut email: Email,
        default_from: Option<Address>,
    ) -> Result<Self, MailError> {
        if email.from.is_none() {
            email.from = default_from;
        }

        validate_email(&email)?;
        Ok(Self {
            email,
            provider_scope: None,
            provider_state: None,
            applied_interceptors: Vec::new(),
        })
    }

    /// Borrow the underlying email.
    pub fn as_email(&self) -> &Email {
        &self.email
    }

    /// Consume the prepared wrapper and return the underlying email.
    pub fn into_inner(self) -> Email {
        self.email
    }

    /// Borrow the sender address.
    pub fn from_address(&self) -> Option<&Address> {
        self.email.from_address()
    }

    /// Borrow primary recipients.
    pub fn to_addresses(&self) -> &[Address] {
        self.email.to_addresses()
    }

    /// Borrow CC recipients.
    pub fn cc_addresses(&self) -> &[Address] {
        self.email.cc_addresses()
    }

    /// Borrow BCC recipients.
    pub fn bcc_addresses(&self) -> &[Address] {
        self.email.bcc_addresses()
    }

    /// Borrow Reply-To addresses.
    pub fn reply_to_addresses(&self) -> &[Address] {
        self.email.reply_to_addresses()
    }

    /// Borrow the subject line.
    pub fn subject_line(&self) -> &str {
        self.email.subject_line()
    }

    /// Borrow the plain-text body.
    pub fn text_body_content(&self) -> Option<&str> {
        self.email.text_body_content()
    }

    /// Borrow the HTML body.
    pub fn html_body_content(&self) -> Option<&str> {
        self.email.html_body_content()
    }

    /// Borrow attachments.
    pub fn attachments(&self) -> &[Attachment] {
        self.email.attachments()
    }

    /// Check if the prepared email has any attachments.
    pub fn has_attachments(&self) -> bool {
        self.email.has_attachments()
    }

    /// Get inline attachments only.
    pub fn inline_attachments(&self) -> Vec<&Attachment> {
        self.email.inline_attachments()
    }

    /// Get regular (non-inline) attachments only.
    pub fn regular_attachments(&self) -> Vec<&Attachment> {
        self.email.regular_attachments()
    }

    /// Borrow custom email headers in deterministic insertion order.
    pub fn headers(&self) -> &[(String, String)] {
        self.email.headers()
    }

    /// Borrow the first custom header value matching `name` ASCII case-insensitively.
    pub fn header_value(&self, name: &str) -> Option<&str> {
        self.email.header_value(name)
    }

    /// Iterate over all custom header values matching `name` ASCII case-insensitively
    /// in insertion order.
    pub fn header_values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.email.header_values(name)
    }

    /// Borrow template assigns.
    pub fn assigns(&self) -> &HashMap<String, serde_json::Value> {
        self.email.assigns()
    }

    /// Borrow private framework metadata.
    pub fn private(&self) -> &HashMap<String, serde_json::Value> {
        self.email.private()
    }

    /// Borrow raw provider-specific options.
    pub fn provider_options(&self) -> &HashMap<String, serde_json::Value> {
        self.email.provider_options()
    }

    /// Get all configured top-level recipients in `to`, `cc`, `bcc` order, including duplicates.
    pub fn all_recipients(&self) -> Vec<&Address> {
        self.email.all_recipients()
    }

    /// Get deduplicated configured top-level `to`, `cc`, and `bcc` recipients
    /// in `To -> Cc -> Bcc` precedence order.
    ///
    /// Delegates to [`Email::unique_recipients`]. Because every address on a
    /// `PreparedEmail` has passed validation, all domain comparisons use
    /// normalized ASCII (Punycode) lowercase domains with RFC 5321
    /// case-sensitive local parts. This reflects the email's top-level
    /// recipient lists and does not inspect provider-specific recipient
    /// overrides (such as SendGrid custom `personalizations`).
    ///
    /// # Examples
    ///
    /// ```
    /// use missive::{Email, PreparedEmail};
    ///
    /// let prepared = PreparedEmail::new(
    ///     Email::new()
    ///         .from("sender@example.com")
    ///         .to("alice@example.com")
    ///         .cc("alice@Example.COM")
    ///         .bcc("bob@example.com"),
    /// )
    /// .unwrap();
    ///
    /// let recipients: Vec<&str> = prepared
    ///     .unique_recipients()
    ///     .into_iter()
    ///     .map(|addr| addr.email())
    ///     .collect();
    /// assert_eq!(recipients, vec!["alice@example.com", "bob@example.com"]);
    /// ```
    pub fn unique_recipients(&self) -> Vec<&Address> {
        self.email.unique_recipients()
    }

    /// Return the owning provider name when this email was prepared with
    /// provider-specific relaxed invariants, or `None` when it passed shared
    /// cross-provider validation.
    pub fn provider_scope(&self) -> Option<&'static str> {
        self.provider_scope
    }

    /// Ensure this prepared email is allowed to be delivered by `provider`.
    ///
    /// Emails prepared with provider-specific relaxed invariants (such as
    /// SendGrid custom personalizations without top-level `to`, or Brevo's
    /// `"TEMPLATE"` sender sentinel) are scoped to that provider and rejected
    /// by all other providers.
    ///
    /// Custom [`Mailer`](crate::Mailer) implementations should call
    /// `email.ensure_provider(self.provider_name())?` at the start of
    /// [`deliver_prepared`](crate::Mailer::deliver_prepared) and any overridden
    /// [`deliver_many_prepared`](crate::Mailer::deliver_many_prepared).
    pub fn ensure_provider(&self, provider: &'static str) -> Result<(), MailError> {
        if let Some(expected) = self.provider_scope
            && expected != provider
        {
            return Err(MailError::BuildError(format!(
                "prepared email is scoped to provider '{expected}' and cannot be delivered by '{provider}'"
            )));
        }
        Ok(())
    }

    /// Ensure every prepared email in a batch is allowed to be delivered by `provider`.
    ///
    /// Custom [`Mailer`](crate::Mailer) implementations that override
    /// [`deliver_many_prepared`](crate::Mailer::deliver_many_prepared) should
    /// call `PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?`
    /// before performing any delivery I/O.
    pub fn ensure_all_for_provider(
        emails: &[Self],
        provider: &'static str,
    ) -> Result<(), MailError> {
        for email in emails {
            email.ensure_provider(provider)?;
        }
        Ok(())
    }

    #[cfg(any(feature = "sendgrid", test))]
    pub(crate) fn with_default_from_allowing_empty_to(
        mut email: Email,
        default_from: Option<Address>,
        provider_scope: &'static str,
    ) -> Result<Self, MailError> {
        if email.from.is_none() {
            email.from = default_from;
        }

        validate_email_fields(&email, true, false)?;
        Ok(Self {
            email,
            provider_scope: Some(provider_scope),
            provider_state: None,
            applied_interceptors: Vec::new(),
        })
    }

    #[cfg(any(feature = "brevo", test))]
    pub(crate) fn with_default_from_allowing_unvalidated_from(
        mut email: Email,
        default_from: Option<Address>,
        provider_scope: &'static str,
    ) -> Result<Self, MailError> {
        if email.from.is_none() {
            email.from = default_from;
        }

        validate_email_fields(&email, false, true)?;
        Ok(Self {
            email,
            provider_scope: Some(provider_scope),
            provider_state: None,
            applied_interceptors: Vec::new(),
        })
    }

    #[cfg(any(feature = "sendgrid", test))]
    pub(crate) fn set_provider_state(&mut self, state: ProviderState) {
        self.provider_state = Some(state);
    }

    #[cfg(any(feature = "sendgrid", test))]
    pub(crate) fn provider_state<T: Any + Send + Sync + 'static>(&self) -> Option<&T> {
        self.provider_state
            .as_deref()
            .and_then(|state| state.downcast_ref::<T>())
    }

    pub(crate) fn interceptor_applied(&self, id: usize) -> bool {
        self.applied_interceptors.contains(&id)
    }

    pub(crate) fn applied_interceptors(&self) -> &[usize] {
        &self.applied_interceptors
    }

    pub(crate) fn mark_interceptor_applied(&mut self, id: usize) {
        if !self.interceptor_applied(id) {
            self.applied_interceptors.push(id);
        }
    }

    pub(crate) fn extend_applied_interceptors(&mut self, ids: &[usize]) {
        for &id in ids {
            self.mark_interceptor_applied(id);
        }
    }
}

impl Serialize for PreparedEmail {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        if let Some(provider) = self.provider_scope {
            return Err(serde::ser::Error::custom(format!(
                "cannot serialize a PreparedEmail scoped to provider '{provider}'; serialize Email and prepare it again for that provider"
            )));
        }

        #[derive(Serialize)]
        #[serde(rename = "PreparedEmail")]
        struct RawPreparedEmail<'a> {
            email: &'a Email,
        }

        RawPreparedEmail { email: &self.email }.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PreparedEmail {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(rename = "PreparedEmail")]
        struct RawPreparedEmail {
            email: Email,
        }

        let raw = RawPreparedEmail::deserialize(deserializer)?;
        Self::new(raw.email).map_err(serde::de::Error::custom)
    }
}

impl TryFrom<Email> for PreparedEmail {
    type Error = MailError;

    fn try_from(email: Email) -> Result<Self, Self::Error> {
        Self::new(email)
    }
}

impl Email {
    /// Create a new empty email.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the sender address.
    ///
    /// Accepts anything that implements `ToAddress`:
    /// - `"email@example.com"` - just email
    /// - `("Name", "email@example.com")` - name and email
    /// - Custom types that implement `ToAddress`
    #[must_use = "from returns a modified email; chain or assign the returned value"]
    pub fn from(mut self, addr: impl ToAddress) -> Self {
        self.from = Some(addr.to_address());
        self
    }

    /// Add a recipient.
    ///
    /// Can be called multiple times to add multiple recipients.
    /// Accepts anything that implements `ToAddress`.
    #[must_use = "to returns a modified email; chain or assign the returned value"]
    pub fn to(mut self, addr: impl ToAddress) -> Self {
        self.to.push(addr.to_address());
        self
    }

    /// Replace all recipients.
    #[must_use = "put_to returns a modified email; chain or assign the returned value"]
    pub fn put_to(mut self, addrs: Vec<Address>) -> Self {
        self.to = addrs;
        self
    }

    /// Add a CC recipient.
    /// Accepts anything that implements `ToAddress`.
    #[must_use = "cc returns a modified email; chain or assign the returned value"]
    pub fn cc(mut self, addr: impl ToAddress) -> Self {
        self.cc.push(addr.to_address());
        self
    }

    /// Replace all CC recipients.
    #[must_use = "put_cc returns a modified email; chain or assign the returned value"]
    pub fn put_cc(mut self, addrs: Vec<Address>) -> Self {
        self.cc = addrs;
        self
    }

    /// Add a BCC recipient.
    /// Accepts anything that implements `ToAddress`.
    #[must_use = "bcc returns a modified email; chain or assign the returned value"]
    pub fn bcc(mut self, addr: impl ToAddress) -> Self {
        self.bcc.push(addr.to_address());
        self
    }

    /// Replace all BCC recipients.
    #[must_use = "put_bcc returns a modified email; chain or assign the returned value"]
    pub fn put_bcc(mut self, addrs: Vec<Address>) -> Self {
        self.bcc = addrs;
        self
    }

    /// Add a reply-to address.
    ///
    /// Can be called multiple times to add multiple reply-to addresses.
    /// Accepts anything that implements `ToAddress`.
    #[must_use = "reply_to returns a modified email; chain or assign the returned value"]
    pub fn reply_to(mut self, addr: impl ToAddress) -> Self {
        self.reply_to.push(addr.to_address());
        self
    }

    /// Replace all reply-to addresses.
    #[must_use = "put_reply_to returns a modified email; chain or assign the returned value"]
    pub fn put_reply_to(mut self, addrs: Vec<Address>) -> Self {
        self.reply_to = addrs;
        self
    }

    /// Set the subject line.
    #[must_use = "subject returns a modified email; chain or assign the returned value"]
    pub fn subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = subject.into();
        self
    }

    /// Set the plain text body.
    #[must_use = "text_body returns a modified email; chain or assign the returned value"]
    pub fn text_body(mut self, body: impl Into<String>) -> Self {
        self.text_body = Some(body.into());
        self
    }

    /// Set the HTML body.
    #[must_use = "html_body returns a modified email; chain or assign the returned value"]
    pub fn html_body(mut self, body: impl Into<String>) -> Self {
        self.html_body = Some(body.into());
        self
    }

    /// Add an attachment.
    #[must_use = "attachment returns a modified email; chain or assign the returned value"]
    pub fn attachment(mut self, attachment: Attachment) -> Self {
        self.attachments.push(attachment);
        self
    }

    /// Append a custom header in insertion order.
    ///
    /// Calling this method multiple times with the same header name preserves
    /// all values in insertion order (for example, repeated `Received` or
    /// `X-*` headers). Use [`Email::replace_header`] when you want to replace
    /// existing values for a header name.
    ///
    /// Multi-value providers (Postmark, SocketLabs, Mailgun, Amazon SES for
    /// repeatable headers, and JMAP via `header:<name>:all` preserving per-name
    /// value order) emit repeated headers. Single-value providers (Resend,
    /// SendGrid, Brevo, Mailjet, Mailtrap, SMTP, Proton Bridge, Gmail) reject
    /// ASCII case-insensitive duplicate header names with
    /// [`MailError::UnsupportedFeature`]. Amazon SES and JMAP also reject
    /// duplicate single-occurrence headers with
    /// [`MailError::UnsupportedFeature`]. On `lettre`-backed transports (SMTP,
    /// Proton Bridge, Gmail), custom headers that override a prebuilt MIME
    /// header (`From`, `Subject`, or a structured `Reply-To`) replace that
    /// prebuilt header in place at its generated position (body-managed
    /// `Content-Type` and `MIME-Version` are applied by `lettre` after custom
    /// headers and are excluded from this guarantee), while all other unique
    /// custom headers and raw `To`/`Cc`/`Bcc` overrides preserve exact
    /// insertion order.
    ///
    /// # Examples
    ///
    /// ```
    /// use missive::Email;
    ///
    /// let email = Email::new()
    ///     .header("X-Tag", "first")
    ///     .header("X-Tag", "second");
    ///
    /// let values: Vec<&str> = email.header_values("x-tag").collect();
    /// assert_eq!(values, vec!["first", "second"]);
    /// ```
    #[must_use = "header returns a modified email; chain or assign the returned value"]
    pub fn header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// Replace all custom headers matching `name` (ASCII case-insensitively)
    /// and append `(name, value)` at the end.
    ///
    /// Existing headers with other names keep their relative insertion order.
    ///
    /// # Examples
    ///
    /// ```
    /// use missive::Email;
    ///
    /// let email = Email::new()
    ///     .header("X-Tag", "old-1")
    ///     .header("X-Other", "keep")
    ///     .header("x-tag", "old-2")
    ///     .replace_header("X-Tag", "new");
    ///
    /// assert_eq!(
    ///     email.headers(),
    ///     &[
    ///         ("X-Other".to_string(), "keep".to_string()),
    ///         ("X-Tag".to_string(), "new".to_string()),
    ///     ]
    /// );
    /// ```
    #[must_use = "replace_header returns a modified email; chain or assign the returned value"]
    pub fn replace_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        let name = name.into();
        self.headers
            .retain(|(existing, _)| !existing.eq_ignore_ascii_case(&name));
        self.headers.push((name, value.into()));
        self
    }

    /// Set a raw provider-specific option.
    ///
    /// Prefer provider-specific typed extension traits such as
    /// `ResendEmailExt` where available. This method is an advanced escape
    /// hatch for custom providers or provider features that do not have typed
    /// helpers yet.
    ///
    /// # Example
    ///
    /// ```rust
    /// use missive::Email;
    ///
    /// let email = Email::new()
    ///     .provider_option("template_id", "welcome-email")
    ///     .provider_option("tags", vec!["signup", "welcome"]);
    /// assert_eq!(
    ///     email.provider_options().get("template_id").and_then(|v| v.as_str()),
    ///     Some("welcome-email")
    /// );
    /// ```
    #[must_use = "provider_option returns a modified email; chain or assign the returned value"]
    pub fn provider_option(
        mut self,
        key: impl Into<String>,
        value: impl Into<serde_json::Value>,
    ) -> Self {
        self.provider_options.insert(key.into(), value.into());
        self
    }

    /// Store a template variable for use with templating systems.
    ///
    /// # Example
    ///
    /// ```rust
    /// use missive::Email;
    ///
    /// let email = Email::new()
    ///     .assign("username", "alice")
    ///     .assign("action_url", "https://example.com/verify");
    /// assert_eq!(
    ///     email.assigns().get("username").and_then(|v| v.as_str()),
    ///     Some("alice")
    /// );
    /// ```
    #[must_use = "assign returns a modified email; chain or assign the returned value"]
    pub fn assign(mut self, key: impl Into<String>, value: impl Into<serde_json::Value>) -> Self {
        self.assigns.insert(key.into(), value.into());
        self
    }

    /// Store a private value for frameworks/libraries.
    ///
    /// Reserved for framework use (e.g., template paths, metadata).
    ///
    /// # Example
    ///
    /// ```rust
    /// use missive::Email;
    ///
    /// let email = Email::new()
    ///     .put_private("template_path", "emails/welcome.html")
    ///     .put_private("sent_at", jiff::Timestamp::now().to_string());
    /// assert_eq!(
    ///     email.private().get("template_path").and_then(|v| v.as_str()),
    ///     Some("emails/welcome.html")
    /// );
    /// ```
    #[must_use = "put_private returns a modified email; chain or assign the returned value"]
    pub fn put_private(
        mut self,
        key: impl Into<String>,
        value: impl Into<serde_json::Value>,
    ) -> Self {
        self.private.insert(key.into(), value.into());
        self
    }

    /// Borrow the sender address.
    pub fn from_address(&self) -> Option<&Address> {
        self.from.as_ref()
    }

    /// Borrow primary recipients.
    pub fn to_addresses(&self) -> &[Address] {
        &self.to
    }

    /// Borrow CC recipients.
    pub fn cc_addresses(&self) -> &[Address] {
        &self.cc
    }

    /// Borrow BCC recipients.
    pub fn bcc_addresses(&self) -> &[Address] {
        &self.bcc
    }

    /// Borrow Reply-To addresses.
    pub fn reply_to_addresses(&self) -> &[Address] {
        &self.reply_to
    }

    /// Borrow the subject line.
    pub fn subject_line(&self) -> &str {
        &self.subject
    }

    /// Borrow the plain-text body.
    pub fn text_body_content(&self) -> Option<&str> {
        self.text_body.as_deref()
    }

    /// Borrow the HTML body.
    pub fn html_body_content(&self) -> Option<&str> {
        self.html_body.as_deref()
    }

    /// Borrow attachments.
    pub fn attachments(&self) -> &[Attachment] {
        &self.attachments
    }

    /// Borrow custom email headers in deterministic insertion order.
    pub fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    /// Borrow the first custom header value matching `name` ASCII case-insensitively.
    ///
    /// Returns `None` if no matching header is present. When multiple headers
    /// share the same name, this returns the first value in insertion order;
    /// use [`Email::header_values`] to inspect every matching value.
    ///
    /// # Examples
    ///
    /// ```
    /// use missive::Email;
    ///
    /// let email = Email::new()
    ///     .header("X-Trace", "first")
    ///     .header("x-trace", "second");
    ///
    /// assert_eq!(email.header_value("X-TRACE"), Some("first"));
    /// assert_eq!(email.header_value("X-Missing"), None);
    /// ```
    pub fn header_value(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(existing, _)| existing.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Iterate over all custom header values matching `name` ASCII case-insensitively
    /// in insertion order.
    ///
    /// # Examples
    ///
    /// ```
    /// use missive::Email;
    ///
    /// let email = Email::new()
    ///     .header("X-Tag", "alpha")
    ///     .header("X-Other", "ignored")
    ///     .header("x-tag", "beta");
    ///
    /// let tags: Vec<&str> = email.header_values("X-Tag").collect();
    /// assert_eq!(tags, vec!["alpha", "beta"]);
    /// ```
    pub fn header_values<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.headers
            .iter()
            .filter(move |(existing, _)| existing.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Borrow template assigns.
    pub fn assigns(&self) -> &HashMap<String, serde_json::Value> {
        &self.assigns
    }

    /// Borrow private framework metadata.
    pub fn private(&self) -> &HashMap<String, serde_json::Value> {
        &self.private
    }

    /// Borrow raw provider-specific options.
    pub fn provider_options(&self) -> &HashMap<String, serde_json::Value> {
        &self.provider_options
    }

    /// Check if the email passes Missive's shared delivery validation.
    pub fn is_valid(&self) -> bool {
        validate_email(self).is_ok()
    }

    /// Get all configured top-level recipients in `to`, `cc`, `bcc` order, including duplicates.
    ///
    /// This returns every top-level recipient exactly as added to the email
    /// without deduplication. For the deduplicated top-level recipient list
    /// (with `To > Cc > Bcc` precedence and RFC 5321 mailbox matching), use
    /// [`Email::unique_recipients`].
    pub fn all_recipients(&self) -> Vec<&Address> {
        self.to
            .iter()
            .chain(self.cc.iter())
            .chain(self.bcc.iter())
            .collect()
    }

    /// Get deduplicated configured top-level `to`, `cc`, and `bcc` recipients
    /// in `To -> Cc -> Bcc` precedence order.
    ///
    /// Two addresses are treated as the same mailbox when their normalized
    /// ASCII mailboxes match: the local part is compared as-is (case-sensitive
    /// per RFC 5321), and the domain is converted via [`Address::to_ascii`] and
    /// compared ASCII case-insensitively (for example, `alice@Example.COM`
    /// matches `alice@example.com`, and `user@例え.jp` matches
    /// `user@xn--r8jz45g.jp`, while `Alice@example.com` and `alice@example.com`
    /// remain distinct).
    ///
    /// Precedence is `To > Cc > Bcc`, keeping the first occurrence of each
    /// mailbox and preserving relative order within each field. Delivery
    /// adapters apply this deduplication rule wherever they use top-level
    /// `to`, `cc`, and `bcc` lists; provider-specific recipient overrides
    /// (such as SendGrid custom `personalizations`) supply their own recipient
    /// lists.
    ///
    /// # Examples
    ///
    /// ```
    /// use missive::Email;
    ///
    /// let email = Email::new()
    ///     .to("alice@example.com")
    ///     .to("Alice@example.com")
    ///     .cc("alice@Example.COM")
    ///     .cc("user@例え.jp")
    ///     .bcc("user@xn--r8jz45g.jp");
    ///
    /// let recipients: Vec<&str> = email
    ///     .unique_recipients()
    ///     .into_iter()
    ///     .map(|addr| addr.email())
    ///     .collect();
    /// assert_eq!(
    ///     recipients,
    ///     vec!["alice@example.com", "Alice@example.com", "user@例え.jp"]
    /// );
    /// ```
    pub fn unique_recipients(&self) -> Vec<&Address> {
        self.deduplicated_recipients().into_all()
    }

    /// Partition recipients into deduplicated `to`, `cc`, and `bcc` lists with
    /// `To > Cc > Bcc` precedence.
    pub(crate) fn deduplicated_recipients(&self) -> UniqueRecipients<'_> {
        let total = self.to.len() + self.cc.len() + self.bcc.len();
        let mut seen = HashSet::with_capacity(total);
        let mut to = Vec::with_capacity(self.to.len());
        let mut cc = Vec::with_capacity(self.cc.len());
        let mut bcc = Vec::with_capacity(self.bcc.len());

        for addr in &self.to {
            if seen.insert(addr.normalized_mailbox_key()) {
                to.push(addr);
            }
        }
        for addr in &self.cc {
            if seen.insert(addr.normalized_mailbox_key()) {
                cc.push(addr);
            }
        }
        for addr in &self.bcc {
            if seen.insert(addr.normalized_mailbox_key()) {
                bcc.push(addr);
            }
        }

        UniqueRecipients { to, cc, bcc }
    }

    /// Check if the email has any attachments.
    pub fn has_attachments(&self) -> bool {
        !self.attachments.is_empty()
    }

    /// Get inline attachments only.
    pub fn inline_attachments(&self) -> Vec<&Attachment> {
        self.attachments.iter().filter(|a| a.is_inline()).collect()
    }

    /// Get regular (non-inline) attachments only.
    pub fn regular_attachments(&self) -> Vec<&Attachment> {
        self.attachments.iter().filter(|a| !a.is_inline()).collect()
    }
}

/// Deduplicated recipient lists partitioned with `To > Cc > Bcc` precedence.
#[derive(Clone, Debug)]
pub(crate) struct UniqueRecipients<'a> {
    pub(crate) to: Vec<&'a Address>,
    pub(crate) cc: Vec<&'a Address>,
    pub(crate) bcc: Vec<&'a Address>,
}

impl<'a> UniqueRecipients<'a> {
    fn into_all(self) -> Vec<&'a Address> {
        let mut all = self.to;
        all.reserve(self.cc.len() + self.bcc.len());
        all.extend(self.cc);
        all.extend(self.bcc);
        all
    }
}

pub(crate) fn validate_email(email: &Email) -> Result<(), MailError> {
    validate_email_fields(email, true, true)
}

fn validate_email_fields(
    email: &Email,
    validate_from_address: bool,
    require_to: bool,
) -> Result<(), MailError> {
    let Some(from) = email.from.as_ref() else {
        return Err(MailError::MissingField("from"));
    };

    if require_to && email.to.is_empty() {
        return Err(MailError::MissingField("to"));
    }

    if validate_from_address {
        from.validate()?;
    } else if let Some(name) = from.display_name() {
        validate_header_component("display name", name)?;
    }
    for addr in &email.to {
        addr.validate()?;
    }
    for addr in &email.cc {
        addr.validate()?;
    }
    for addr in &email.bcc {
        addr.validate()?;
    }
    for addr in &email.reply_to {
        addr.validate()?;
    }

    validate_header_component("subject", &email.subject)?;

    for (name, value) in &email.headers {
        validate_header_name(name)?;
        validate_header_component("header value", value)?;
    }

    for attachment in &email.attachments {
        validate_no_control_chars("attachment filename", &attachment.filename)?;
        validate_no_control_chars("attachment content type", &attachment.content_type)?;
        if let Some(content_id) = &attachment.content_id {
            validate_no_control_chars("attachment content ID", content_id)?;
        }
        for (name, value) in &attachment.headers {
            validate_header_name(name)?;
            validate_header_component("attachment header value", value)?;
        }
    }

    Ok(())
}

pub(crate) fn validate_header_name(name: &str) -> Result<(), MailError> {
    if name.is_empty() || !name.bytes().all(|b| matches!(b, b'!'..=b'~') && b != b':') {
        return Err(MailError::BuildError(
            "header name must be a non-empty ASCII RFC 5322 field name".into(),
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_builder() {
        let email = Email::new()
            .from("sender@example.com")
            .to("recipient@example.com")
            .subject("Test")
            .text_body("Hello");

        assert_eq!(email.from.unwrap().email, "sender@example.com");
        assert_eq!(email.to.len(), 1);
        assert_eq!(email.to[0].email, "recipient@example.com");
        assert_eq!(email.subject, "Test");
        assert_eq!(email.text_body, Some("Hello".to_string()));
    }

    #[test]
    fn test_multiple_recipients() {
        let email = Email::new()
            .to("one@example.com")
            .to("two@example.com")
            .cc("cc@example.com")
            .bcc("bcc@example.com");

        assert_eq!(email.to.len(), 2);
        assert_eq!(email.cc.len(), 1);
        assert_eq!(email.bcc.len(), 1);
        assert_eq!(email.all_recipients().len(), 4);
    }

    #[test]
    fn test_with_name() {
        let email = Email::new().from(("Alice", "alice@example.com"));

        let from = email.from.unwrap();
        assert_eq!(from.email, "alice@example.com");
        assert_eq!(from.name, Some("Alice".to_string()));
    }

    #[test]
    fn test_is_valid() {
        let invalid = Email::new().to("recipient@example.com");
        assert!(!invalid.is_valid());

        let valid = Email::new()
            .from("sender@example.com")
            .to("recipient@example.com");
        assert!(valid.is_valid());
    }

    #[test]
    fn test_headers() {
        let email = Email::new()
            .header("X-Custom", "value")
            .header("X-Priority", "1")
            .header("x-custom", "second");

        assert_eq!(
            email.headers(),
            &[
                ("X-Custom".to_string(), "value".to_string()),
                ("X-Priority".to_string(), "1".to_string()),
                ("x-custom".to_string(), "second".to_string()),
            ]
        );
        assert_eq!(email.header_value("x-custom"), Some("value"));
        assert_eq!(email.header_value("X-Priority"), Some("1"));
        assert_eq!(email.header_value("X-Missing"), None);
        assert_eq!(
            email.header_values("X-CUSTOM").collect::<Vec<_>>(),
            vec!["value", "second"]
        );

        let replaced = email.replace_header("X-Custom", "replaced");
        assert_eq!(
            replaced.headers(),
            &[
                ("X-Priority".to_string(), "1".to_string()),
                ("X-Custom".to_string(), "replaced".to_string()),
            ]
        );
    }

    #[test]
    fn test_headers_serde_default_and_duplicate_validation() {
        let without_headers = serde_json::json!({
            "from": null,
            "to": [],
            "cc": [],
            "bcc": [],
            "reply_to": [],
            "subject": "No headers key",
            "text_body": null,
            "html_body": null,
            "attachments": [],
            "assigns": {},
            "private": {},
            "provider_options": {}
        });
        let deserialized: Email = serde_json::from_value(without_headers).unwrap();
        assert!(deserialized.headers().is_empty());

        // Every duplicate header entry is validated, even when a later entry is valid.
        let bad_first = base_valid_email()
            .header("X-Dup", "bad\r\nBcc: evil@example.com")
            .header("X-Dup", "good");
        assert!(matches!(
            PreparedEmail::new(bad_first),
            Err(MailError::BuildError(msg)) if msg.contains("header value")
        ));

        let bad_second = base_valid_email()
            .header("X-Dup", "good")
            .header("X-Dup", "bad\r\nBcc: evil@example.com");
        assert!(matches!(
            PreparedEmail::new(bad_second),
            Err(MailError::BuildError(msg)) if msg.contains("header value")
        ));
    }

    #[test]
    fn test_provider_options() {
        let email = Email::new().provider_option("template_id", "welcome-email");

        assert_eq!(
            email.provider_options.get("template_id"),
            Some(&serde_json::json!("welcome-email"))
        );
    }

    #[test]
    fn test_to_address_trait() {
        struct User {
            name: String,
            email: String,
        }

        impl ToAddress for User {
            fn to_address(&self) -> Address {
                Address::with_name(&self.name, &self.email)
            }
        }

        let user = User {
            name: "Alice".to_string(),
            email: "alice@example.com".to_string(),
        };

        let email = Email::new().to(&user);
        assert_eq!(email.to[0].email, "alice@example.com");
        assert_eq!(email.to[0].name, Some("Alice".to_string()));
    }

    #[test]
    fn test_to_address_trait_all_methods() {
        struct Contact {
            name: String,
            email: String,
        }

        impl ToAddress for Contact {
            fn to_address(&self) -> Address {
                Address::with_name(&self.name, &self.email)
            }
        }

        let sender = Contact {
            name: "Sender".to_string(),
            email: "sender@example.com".to_string(),
        };
        let recipient = Contact {
            name: "Recipient".to_string(),
            email: "recipient@example.com".to_string(),
        };
        let cc_contact = Contact {
            name: "CC".to_string(),
            email: "cc@example.com".to_string(),
        };
        let bcc_contact = Contact {
            name: "BCC".to_string(),
            email: "bcc@example.com".to_string(),
        };
        let reply_contact = Contact {
            name: "Reply".to_string(),
            email: "reply@example.com".to_string(),
        };

        let email = Email::new()
            .from(&sender)
            .to(&recipient)
            .cc(&cc_contact)
            .bcc(&bcc_contact)
            .reply_to(&reply_contact);

        assert_eq!(email.from.as_ref().unwrap().email, "sender@example.com");
        assert_eq!(email.to[0].email, "recipient@example.com");
        assert_eq!(email.cc[0].email, "cc@example.com");
        assert_eq!(email.bcc[0].email, "bcc@example.com");
        assert_eq!(email.reply_to[0].email, "reply@example.com");
    }

    fn base_valid_email() -> Email {
        Email::new()
            .from("sender@example.com")
            .to("recipient@example.com")
            .subject("Hello")
            .text_body("Body")
    }

    #[test]
    fn test_prepared_email_rejects_invalid_addresses_in_all_address_fields() {
        let cases = [
            base_valid_email().from("not-an-email"),
            base_valid_email().put_to(vec![Address::new("user@")]),
            base_valid_email().cc("@example.com"),
            base_valid_email().bcc("a@b@c.com"),
            base_valid_email().reply_to("user @example.com"),
        ];

        for email in cases {
            assert!(!email.is_valid());
            assert!(matches!(
                PreparedEmail::new(email),
                Err(MailError::InvalidAddress(_))
            ));
        }
    }

    #[test]
    fn test_prepared_email_rejects_control_chars_in_display_names() {
        let cases = [
            base_valid_email().from(("Sender\r\nBcc: evil@example.com", "sender@example.com")),
            base_valid_email().to(("Recipient\nEvil", "recipient@example.com")),
            base_valid_email().cc(("CC\rEvil", "cc@example.com")),
            base_valid_email().bcc(("BCC\0Evil", "bcc@example.com")),
            base_valid_email().reply_to(("Reply\nEvil", "reply@example.com")),
        ];

        for email in cases {
            assert!(!email.is_valid());
            assert!(matches!(
                PreparedEmail::new(email),
                Err(MailError::BuildError(_))
            ));
        }
    }

    #[test]
    fn test_prepared_email_validates_default_from() {
        let email = Email::new().to("recipient@example.com");
        assert!(matches!(
            PreparedEmail::with_default_from(email.clone(), Some(Address::new("bad-default"))),
            Err(MailError::InvalidAddress(_))
        ));
        assert!(matches!(
            PreparedEmail::with_default_from(
                email,
                Some(Address::with_name("Bad\r\nName", "sender@example.com"))
            ),
            Err(MailError::BuildError(_))
        ));
    }

    #[test]
    fn test_prepared_email_rejects_control_chars_in_subject() {
        for subject in [
            "Hello\r\nBcc: attacker@example.com",
            "Hello\nWorld",
            "Hello\rWorld",
            "Hello\0World",
        ] {
            let email = base_valid_email().subject(subject);
            assert!(!email.is_valid());
            assert!(matches!(
                PreparedEmail::new(email),
                Err(MailError::BuildError(msg)) if msg.contains("subject")
            ));
        }

        // Tab is permitted in unstructured header values (RFC 5322)
        assert!(PreparedEmail::new(base_valid_email().subject("Hello\tWorld")).is_ok());
    }

    #[test]
    fn test_prepared_email_rejects_invalid_headers() {
        for bad_name in [
            "",
            "X-Test: injected",
            "X-Test\r\nBcc",
            "X Test",
            "X\tTest",
            "X-Café",
        ] {
            let email = base_valid_email().header(bad_name, "ok");
            assert!(!email.is_valid());
            assert!(matches!(
                PreparedEmail::new(email),
                Err(MailError::BuildError(msg)) if msg.contains("header name")
            ));
        }

        for bad_value in ["ok\r\nBcc: attacker@example.com", "ok\nline", "ok\0nul"] {
            let email = base_valid_email().header("X-Custom", bad_value);
            assert!(!email.is_valid());
            assert!(matches!(
                PreparedEmail::new(email),
                Err(MailError::BuildError(msg)) if msg.contains("header value")
            ));
        }

        assert!(PreparedEmail::new(base_valid_email().header("X-Custom", "a\tb")).is_ok());
    }

    #[test]
    fn test_prepared_email_rejects_control_chars_in_attachment_metadata() {
        let bad_filename =
            Attachment::from_bytes("report.pdf\r\nContent-Type: text/html", b"data".to_vec());
        assert!(matches!(
            PreparedEmail::new(base_valid_email().attachment(bad_filename)),
            Err(MailError::BuildError(msg)) if msg.contains("attachment filename")
        ));

        let tab_filename = Attachment::from_bytes("report\t.pdf", b"data".to_vec());
        assert!(matches!(
            PreparedEmail::new(base_valid_email().attachment(tab_filename)),
            Err(MailError::BuildError(msg)) if msg.contains("attachment filename")
        ));

        let bad_content_type = Attachment::from_bytes("report.pdf", b"data".to_vec())
            .content_type("application/pdf\r\nX-Injected: 1");
        assert!(matches!(
            PreparedEmail::new(base_valid_email().attachment(bad_content_type)),
            Err(MailError::BuildError(msg)) if msg.contains("attachment content type")
        ));

        let bad_cid = Attachment::from_bytes("logo.png", b"png".to_vec())
            .inline()
            .content_id("logo\r\nX-Injected: 1");
        assert!(matches!(
            PreparedEmail::new(base_valid_email().attachment(bad_cid)),
            Err(MailError::BuildError(msg)) if msg.contains("attachment content ID")
        ));

        let bad_attachment_header =
            Attachment::from_bytes("report.pdf", b"data".to_vec()).header("X-Bad\r\nName", "value");
        assert!(matches!(
            PreparedEmail::new(base_valid_email().attachment(bad_attachment_header)),
            Err(MailError::BuildError(msg)) if msg.contains("header name")
        ));

        let bad_attachment_header_val = Attachment::from_bytes("report.pdf", b"data".to_vec())
            .header("X-Attachment", "value\r\nEvil: 1");
        assert!(matches!(
            PreparedEmail::new(base_valid_email().attachment(bad_attachment_header_val)),
            Err(MailError::BuildError(msg)) if msg.contains("attachment header value")
        ));
    }

    #[test]
    fn test_prepared_email_deserialize_enforces_validation() {
        let valid = PreparedEmail::new(base_valid_email()).unwrap();
        let json = serde_json::to_string(&valid).unwrap();
        let round_tripped: PreparedEmail = serde_json::from_str(&json).unwrap();
        assert_eq!(round_tripped.subject_line(), "Hello");

        let crlf_header_name_email =
            base_valid_email().header("X-Bad\r\nBcc: evil@example.com", "1");
        let payload = serde_json::json!({ "email": crlf_header_name_email }).to_string();
        let err = serde_json::from_str::<PreparedEmail>(&payload).unwrap_err();
        assert!(err.to_string().contains("header name"));

        let invalid_addr_email = base_valid_email().from("secret-bad-address");
        let payload = serde_json::json!({ "email": invalid_addr_email }).to_string();
        let err = serde_json::from_str::<PreparedEmail>(&payload).unwrap_err();
        assert!(err.to_string().contains("invalid email address"));
        assert!(!err.to_string().contains("secret-bad-address"));

        let crlf_subject_email = base_valid_email().subject("Hi\r\nBcc: evil@example.com");
        let payload = serde_json::json!({ "email": crlf_subject_email }).to_string();
        assert!(serde_json::from_str::<PreparedEmail>(&payload).is_err());
    }

    #[test]
    fn test_prepared_email_provider_scope_enforces_matching_provider() {
        let scoped = PreparedEmail::with_default_from_allowing_empty_to(
            Email::new().from("sender@example.com"),
            None,
            "sendgrid",
        )
        .unwrap();
        assert!(scoped.ensure_provider("sendgrid").is_ok());
        assert!(matches!(
            scoped.ensure_provider("local"),
            Err(MailError::BuildError(msg)) if msg.contains("sendgrid") && msg.contains("local")
        ));

        let unscoped = PreparedEmail::new(base_valid_email()).unwrap();
        assert!(unscoped.ensure_provider("local").is_ok());
        assert!(unscoped.ensure_provider("sendgrid").is_ok());
        assert!(unscoped.ensure_provider("brevo").is_ok());
    }

    #[test]
    fn test_prepared_email_serde_preserves_struct_name() {
        struct CaptureStructName(Option<&'static str>);

        #[derive(Debug)]
        struct CaptureError(String);
        impl std::fmt::Display for CaptureError {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }
        impl std::error::Error for CaptureError {}
        impl serde::ser::Error for CaptureError {
            fn custom<T: std::fmt::Display>(msg: T) -> Self {
                Self(msg.to_string())
            }
        }
        impl serde::de::Error for CaptureError {
            fn custom<T: std::fmt::Display>(msg: T) -> Self {
                Self(msg.to_string())
            }
        }

        impl serde::Serializer for &mut CaptureStructName {
            type Ok = ();
            type Error = CaptureError;
            type SerializeSeq = serde::ser::Impossible<(), CaptureError>;
            type SerializeTuple = serde::ser::Impossible<(), CaptureError>;
            type SerializeTupleStruct = serde::ser::Impossible<(), CaptureError>;
            type SerializeTupleVariant = serde::ser::Impossible<(), CaptureError>;
            type SerializeMap = serde::ser::Impossible<(), CaptureError>;
            type SerializeStruct = serde::ser::Impossible<(), CaptureError>;
            type SerializeStructVariant = serde::ser::Impossible<(), CaptureError>;

            fn serialize_struct(
                self,
                name: &'static str,
                _len: usize,
            ) -> Result<Self::SerializeStruct, Self::Error> {
                self.0 = Some(name);
                Err(CaptureError("captured".into()))
            }

            fn serialize_bool(self, _: bool) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_i8(self, _: i8) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_i16(self, _: i16) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_i32(self, _: i32) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_i64(self, _: i64) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_u8(self, _: u8) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_u16(self, _: u16) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_u32(self, _: u32) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_u64(self, _: u64) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_f32(self, _: f32) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_f64(self, _: f64) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_char(self, _: char) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_str(self, _: &str) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_bytes(self, _: &[u8]) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_none(self) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_some<T: ?Sized + Serialize>(self, _: &T) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_unit(self) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_unit_struct(self, _: &'static str) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_unit_variant(
                self,
                _: &'static str,
                _: u32,
                _: &'static str,
            ) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_newtype_struct<T: ?Sized + Serialize>(
                self,
                _: &'static str,
                _: &T,
            ) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_newtype_variant<T: ?Sized + Serialize>(
                self,
                _: &'static str,
                _: u32,
                _: &'static str,
                _: &T,
            ) -> Result<(), CaptureError> {
                unimplemented!()
            }
            fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, CaptureError> {
                unimplemented!()
            }
            fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, CaptureError> {
                unimplemented!()
            }
            fn serialize_tuple_struct(
                self,
                _: &'static str,
                _: usize,
            ) -> Result<Self::SerializeTupleStruct, CaptureError> {
                unimplemented!()
            }
            fn serialize_tuple_variant(
                self,
                _: &'static str,
                _: u32,
                _: &'static str,
                _: usize,
            ) -> Result<Self::SerializeTupleVariant, CaptureError> {
                unimplemented!()
            }
            fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, CaptureError> {
                unimplemented!()
            }
            fn serialize_struct_variant(
                self,
                _: &'static str,
                _: u32,
                _: &'static str,
                _: usize,
            ) -> Result<Self::SerializeStructVariant, CaptureError> {
                unimplemented!()
            }
        }

        impl<'de> serde::Deserializer<'de> for &mut CaptureStructName {
            type Error = CaptureError;

            fn deserialize_struct<V: serde::de::Visitor<'de>>(
                self,
                name: &'static str,
                _fields: &'static [&'static str],
                _visitor: V,
            ) -> Result<V::Value, Self::Error> {
                self.0 = Some(name);
                Err(CaptureError("captured".into()))
            }

            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                bytes byte_buf option unit unit_struct newtype_struct seq tuple
                tuple_struct map enum identifier ignored_any
            }

            fn deserialize_any<V: serde::de::Visitor<'de>>(
                self,
                _: V,
            ) -> Result<V::Value, Self::Error> {
                unimplemented!()
            }
        }

        let valid = PreparedEmail::new(base_valid_email()).unwrap();
        let mut ser_capture = CaptureStructName(None);
        let _ = valid.serialize(&mut ser_capture);
        assert_eq!(ser_capture.0, Some("PreparedEmail"));

        let mut de_capture = CaptureStructName(None);
        let _ = PreparedEmail::deserialize(&mut de_capture);
        assert_eq!(de_capture.0, Some("PreparedEmail"));
    }

    #[test]
    fn test_unique_and_deduplicated_recipients_follow_to_cc_bcc_precedence() {
        let email = Email::new()
            .from("sender@example.com")
            .to(("Alice Primary", "alice@example.com"))
            .to(("Alice Duplicate", "alice@Example.COM"))
            .to("Alice@example.com")
            .to("user@例え.jp")
            .cc(("Alice CC", "alice@EXAMPLE.com"))
            .cc(("Bob CC", "bob@example.com"))
            .cc("bob@Example.COM")
            .bcc("alice@example.com")
            .bcc("bob@EXAMPLE.com")
            .bcc("user@xn--r8jz45g.jp")
            .bcc("carol@example.com")
            .bcc("carol@EXAMPLE.COM");

        // all_recipients keeps every configured entry in To -> Cc -> Bcc order
        assert_eq!(email.all_recipients().len(), 12);

        // deduplicated_recipients partitions with To > Cc > Bcc precedence
        let unique = email.deduplicated_recipients();
        assert_eq!(
            unique
                .to
                .iter()
                .map(|a| (a.display_name(), a.email()))
                .collect::<Vec<_>>(),
            vec![
                (Some("Alice Primary"), "alice@example.com"),
                (None, "Alice@example.com"),
                (None, "user@例え.jp"),
            ]
        );
        assert_eq!(
            unique
                .cc
                .iter()
                .map(|a| (a.display_name(), a.email()))
                .collect::<Vec<_>>(),
            vec![(Some("Bob CC"), "bob@example.com")]
        );
        assert_eq!(
            unique
                .bcc
                .iter()
                .map(|a| (a.display_name(), a.email()))
                .collect::<Vec<_>>(),
            vec![(None, "carol@example.com")]
        );

        let expected = vec![
            "alice@example.com",
            "Alice@example.com",
            "user@例え.jp",
            "bob@example.com",
            "carol@example.com",
        ];
        assert_eq!(
            email
                .unique_recipients()
                .into_iter()
                .map(Address::email)
                .collect::<Vec<_>>(),
            expected
        );

        let prepared = PreparedEmail::new(email).unwrap();
        assert_eq!(
            PreparedEmail::unique_recipients(&prepared)
                .into_iter()
                .map(Address::email)
                .collect::<Vec<_>>(),
            expected
        );
    }
}
