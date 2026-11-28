//! Email address type with optional display name.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use base64::Engine;
use email_address::EmailAddress;
use serde::{Deserialize, Serialize};

use crate::error::MailError;

const MAX_LOCAL_PART_BYTES: usize = 64;
const MAX_DOMAIN_BYTES: usize = 255;
const MAX_DOMAIN_LABEL_BYTES: usize = 63;
const MAX_ADDRESS_BYTES: usize = 254;

/// An email address with an optional display name.
///
/// # Examples
///
/// ```
/// use missive::Address;
///
/// // Parsed and validated from an email string
/// let addr = Address::try_from("user@example.com").unwrap();
/// assert_eq!(addr.email(), "user@example.com");
/// assert_eq!(addr.display_name(), None);
///
/// // Or via FromStr
/// let addr: Address = "user@example.com".parse().unwrap();
/// assert_eq!(addr.email(), "user@example.com");
///
/// // From tuple (name, email)
/// let addr: Address = ("Alice", "alice@example.com").into();
/// assert_eq!(addr.email(), "alice@example.com");
/// assert_eq!(addr.display_name(), Some("Alice"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    /// Optional display name (e.g., "Alice Smith")
    pub(crate) name: Option<String>,
    /// Email address (e.g., "alice@example.com")
    pub(crate) email: String,
}

impl Address {
    /// Create a new address with just an email.
    ///
    /// This performs a basic sanity check (non-empty, contains @) and logs
    /// a warning if the email looks invalid. For strict validation, use
    /// [`Address::parse`] instead.
    pub fn new(email: impl Into<String>) -> Self {
        let email = email.into();

        // Basic sanity check - log warning for obviously invalid emails
        if !Self::basic_sanity_check(&email) {
            tracing::warn!(
                "Creating address with potentially invalid email. Use Address::parse() for strict validation."
            );
        }

        Self { name: None, email }
    }

    /// Create a new address with a name and email.
    ///
    /// This performs a basic sanity check (non-empty, contains @) and logs
    /// a warning if the email looks invalid. For strict validation, use
    /// [`Address::parse_with_name`] instead.
    pub fn with_name(name: impl Into<String>, email: impl Into<String>) -> Self {
        let email = email.into();

        // Basic sanity check - log warning for obviously invalid emails
        if !Self::basic_sanity_check(&email) {
            tracing::warn!(
                "Creating address with potentially invalid email. Use Address::parse_with_name() for strict validation."
            );
        }

        Self {
            name: Some(name.into()),
            email,
        }
    }

    /// Perform basic sanity check on an email address.
    ///
    /// Returns true if the email passes basic checks (non-empty, contains @).
    /// This is NOT a full validation - use `Address::parse()` for that.
    fn basic_sanity_check(email: &str) -> bool {
        !email.is_empty() && email.contains('@')
    }

    /// Set the display name.
    #[must_use = "name returns a modified address; chain or assign the returned value"]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Borrow the email address.
    pub fn email(&self) -> &str {
        &self.email
    }

    /// Borrow the optional display name.
    pub fn display_name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Parse and validate an email address.
    ///
    /// Uses RFC 5321/5322 compliant validation, including IDNA ASCII conversion
    /// for internationalized domains. Returns an error if the email address is
    /// invalid without echoing the raw address in the error message.
    ///
    /// # Examples
    ///
    /// ```
    /// use missive::Address;
    ///
    /// // Valid address
    /// let addr = Address::parse("user@example.com").unwrap();
    /// assert_eq!(addr.email(), "user@example.com");
    ///
    /// // Invalid address
    /// assert!(Address::parse("not-an-email").is_err());
    /// assert!(Address::parse("").is_err());
    /// ```
    pub fn parse(email: &str) -> Result<Self, MailError> {
        normalize_email_to_ascii(email)?;

        Ok(Self {
            name: None,
            email: email.to_string(),
        })
    }

    /// Parse and validate an email address with a display name.
    ///
    /// Rejects invalid email addresses and display names containing control
    /// characters (such as CR or LF).
    ///
    /// # Examples
    ///
    /// ```
    /// use missive::Address;
    ///
    /// let addr = Address::parse_with_name("Alice", "alice@example.com").unwrap();
    /// assert_eq!(addr.email(), "alice@example.com");
    /// assert_eq!(addr.display_name(), Some("Alice"));
    ///
    /// // Invalid email
    /// assert!(Address::parse_with_name("Alice", "not-valid").is_err());
    /// ```
    pub fn parse_with_name(name: &str, email: &str) -> Result<Self, MailError> {
        normalize_email_to_ascii(email)?;
        validate_header_component("display name", name)?;

        Ok(Self {
            name: if name.is_empty() {
                None
            } else {
                Some(name.to_string())
            },
            email: email.to_string(),
        })
    }

    /// Validate both the email address (including IDNA ASCII conversion and
    /// RFC 5321/5322 syntax/length rules) and optional display name.
    pub(crate) fn validate(&self) -> Result<(), MailError> {
        let ascii_email = normalize_email_to_ascii(&self.email)?;
        validate_header_component("email address", &ascii_email)?;

        if let Some(name) = &self.name {
            validate_header_component("display name", name)?;
        }

        Ok(())
    }

    /// Convert the domain part of the email address to ASCII (Punycode).
    ///
    /// This validates the address structure, RFC 5321 length limits, and RFC
    /// 5322 syntax on the ASCII form. International domain names (IDN) are
    /// converted to Punycode; valid lowercase ASCII domains take a fast path
    /// without invoking IDNA conversion. The local part (before `@`) is
    /// preserved as-is.
    ///
    /// # Examples
    ///
    /// ```
    /// use missive::Address;
    ///
    /// // Japanese domain
    /// let addr = Address::new("user@例え.jp");
    /// assert_eq!(addr.to_ascii().unwrap(), "user@xn--r8jz45g.jp");
    ///
    /// // Already ASCII domain
    /// let addr = Address::new("user@example.com");
    /// assert_eq!(addr.to_ascii().unwrap(), "user@example.com");
    /// ```
    pub fn to_ascii(&self) -> Result<String, MailError> {
        normalize_email_to_ascii(&self.email).map(Cow::into_owned)
    }

    /// Return the RFC 5321 mailbox identity key used for recipient deduplication.
    ///
    /// Preserves the local part as-is (case-sensitive per RFC 5321) and
    /// normalizes the domain to lowercase ASCII, including IDN-to-Punycode
    /// conversion for valid addresses. Falls back to raw local part plus
    /// ASCII-lowercased domain on unvalidated invalid addresses without panicking.
    pub(crate) fn normalized_mailbox_key(&self) -> Cow<'_, str> {
        let normalized = match normalize_email_to_ascii(&self.email) {
            Ok(ascii) => ascii,
            Err(_) => Cow::Borrowed(self.email.as_str()),
        };

        lowercase_domain_cow(normalized)
    }

    /// Format with ASCII-encoded domain (Punycode for IDN).
    ///
    /// Like `formatted()` but converts international domain names to ASCII and
    /// rejects control characters in both the email address and display name.
    /// Use this when sending emails through SMTP or other protocols that
    /// require ASCII domain names.
    ///
    /// # Examples
    ///
    /// ```
    /// use missive::Address;
    ///
    /// let addr = Address::with_name("User", "user@例え.jp");
    /// assert_eq!(addr.formatted_ascii().unwrap(), "User <user@xn--r8jz45g.jp>");
    /// ```
    pub fn formatted_ascii(&self) -> Result<String, MailError> {
        let ascii_email = self.to_ascii()?;
        validate_header_component("email address", &ascii_email)?;

        match &self.name {
            Some(name) if name.is_empty() => Ok(ascii_email),
            Some(name) => {
                validate_header_component("display name", name)?;
                Ok(format!("{name} <{ascii_email}>"))
            }
            None => Ok(ascii_email),
        }
    }

    /// Format according to RFC 5322 with ASCII-encoded domain.
    ///
    /// Combines RFC 5322 escaping with IDN/Punycode conversion and header
    /// control-character validation. This is the validated wire serializer for
    /// outbound email headers.
    pub fn formatted_rfc5322_ascii(&self) -> Result<String, MailError> {
        let ascii_email = self.to_ascii()?;
        validate_header_component("email address", &ascii_email)?;

        match &self.name {
            Some(name) if name.is_empty() => Ok(ascii_email),
            Some(name) => {
                validate_header_component("display name", name)?;

                if !name.is_ascii() {
                    return Ok(format!("{} <{}>", encode_rfc2047_phrase(name), ascii_email));
                }

                // Escape backslashes first, then quotes
                let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
                Ok(format!("\"{}\" <{}>", escaped, ascii_email))
            }
            None => Ok(ascii_email),
        }
    }

    /// Format as `Name <email>` or just `email` if no name.
    ///
    /// For simple names without special characters, returns `Name <email>`.
    /// For outbound email headers, use [`Address::formatted_rfc5322_ascii`].
    pub fn formatted(&self) -> String {
        match &self.name {
            Some(name) if name.is_empty() => self.email.clone(),
            Some(name) => format!("{} <{}>", name, self.email),
            None => self.email.clone(),
        }
    }

    /// Format according to RFC 5322 with proper escaping.
    ///
    /// This method:
    /// - Strips control characters (including CR/LF) defensively so it never emits raw header newlines
    /// - Escapes backslashes: `\` → `\\`
    /// - Escapes double quotes: `"` → `\"`
    /// - Wraps the name in double quotes: `"Name" <email>`
    ///
    /// Because this helper is infallible, it is intended for display and
    /// preview formatting. Outbound wire serializers should use
    /// [`Address::formatted_rfc5322_ascii`], which rejects invalid addresses
    /// and control characters instead of stripping them, converts IDN domains
    /// to Punycode, and RFC 2047-encodes non-ASCII display names.
    pub fn formatted_rfc5322(&self) -> String {
        let email = sanitize_header_display(&self.email);
        match &self.name {
            Some(name) => {
                let name = sanitize_header_display(name);
                if name.is_empty() {
                    email.into_owned()
                } else {
                    // Escape backslashes first, then quotes
                    let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
                    format!("\"{escaped}\" <{email}>")
                }
            }
            None => email.into_owned(),
        }
    }
}

pub(crate) fn normalize_email_to_ascii(email: &str) -> Result<Cow<'_, str>, MailError> {
    if email.is_empty() {
        return Err(MailError::InvalidAddress(
            "email address must not be empty".into(),
        ));
    }

    if email.chars().any(char::is_control) {
        return Err(MailError::InvalidAddress(
            "email address must not contain control characters".into(),
        ));
    }

    let Some((local_part, domain)) = email.rsplit_once('@') else {
        return Err(MailError::InvalidAddress(
            "email address is missing '@' separator".into(),
        ));
    };

    if local_part.is_empty() {
        return Err(MailError::InvalidAddress(
            "email address has an empty local part".into(),
        ));
    }

    if domain.is_empty() {
        return Err(MailError::InvalidAddress(
            "email address has an empty domain".into(),
        ));
    }

    if domain.chars().any(char::is_whitespace) {
        return Err(MailError::InvalidAddress(
            "email address domain must not contain whitespace".into(),
        ));
    }

    let is_quoted_local =
        local_part.len() >= 2 && local_part.starts_with('"') && local_part.ends_with('"');
    if !is_quoted_local && local_part.contains('@') {
        return Err(MailError::InvalidAddress(
            "email address contains multiple '@' separators".into(),
        ));
    }
    if !is_quoted_local && local_part.chars().any(char::is_whitespace) {
        return Err(MailError::InvalidAddress(
            "email address must not contain whitespace in unquoted local part".into(),
        ));
    }

    if local_part.len() > MAX_LOCAL_PART_BYTES {
        return Err(MailError::InvalidAddress(
            "email address local part exceeds 64 bytes".into(),
        ));
    }

    let is_address_literal = domain.starts_with('[') && domain.ends_with(']');
    let (ascii_domain, reused_original) = if is_address_literal {
        if !is_valid_address_literal(domain) {
            return Err(MailError::InvalidAddress(
                "email address domain literal is invalid".into(),
            ));
        }
        (Cow::Borrowed(domain), true)
    } else if is_plain_ascii_domain(domain) {
        (Cow::Borrowed(domain), true)
    } else {
        let converted = idna::domain_to_ascii(domain).map_err(|_| {
            MailError::InvalidAddress("email domain failed IDNA ASCII conversion".into())
        })?;
        (Cow::Owned(converted), false)
    };

    if ascii_domain.is_empty() {
        return Err(MailError::InvalidAddress(
            "email address has an empty domain".into(),
        ));
    }

    if ascii_domain.len() > MAX_DOMAIN_BYTES {
        return Err(MailError::InvalidAddress(
            "email address domain exceeds 255 bytes".into(),
        ));
    }

    if !is_address_literal && !reused_original && !is_valid_ascii_dns_domain(&ascii_domain) {
        return Err(MailError::InvalidAddress(
            "email address domain contains invalid DNS labels".into(),
        ));
    }

    if local_part.len() + 1 + ascii_domain.len() > MAX_ADDRESS_BYTES {
        return Err(MailError::InvalidAddress(
            "email address exceeds 254 bytes".into(),
        ));
    }

    let ascii_email = if reused_original {
        Cow::Borrowed(email)
    } else {
        Cow::Owned(format!("{local_part}@{ascii_domain}"))
    };

    if ascii_email.chars().any(char::is_control) {
        return Err(MailError::InvalidAddress(
            "email address must not contain control characters".into(),
        ));
    }

    if !EmailAddress::is_valid(&ascii_email) {
        return Err(MailError::InvalidAddress(
            "email address format is invalid".into(),
        ));
    }

    Ok(ascii_email)
}

fn is_valid_address_literal(domain: &str) -> bool {
    let Some(inner) = domain.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return false;
    };
    if inner.parse::<std::net::Ipv4Addr>().is_ok() {
        return true;
    }
    if let Some((prefix, addr)) = inner.split_once(':')
        && prefix.eq_ignore_ascii_case("IPv6")
    {
        return addr.parse::<std::net::Ipv6Addr>().is_ok();
    }
    false
}

fn is_valid_ascii_dns_domain(domain: &str) -> bool {
    !domain.is_empty()
        && domain.len() <= MAX_DOMAIN_BYTES
        && domain.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= MAX_DOMAIN_LABEL_BYTES
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn is_plain_ascii_domain(domain: &str) -> bool {
    is_valid_ascii_dns_domain(domain)
        && domain.bytes().all(|b| !b.is_ascii_uppercase())
        && !domain.split('.').any(|label| label.starts_with("xn--"))
}

fn lowercase_domain_cow(email: Cow<'_, str>) -> Cow<'_, str> {
    let Some((local_part, domain)) = email.rsplit_once('@') else {
        return email;
    };
    if !domain.bytes().any(|b| b.is_ascii_uppercase()) {
        return email;
    }

    let mut normalized = String::with_capacity(email.len());
    normalized.push_str(local_part);
    normalized.push('@');
    for ch in domain.chars() {
        normalized.push(ch.to_ascii_lowercase());
    }
    Cow::Owned(normalized)
}

fn sanitize_header_display(value: &str) -> Cow<'_, str> {
    if value.chars().any(char::is_control) {
        Cow::Owned(value.chars().filter(|ch| !ch.is_control()).collect())
    } else {
        Cow::Borrowed(value)
    }
}

pub(crate) fn validate_header_component(field: &str, value: &str) -> Result<(), MailError> {
    if value.chars().any(|ch| ch.is_control() && ch != '\t') {
        return Err(MailError::BuildError(format!(
            "{field} must not contain control characters"
        )));
    }

    Ok(())
}

pub(crate) fn validate_no_control_chars(field: &str, value: &str) -> Result<(), MailError> {
    if value.chars().any(char::is_control) {
        return Err(MailError::BuildError(format!(
            "{field} must not contain control characters"
        )));
    }

    Ok(())
}

pub(crate) fn encode_rfc2047_phrase(value: &str) -> String {
    if value.is_ascii() {
        return value.to_string();
    }

    let mut encoded_words = Vec::new();
    let mut chunk = String::new();

    for ch in value.chars() {
        let ch_len = ch.len_utf8();
        if !chunk.is_empty() && chunk.len() + ch_len > 45 {
            encoded_words.push(encode_rfc2047_chunk(&chunk));
            chunk.clear();
        }
        chunk.push(ch);
    }

    if !chunk.is_empty() {
        encoded_words.push(encode_rfc2047_chunk(&chunk));
    }

    encoded_words.join(" ")
}

fn encode_rfc2047_chunk(value: &str) -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(value.as_bytes());
    format!("=?UTF-8?B?{}?=", encoded)
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.formatted())
    }
}

impl FromStr for Address {
    type Err = MailError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl TryFrom<&str> for Address {
    type Error = MailError;

    fn try_from(email: &str) -> Result<Self, Self::Error> {
        Self::parse(email)
    }
}

impl TryFrom<String> for Address {
    type Error = MailError;

    fn try_from(email: String) -> Result<Self, Self::Error> {
        Self::parse(&email)
    }
}

// From tuple (&str, &str) - (name, email)
impl From<(&str, &str)> for Address {
    fn from((name, email): (&str, &str)) -> Self {
        Self::with_name(name, email)
    }
}

// From tuple (String, String) - (name, email)
impl From<(String, String)> for Address {
    fn from((name, email): (String, String)) -> Self {
        Self::with_name(name, email)
    }
}

// From tuple (&str, String)
impl From<(&str, String)> for Address {
    fn from((name, email): (&str, String)) -> Self {
        Self::with_name(name, email)
    }
}

// From tuple (String, &str)
impl From<(String, &str)> for Address {
    fn from((name, email): (String, &str)) -> Self {
        Self::with_name(name, email)
    }
}

/// Trait for types that can be converted to an email address.
///
/// Implement this trait for your custom types to use them directly
/// in email builder methods.
///
/// # Example
///
/// ```rust
/// use missive::{Address, ToAddress};
///
/// struct User {
///     name: String,
///     email: String,
/// }
///
/// impl ToAddress for User {
///     fn to_address(&self) -> Address {
///         Address::with_name(&self.name, &self.email)
///     }
/// }
///
/// // Now you can use User directly:
/// // let email = Email::new().to(&user);
/// ```
pub trait ToAddress {
    /// Convert this value into an [`Address`].
    fn to_address(&self) -> Address;
}

// Blanket implementation for references to types that implement ToAddress
impl<T: ToAddress + ?Sized> ToAddress for &T {
    fn to_address(&self) -> Address {
        (*self).to_address()
    }
}

// Implement for Address itself
impl ToAddress for Address {
    fn to_address(&self) -> Address {
        self.clone()
    }
}

// Implement for string types
impl ToAddress for str {
    fn to_address(&self) -> Address {
        Address::new(self)
    }
}

impl ToAddress for String {
    fn to_address(&self) -> Address {
        Address::new(self)
    }
}

// Implement for tuples (name, email)
impl<N: AsRef<str>, E: AsRef<str>> ToAddress for (N, E) {
    fn to_address(&self) -> Address {
        Address::with_name(self.0.as_ref(), self.1.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_from_str() {
        let addr: Address = "test@example.com".parse().unwrap();
        assert_eq!(addr.email, "test@example.com");
        assert_eq!(addr.name, None);
    }

    #[test]
    fn test_try_from_str_and_string() {
        let addr = Address::try_from("test@example.com").unwrap();
        assert_eq!(addr.email(), "test@example.com");
        assert_eq!(addr.display_name(), None);

        let owned = Address::try_from("user@例え.jp".to_string()).unwrap();
        assert_eq!(owned.email(), "user@例え.jp");
        assert_eq!(owned.to_ascii().unwrap(), "user@xn--r8jz45g.jp");

        for invalid in [
            "",
            "no-at",
            "user@",
            "@example.com",
            "a@b@c.com",
            "user\r\n@example.com",
            "user @example.com",
        ] {
            let err = Address::try_from(invalid).unwrap_err();
            assert!(
                matches!(err, MailError::InvalidAddress(_)),
                "expected InvalidAddress for {invalid:?}, got {err:?}"
            );
            let err_owned = Address::try_from(invalid.to_string()).unwrap_err();
            assert!(
                matches!(err_owned, MailError::InvalidAddress(_)),
                "expected InvalidAddress for owned {invalid:?}, got {err_owned:?}"
            );
        }

        let overlong_local = format!("{}@example.com", "a".repeat(65));
        assert!(matches!(
            Address::try_from(overlong_local.as_str()),
            Err(MailError::InvalidAddress(_))
        ));

        let domain_190 = format!(
            "{}.{}.{}.abcd.de",
            "b".repeat(60),
            "c".repeat(60),
            "d".repeat(60)
        );
        let overlong_total = format!("{}@{domain_190}", "a".repeat(64));
        assert!(matches!(
            Address::try_from(overlong_total),
            Err(MailError::InvalidAddress(_))
        ));
    }

    #[test]
    fn test_from_tuple() {
        let addr: Address = ("Alice", "alice@example.com").into();
        assert_eq!(addr.email, "alice@example.com");
        assert_eq!(addr.name, Some("Alice".to_string()));
    }

    #[test]
    fn test_formatted() {
        let addr = Address::new("test@example.com");
        assert_eq!(addr.formatted(), "test@example.com");

        let addr = Address::with_name("Alice", "alice@example.com");
        assert_eq!(addr.formatted(), "Alice <alice@example.com>");
    }

    #[test]
    fn test_display() {
        let addr = Address::with_name("Bob", "bob@example.com");
        assert_eq!(format!("{}", addr), "Bob <bob@example.com>");
    }

    #[test]
    fn test_formatted_rfc5322() {
        // Simple name
        let addr = Address::with_name("Alice", "alice@example.com");
        assert_eq!(addr.formatted_rfc5322(), "\"Alice\" <alice@example.com>");

        // Name with quotes
        let addr = Address::with_name("Alice \"Ali\" Smith", "alice@example.com");
        assert_eq!(
            addr.formatted_rfc5322(),
            "\"Alice \\\"Ali\\\" Smith\" <alice@example.com>"
        );

        // Name with backslash
        let addr = Address::with_name("Alice\\Bob", "alice@example.com");
        assert_eq!(
            addr.formatted_rfc5322(),
            "\"Alice\\\\Bob\" <alice@example.com>"
        );

        // Empty name
        let addr = Address::with_name("", "alice@example.com");
        assert_eq!(addr.formatted_rfc5322(), "alice@example.com");

        // No name
        let addr = Address::new("alice@example.com");
        assert_eq!(addr.formatted_rfc5322(), "alice@example.com");
    }

    // ========================================================================
    // Tests for Address::parse() - validated parsing
    // ========================================================================

    #[test]
    fn test_parse_valid_email() {
        let addr = Address::parse("user@example.com").unwrap();
        assert_eq!(addr.email, "user@example.com");
        assert_eq!(addr.name, None);
    }

    #[test]
    fn test_parse_valid_email_with_subdomain() {
        let addr = Address::parse("user@mail.example.com").unwrap();
        assert_eq!(addr.email, "user@mail.example.com");
    }

    #[test]
    fn test_parse_valid_email_with_plus() {
        let addr = Address::parse("user+tag@example.com").unwrap();
        assert_eq!(addr.email, "user+tag@example.com");
    }

    #[test]
    fn test_parse_valid_email_with_dots() {
        let addr = Address::parse("user.name@example.com").unwrap();
        assert_eq!(addr.email, "user.name@example.com");
    }

    #[test]
    fn test_parse_invalid_empty() {
        let result = Address::parse("");
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(matches!(err, MailError::InvalidAddress(msg) if msg.contains("empty")));
    }

    #[test]
    fn test_parse_invalid_no_at() {
        let result = Address::parse("userexample.com");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_invalid_no_domain() {
        let result = Address::parse("user@");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_invalid_no_local() {
        let result = Address::parse("@example.com");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_invalid_multiple_at() {
        let result = Address::parse("user@@example.com");
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_invalid_spaces() {
        let result = Address::parse("user @example.com");
        assert!(result.is_err());
    }

    // ========================================================================
    // Tests for Address::parse_with_name()
    // ========================================================================

    #[test]
    fn test_parse_with_name_valid() {
        let addr = Address::parse_with_name("Alice Smith", "alice@example.com").unwrap();
        assert_eq!(addr.email, "alice@example.com");
        assert_eq!(addr.name, Some("Alice Smith".to_string()));
    }

    #[test]
    fn test_parse_with_name_empty_name() {
        let addr = Address::parse_with_name("", "alice@example.com").unwrap();
        assert_eq!(addr.email, "alice@example.com");
        assert_eq!(addr.name, None); // Empty name becomes None
    }

    #[test]
    fn test_parse_with_name_invalid_email() {
        let result = Address::parse_with_name("Alice", "not-valid");
        assert!(result.is_err());
    }

    // ========================================================================
    // Tests for to_ascii() - IDN/Punycode conversion
    // ========================================================================

    #[test]
    fn test_to_ascii_already_ascii() {
        let addr = Address::new("user@example.com");
        assert_eq!(addr.to_ascii().unwrap(), "user@example.com");
    }

    #[test]
    fn test_to_ascii_japanese_domain() {
        // 例え.jp -> xn--r8jz45g.jp
        let addr = Address::new("user@例え.jp");
        assert_eq!(addr.to_ascii().unwrap(), "user@xn--r8jz45g.jp");
    }

    #[test]
    fn test_to_ascii_german_umlaut() {
        // muller.de -> xn--mller-kva.de
        let addr = Address::new("user@müller.de");
        assert_eq!(addr.to_ascii().unwrap(), "user@xn--mller-kva.de");
    }

    #[test]
    fn test_to_ascii_chinese_domain() {
        // Test Chinese domain
        let addr = Address::new("user@中文.com");
        assert_eq!(addr.to_ascii().unwrap(), "user@xn--fiq228c.com");
    }

    #[test]
    fn test_to_ascii_preserves_local_part() {
        // Local part should be preserved as-is, even with special chars
        let addr = Address::new("user+tag@例え.jp");
        assert_eq!(addr.to_ascii().unwrap(), "user+tag@xn--r8jz45g.jp");
    }

    #[test]
    fn test_to_ascii_no_at_symbol() {
        let addr = Address::new("no-at-symbol");
        let result = addr.to_ascii();
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(
            matches!(err, MailError::InvalidAddress(ref msg) if msg.contains("missing '@'") && !msg.contains("no-at-symbol"))
        );
    }

    // ========================================================================
    // Tests for formatted_ascii()
    // ========================================================================

    #[test]
    fn test_formatted_ascii_no_name() {
        let addr = Address::new("user@例え.jp");
        assert_eq!(addr.formatted_ascii().unwrap(), "user@xn--r8jz45g.jp");
    }

    #[test]
    fn test_formatted_ascii_with_name() {
        let addr = Address::with_name("User", "user@例え.jp");
        assert_eq!(
            addr.formatted_ascii().unwrap(),
            "User <user@xn--r8jz45g.jp>"
        );
    }

    #[test]
    fn test_formatted_ascii_empty_name() {
        let addr = Address::with_name("", "user@例え.jp");
        assert_eq!(addr.formatted_ascii().unwrap(), "user@xn--r8jz45g.jp");
    }

    // ========================================================================
    // Tests for formatted_rfc5322_ascii()
    // ========================================================================

    #[test]
    fn test_formatted_rfc5322_ascii_no_name() {
        let addr = Address::new("user@例え.jp");
        assert_eq!(
            addr.formatted_rfc5322_ascii().unwrap(),
            "user@xn--r8jz45g.jp"
        );
    }

    #[test]
    fn test_formatted_rfc5322_ascii_with_name() {
        let addr = Address::with_name("User Name", "user@例え.jp");
        assert_eq!(
            addr.formatted_rfc5322_ascii().unwrap(),
            "\"User Name\" <user@xn--r8jz45g.jp>"
        );
    }

    #[test]
    fn test_formatted_rfc5322_ascii_escapes_quotes() {
        let addr = Address::with_name("User \"Nick\" Name", "user@例え.jp");
        assert_eq!(
            addr.formatted_rfc5322_ascii().unwrap(),
            "\"User \\\"Nick\\\" Name\" <user@xn--r8jz45g.jp>"
        );
    }

    #[test]
    fn test_formatted_rfc5322_ascii_encodes_non_ascii_name() {
        let addr = Address::with_name("José", "user@example.com");
        assert_eq!(
            addr.formatted_rfc5322_ascii().unwrap(),
            "=?UTF-8?B?Sm9zw6k=?= <user@example.com>"
        );
    }

    #[test]
    fn test_formatted_rfc5322_ascii_rejects_header_newline() {
        let addr = Address::with_name("User\r\nBcc: attacker@example.com", "user@example.com");
        let err = addr.formatted_rfc5322_ascii().unwrap_err();

        assert!(matches!(err, MailError::BuildError(message) if message.contains("display name")));
    }

    // ========================================================================
    // Tests for basic_sanity_check
    // ========================================================================

    #[test]
    fn test_basic_sanity_check_valid() {
        assert!(Address::basic_sanity_check("user@example.com"));
        assert!(Address::basic_sanity_check("a@b"));
    }

    #[test]
    fn test_basic_sanity_check_empty() {
        assert!(!Address::basic_sanity_check(""));
    }

    #[test]
    fn test_basic_sanity_check_no_at() {
        assert!(!Address::basic_sanity_check("userexample.com"));
    }

    // ========================================================================
    // Hardening tests: FromStr, RFC 5321 lengths, control chars, PII redaction
    // ========================================================================

    #[test]
    fn test_from_str_trait_parses_valid_addresses() {
        let ascii: Address = "user@example.com".parse().unwrap();
        assert_eq!(ascii.email(), "user@example.com");
        assert_eq!(ascii.display_name(), None);

        let idn: Address = "user@例え.jp".parse().unwrap();
        assert_eq!(idn.email(), "user@例え.jp");
        assert_eq!(idn.to_ascii().unwrap(), "user@xn--r8jz45g.jp");
    }

    #[test]
    fn test_from_str_trait_rejects_invalid_addresses() {
        for invalid in [
            "",
            "no-at",
            "user@",
            "@example.com",
            "a@b@c.com",
            "user\r\n@example.com",
            "user @example.com",
        ] {
            let err = invalid.parse::<Address>().unwrap_err();
            assert!(
                matches!(err, MailError::InvalidAddress(_)),
                "expected InvalidAddress for {invalid:?}, got {err:?}"
            );
        }
    }

    #[test]
    fn test_to_ascii_rejects_structural_and_control_char_violations() {
        for invalid in [
            "",
            "user@",
            "@example.com",
            "a@b@c.com",
            "user @example.com",
            "user@ex ample.com",
            "user\r\n@example.com",
            "user@example.com\n",
            "user\0@example.com",
            "user@example..com",
            "user@-example.com",
        ] {
            let err = Address::new(invalid).to_ascii().unwrap_err();
            assert!(
                matches!(err, MailError::InvalidAddress(_)),
                "expected InvalidAddress for {invalid:?}, got {err:?}"
            );
        }
    }

    #[test]
    fn test_to_ascii_enforces_rfc5321_length_limits() {
        // Local part: 64 bytes allowed, 65 rejected
        let valid_local = format!("{}@example.com", "a".repeat(64));
        assert_eq!(Address::new(&valid_local).to_ascii().unwrap(), valid_local);

        let overlong_local = format!("{}@example.com", "a".repeat(65));
        let err = Address::new(&overlong_local).to_ascii().unwrap_err();
        assert!(matches!(err, MailError::InvalidAddress(msg) if msg.contains("64 bytes")));

        // ASCII domain > 255 bytes rejected (4 * 60 + 4 dots + 12 = 256 bytes)
        let label = "a".repeat(60);
        let overlong_domain = format!("u@{label}.{label}.{label}.{label}.example1.com");
        assert_eq!(overlong_domain.len() - 2, 256);
        let err = Address::new(&overlong_domain).to_ascii().unwrap_err();
        assert!(matches!(err, MailError::InvalidAddress(msg) if msg.contains("255 bytes")));

        // Total address: 254 bytes allowed, 255 bytes rejected
        // 64 + 1 ('@') + (60 + 1 + 60 + 1 + 60 + 1 + 6) = 254
        let domain_189 = format!(
            "{}.{}.{}.abc.de",
            "b".repeat(60),
            "c".repeat(60),
            "d".repeat(60)
        );
        assert_eq!(domain_189.len(), 189);
        let valid_254 = format!("{}@{domain_189}", "a".repeat(64));
        assert_eq!(valid_254.len(), 254);
        assert_eq!(Address::new(&valid_254).to_ascii().unwrap(), valid_254);

        let domain_190 = format!(
            "{}.{}.{}.abcd.de",
            "b".repeat(60),
            "c".repeat(60),
            "d".repeat(60)
        );
        assert_eq!(domain_190.len(), 190);
        let overlong_255 = format!("{}@{domain_190}", "a".repeat(64));
        assert_eq!(overlong_255.len(), 255);
        let err = Address::new(&overlong_255).to_ascii().unwrap_err();
        assert!(matches!(err, MailError::InvalidAddress(msg) if msg.contains("254 bytes")));
    }

    #[test]
    fn test_to_ascii_normalizes_uppercase_ascii_domain() {
        let addr = Address::new("User@EXAMPLE.COM");
        assert_eq!(addr.to_ascii().unwrap(), "User@example.com");
    }

    #[test]
    fn test_invalid_address_errors_never_echo_raw_pii() {
        let cases = [
            ("secret-missing-at", "secret-missing-at"),
            ("secret-user@", "secret-user"),
            ("@secret-domain.example", "secret-domain.example"),
            ("secret@a@b.example", "secret"),
            ("secret\r\n@example.com", "secret"),
            ("secret@bad..domain.example", "secret"),
            ("secret@xn--invalid---", "secret"),
        ];

        for (input, token) in cases {
            let parse_err = Address::parse(input).unwrap_err().to_string();
            assert!(
                !parse_err.contains(token),
                "Address::parse error leaked raw input token {token:?}: {parse_err}"
            );

            let ascii_err = Address::new(input).to_ascii().unwrap_err().to_string();
            assert!(
                !ascii_err.contains(token),
                "Address::to_ascii error leaked raw input token {token:?}: {ascii_err}"
            );
        }
    }

    #[test]
    fn test_parse_with_name_rejects_control_chars_in_display_name() {
        let err = Address::parse_with_name("Alice\r\nBcc: evil@example.com", "alice@example.com")
            .unwrap_err();
        assert!(matches!(err, MailError::BuildError(msg) if msg.contains("display name")));
    }

    #[test]
    fn test_formatted_ascii_rejects_control_chars() {
        let bad_name = Address::with_name("User\r\nBcc: evil@example.com", "user@example.com");
        let err = bad_name.formatted_ascii().unwrap_err();
        assert!(matches!(err, MailError::BuildError(msg) if msg.contains("display name")));

        let bad_email = Address::new("user@example.com\r\nBcc: evil@example.com");
        let err = bad_email.formatted_ascii().unwrap_err();
        assert!(matches!(err, MailError::InvalidAddress(_)));
    }

    #[test]
    fn test_formatted_rfc5322_strips_control_chars() {
        let bad_name = Address::with_name("Alice\r\nBcc: evil@example.com", "alice@example.com");
        let formatted = bad_name.formatted_rfc5322();
        assert!(!formatted.contains('\r'));
        assert!(!formatted.contains('\n'));
        assert_eq!(
            formatted,
            "\"AliceBcc: evil@example.com\" <alice@example.com>"
        );

        let only_ctrl_name = Address::with_name("\r\n\0", "alice@example.com");
        assert_eq!(only_ctrl_name.formatted_rfc5322(), "alice@example.com");

        let bad_email = Address::new("alice@example.com\r\nBcc: evil@example.com");
        let formatted = bad_email.formatted_rfc5322();
        assert!(!formatted.contains('\r'));
        assert!(!formatted.contains('\n'));
    }

    #[test]
    fn test_validate_checks_address_and_display_name() {
        assert!(
            Address::with_name("Alice", "alice@example.com")
                .validate()
                .is_ok()
        );
        assert!(
            Address::with_name("José", "user@例え.jp")
                .validate()
                .is_ok()
        );
        assert!(matches!(
            Address::new("user@").validate(),
            Err(MailError::InvalidAddress(_))
        ));
        assert!(matches!(
            Address::with_name("Alice\nEvil", "alice@example.com").validate(),
            Err(MailError::BuildError(_))
        ));
    }

    #[test]
    fn test_quoted_local_part_with_spaces_is_accepted() {
        let addr = Address::parse("\"first last\"@example.com").unwrap();
        assert_eq!(addr.email(), "\"first last\"@example.com");
        assert_eq!(addr.to_ascii().unwrap(), "\"first last\"@example.com");
        assert!(addr.validate().is_ok());

        let parsed: Address = "\"first last\"@example.com".parse().unwrap();
        assert_eq!(parsed.email(), "\"first last\"@example.com");

        let idn = Address::try_from("\"first last\"@例え.jp").unwrap();
        assert_eq!(idn.to_ascii().unwrap(), "\"first last\"@xn--r8jz45g.jp");

        // Control chars inside quoted local parts and whitespace in unquoted local/domain remain rejected
        assert!(matches!(
            Address::parse("\"first\r\nlast\"@example.com"),
            Err(MailError::InvalidAddress(_))
        ));
        assert!(matches!(
            Address::parse("first last@example.com"),
            Err(MailError::InvalidAddress(_))
        ));
        assert!(matches!(
            Address::parse("\"first last\"@ex ample.com"),
            Err(MailError::InvalidAddress(_))
        ));
    }

    #[test]
    fn test_invalid_dns_labels_rejected_on_both_ascii_and_idna_paths() {
        let overlong_label = format!("user@{}.com", "a".repeat(64));
        for invalid in [
            "user@ex_ample.com",
            "user@EX_AMPLE.COM",
            "user@foo_bar.example.com",
            "user@-example.com",
            "user@example-.com",
            "user@example..com",
            overlong_label.as_str(),
        ] {
            let err = Address::parse(invalid).unwrap_err();
            assert!(
                matches!(err, MailError::InvalidAddress(_)),
                "expected InvalidAddress for {invalid:?}, got {err:?}"
            );
            assert!(
                !err.to_string().contains("ex_ample"),
                "error leaked domain PII: {err}"
            );
            assert!(matches!(
                Address::new(invalid).to_ascii(),
                Err(MailError::InvalidAddress(_))
            ));
        }
    }

    #[test]
    fn test_smtp_address_literals_accepted_and_invalid_literals_rejected() {
        for valid in ["user@[127.0.0.1]", "user@[IPv6:2001:db8::1]"] {
            let addr = Address::parse(valid).unwrap();
            assert_eq!(addr.email(), valid);
            assert_eq!(addr.to_ascii().unwrap(), valid);
            assert!(addr.validate().is_ok());
        }

        for invalid in [
            "user@[not-an-ip]",
            "user@[127.0.0.1",
            "user@[例え.jp]",
            "user@[127.0.0.1\r\n]",
        ] {
            assert!(
                matches!(Address::parse(invalid), Err(MailError::InvalidAddress(_))),
                "expected InvalidAddress for {invalid:?}"
            );
            assert!(
                matches!(
                    Address::new(invalid).to_ascii(),
                    Err(MailError::InvalidAddress(_))
                ),
                "expected to_ascii InvalidAddress for {invalid:?}"
            );
        }
    }

    #[test]
    fn test_normalized_mailbox_key_follows_rfc5321_case_and_idna_rules() {
        // Plain lowercase ASCII takes the zero-allocation borrowed fast path
        let plain = Address::new("alice@example.com");
        let plain_key = plain.normalized_mailbox_key();
        assert!(matches!(plain_key, Cow::Borrowed("alice@example.com")));

        // Domain is ASCII case-insensitive, local part stays case-sensitive
        assert_eq!(
            Address::new("alice@Example.COM").normalized_mailbox_key(),
            "alice@example.com"
        );
        assert_eq!(
            Address::new("Alice@Example.COM").normalized_mailbox_key(),
            "Alice@example.com"
        );
        assert_ne!(
            Address::new("Alice@example.com").normalized_mailbox_key(),
            Address::new("alice@example.com").normalized_mailbox_key()
        );

        // IDN and Punycode (any case) normalize to the same mailbox key
        assert_eq!(
            Address::new("user@例え.jp").normalized_mailbox_key(),
            Address::new("user@xn--r8jz45g.jp").normalized_mailbox_key()
        );
        assert_eq!(
            Address::new("user@例え.jp").normalized_mailbox_key(),
            Address::new("user@XN--R8JZ45G.JP").normalized_mailbox_key()
        );
        assert_eq!(
            Address::new("user@MÜLLER.DE").normalized_mailbox_key(),
            Address::new("user@xn--mller-kva.de").normalized_mailbox_key()
        );
        assert_ne!(
            Address::new("User@例え.jp").normalized_mailbox_key(),
            Address::new("user@xn--r8jz45g.jp").normalized_mailbox_key()
        );

        // Address literals compare ASCII case-insensitively in the domain
        assert_eq!(
            Address::new("user@[IPv6:2001:DB8::1]").normalized_mailbox_key(),
            Address::new("user@[ipv6:2001:db8::1]").normalized_mailbox_key()
        );

        // Invalid unvalidated addresses never panic
        assert_eq!(
            Address::new("not-an-email").normalized_mailbox_key(),
            "not-an-email"
        );
        assert_eq!(
            Address::new("User@BAD..EXAMPLE.COM").normalized_mailbox_key(),
            "User@bad..example.com"
        );
    }

    #[test]
    fn test_quoted_local_part_with_at_symbol_is_accepted_and_normalized() {
        let ascii = Address::parse("\"team@ops\"@example.com").unwrap();
        assert_eq!(ascii.email(), "\"team@ops\"@example.com");
        assert_eq!(ascii.to_ascii().unwrap(), "\"team@ops\"@example.com");
        assert!(ascii.validate().is_ok());

        let parsed: Address = "\"team@ops\"@example.com".parse().unwrap();
        assert_eq!(parsed.email(), "\"team@ops\"@example.com");

        let upper = Address::parse("\"team@ops\"@Example.COM").unwrap();
        assert_eq!(upper.to_ascii().unwrap(), "\"team@ops\"@example.com");
        assert!(upper.validate().is_ok());

        let idn = Address::parse("\"team@ops\"@例え.jp").unwrap();
        assert_eq!(idn.to_ascii().unwrap(), "\"team@ops\"@xn--r8jz45g.jp");
        assert!(idn.validate().is_ok());

        let ip_literal = Address::parse("\"team@ops\"@[127.0.0.1]").unwrap();
        assert_eq!(ip_literal.to_ascii().unwrap(), "\"team@ops\"@[127.0.0.1]");
        assert!(ip_literal.validate().is_ok());

        assert_eq!(
            ascii.normalized_mailbox_key(),
            upper.normalized_mailbox_key()
        );
        assert_eq!(
            idn.normalized_mailbox_key(),
            Address::new("\"team@ops\"@xn--r8jz45g.jp").normalized_mailbox_key()
        );
        assert_ne!(
            Address::parse("\"Team@ops\"@example.com")
                .unwrap()
                .normalized_mailbox_key(),
            ascii.normalized_mailbox_key()
        );

        for invalid in [
            "team@ops@example.com",
            "\"team\"@ops@example.com",
            "\"team\"@\"ops\"@example.com",
            "\"team@ops\"@",
            "\"team@ops\"@bad..example.com",
            "\"team@ops\"@ex ample.com",
            "\"team\r\n@ops\"@example.com",
        ] {
            assert!(
                matches!(Address::parse(invalid), Err(MailError::InvalidAddress(_))),
                "expected InvalidAddress for {invalid:?}"
            );
            assert!(
                matches!(
                    Address::new(invalid).to_ascii(),
                    Err(MailError::InvalidAddress(_))
                ),
                "expected to_ascii InvalidAddress for {invalid:?}"
            );
        }
    }
}
