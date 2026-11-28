//! JMAP provider for sending emails via JMAP-compliant servers.
//!
//! This is a minimal JMAP client implementation for email submission only.
//! It works with any JMAP-compliant server including:
//!
//! - [Stalwart Mail Server](https://stalw.art/)
//! - [Fastmail](https://www.fastmail.com/)
//! - [Cyrus IMAP](https://www.cyrusimap.org/)
//!
//! # How It Works
//!
//! JMAP (JSON Meta Application Protocol) is a modern, stateless alternative
//! to IMAP/SMTP that uses JSON over HTTP. Sending an email requires:
//!
//! 1. Discover the session (GET `/.well-known/jmap`).
//! 2. Fetch the first submission identity (`Identity/get`) and the drafts mailbox (`Mailbox/get`).
//! 3. Create email in drafts (`Email/set`).
//! 4. Submit for delivery (`EmailSubmission/set`).
//!
//! The mailer reuses the identity and mailbox IDs until the session state changes
//! or the server rejects creation of the draft or submission. It rediscovers the
//! IDs on the next send without retrying the failed send.
//! Delivery fails if the server returns no submission identity.
//!
//! # JMAP Submission Workflow
//!
//! Per [RFC 8621 Section 4](https://www.rfc-editor.org/rfc/rfc8621#section-4),
//! emails in JMAP must belong to at least one mailbox at all times. This
//! provider follows the standard submission pattern:
//!
//! 1. Create the email in the user's drafts mailbox
//! 2. Submit via `EmailSubmission/set` with `onSuccessDestroyEmail`
//! 3. The server automatically deletes the draft after successful delivery
//!
//! This ensures spec compliance across all JMAP servers.
//!
//! # Custom Headers
//!
//! Per [RFC 8621 Section 4.6](https://www.rfc-editor.org/rfc/rfc8621#section-4.6),
//! `Email/set.create` forbids the `headers` array property, top-level
//! `header:Content-*` properties, and setting two properties representing the
//! same header field. Custom headers are emitted as
//! [RFC 8621 Section 4.1.3](https://www.rfc-editor.org/rfc/rfc8621#section-4.1.3)
//! per-header properties grouped ASCII case-insensitively (preserving first-seen
//! casing): single-occurrence headers use `header:<name>` and repeated headers
//! use `header:<name>:all` with values in insertion order. Per-name value order
//! is preserved, while cross-name interleaving order is controlled by the JMAP
//! server. Top-level `Content-*` custom headers, custom headers that collide
//! with emitted structured `Email` fields (`from`, `to`, `subject`, `cc`, `bcc`,
//! `replyTo`), and duplicate RFC 5322 / RFC 8621 singleton headers (`Date`,
//! `From`, `Sender`, `Reply-To`, `To`, `Cc`, `Bcc`, `Message-ID`,
//! `In-Reply-To`, `References`, `Subject`, `MIME-Version`) are rejected with
//! [`MailError::UnsupportedFeature`] before sending.
//!
//! # Example
//!
//! ```rust
//! # fn main() -> Result<(), missive::MailError> {
//! use missive::providers::JmapMailer;
//!
//! // Basic auth
//! let basic_mailer = JmapMailer::new("https://jmap.example.com")
//!     .credentials("username", "password")
//!     .build()?;
//!
//! // Bearer token (OAuth2)
//! let bearer_mailer = JmapMailer::new("https://jmap.example.com")
//!     .bearer_token("your-oauth-token")
//!     .build()?;
//! # let _ = (basic_mailer, bearer_mailer);
//! # Ok(())
//! # }
//! ```
//!
//! # Environment Variables
//!
//! ```bash
//! EMAIL_PROVIDER=jmap
//! JMAP_URL=https://jmap.example.com
//! JMAP_USERNAME=your-username
//! JMAP_PASSWORD=your-password
//! # Or use bearer token instead:
//! # JMAP_BEARER_TOKEN=your-oauth-token
//! ```

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock, RwLock};

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::address::Address;
use crate::email::{Email, PreparedEmail};
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

fn jmap_address(addr: &Address) -> Result<Value, MailError> {
    Ok(json!({
        "name": addr.name.clone(),
        "email": addr.to_ascii()?,
    }))
}

fn is_jmap_singleton_header(lower_name: &str) -> bool {
    matches!(
        lower_name,
        "date"
            | "from"
            | "sender"
            | "reply-to"
            | "to"
            | "cc"
            | "bcc"
            | "message-id"
            | "in-reply-to"
            | "references"
            | "subject"
            | "mime-version"
    )
}

fn validate_jmap_headers(email: &Email) -> Result<(), MailError> {
    if email.headers.is_empty() {
        return Ok(());
    }

    let recipients = email.deduplicated_recipients();
    let has_cc = !recipients.cc.is_empty();
    let has_bcc = !recipients.bcc.is_empty();
    let has_reply_to = !email.reply_to.is_empty();
    let mut seen_singletons: HashSet<String> = HashSet::new();

    for (name, _) in &email.headers {
        let lower = name.to_ascii_lowercase();
        if lower.starts_with("content-") {
            return Err(MailError::UnsupportedFeature(
                "JMAP does not support top-level Content-* custom headers".into(),
            ));
        }

        let collides_with_structured = matches!(lower.as_str(), "from" | "to" | "subject")
            || (has_cc && lower == "cc")
            || (has_bcc && lower == "bcc")
            || (has_reply_to && lower == "reply-to");
        if collides_with_structured {
            return Err(MailError::UnsupportedFeature(
                "JMAP custom header collides with structured Email field".into(),
            ));
        }

        if is_jmap_singleton_header(&lower) && !seen_singletons.insert(lower) {
            return Err(MailError::UnsupportedFeature(
                "JMAP does not support duplicate single-occurrence headers".into(),
            ));
        }
    }

    Ok(())
}

/// JMAP email provider.
///
/// A minimal JMAP client for email submission. Works with any
/// JMAP-compliant server (Stalwart, Fastmail, Cyrus, etc.).
#[must_use = "JmapMailer values should be delivered with or stored for later use"]
pub struct JmapMailer {
    session_url: String,
    auth: JmapAuth,
    client: super::HttpClient,
    session: RwLock<JmapSessionCache>,
}

impl std::fmt::Debug for JmapMailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JmapMailer")
            .field("session_url", &super::REDACTED)
            .field("auth", &self.auth)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
enum JmapAuth {
    Basic { username: String, password: String },
    Bearer { token: String },
}

impl std::fmt::Debug for JmapAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Basic { .. } => f
                .debug_struct("Basic")
                .field("username", &super::REDACTED)
                .field("password", &super::REDACTED)
                .finish(),
            Self::Bearer { .. } => f
                .debug_struct("Bearer")
                .field("token", &super::REDACTED)
                .finish(),
        }
    }
}

struct JmapSession {
    api_url: String,
    account_id: String,
    state: Option<String>,
    identity_id: OnceLock<String>,
    drafts_mailbox_id: OnceLock<String>,
}

#[derive(Default)]
struct JmapSessionCache {
    generation: u64,
    session: Option<Arc<JmapSession>>,
}

impl JmapSessionCache {
    fn install(&mut self, generation: u64, session: JmapSession) -> Option<Arc<JmapSession>> {
        if generation == self.generation {
            self.session.get_or_insert_with(|| Arc::new(session));
        }
        self.session.clone()
    }

    fn invalidate(&mut self, session: &Arc<JmapSession>) -> Result<(), MailError> {
        // Lookups can finish on a detached session, but must not invalidate its replacement.
        if self
            .session
            .as_ref()
            .is_some_and(|cached| Arc::ptr_eq(cached, session))
        {
            self.generation = self
                .generation
                .checked_add(1)
                .ok_or_else(|| MailError::provider("jmap", "Session cache generation exhausted"))?;
            self.session = None;
        }
        Ok(())
    }
}

impl JmapMailer {
    /// Create a new JMAP mailer builder.
    ///
    /// The URL should be either:
    /// - The JMAP session URL directly (e.g., `https://jmap.example.com/session`)
    /// - The server base URL (will append `/.well-known/jmap`)
    #[expect(
        clippy::new_ret_no_self,
        reason = "JmapMailer::new returns JmapBuilder as part of the public builder API"
    )]
    pub fn new(url: &str) -> JmapBuilder {
        // Normalize URL to session endpoint
        let session_url = if url.ends_with("/session") || url.contains("/.well-known/jmap") {
            url.to_string()
        } else {
            format!("{}/.well-known/jmap", url.trim_end_matches('/'))
        };

        JmapBuilder {
            session_url,
            auth: None,
            client: None,
            test_session: None,
        }
    }

    /// Fetch or return cached JMAP session.
    async fn get_session(&self) -> Result<Arc<JmapSession>, MailError> {
        let generation = {
            let cache = self
                .session
                .read()
                .map_err(|_| MailError::provider("jmap", "Session cache lock poisoned"))?;
            if let Some(session) = &cache.session {
                return Ok(session.clone());
            }
            cache.generation
        };

        let session = self.fetch_session().await?;
        self.session
            .write()
            .map_err(|_| MailError::provider("jmap", "Session cache lock poisoned"))?
            .install(generation, session)
            .ok_or_else(|| {
                MailError::provider(
                    "jmap",
                    "Session cache changed during discovery; retry delivery",
                )
            })
    }

    fn invalidate_session(&self, session: &Arc<JmapSession>) -> Result<(), MailError> {
        self.session
            .write()
            .map_err(|_| MailError::provider("jmap", "Session cache lock poisoned"))?
            .invalidate(session)
    }

    async fn read_method_response(
        &self,
        session: &Arc<JmapSession>,
        response: reqwest::Response,
    ) -> Result<JmapResponse, MailError> {
        let response: JmapResponse = super::read_bounded_json(response, "jmap").await?;
        if let (Some(expected), Some(actual)) = (&session.state, &response.session_state)
            && expected != actual
        {
            self.invalidate_session(session)?;
        }
        Ok(response)
    }

    /// Fetch JMAP session from server.
    async fn fetch_session(&self) -> Result<JmapSession, MailError> {
        let req = self.apply_auth(self.client.get(&self.session_url));
        let response = req.send().await?;

        if !response.status().is_success() {
            return Err(MailError::provider_with_status(
                "jmap",
                format!("Session discovery failed: {}", response.status()),
                response.status().as_u16(),
            ));
        }

        let session: JmapSessionResponse = super::read_bounded_json(response, "jmap").await?;

        // Get the primary account ID
        let account_id = session
            .primary_accounts
            .get("urn:ietf:params:jmap:mail")
            .or_else(|| {
                session
                    .primary_accounts
                    .get("urn:ietf:params:jmap:submission")
            })
            .or_else(|| session.accounts.keys().next())
            .ok_or_else(|| MailError::Configuration("No JMAP mail account found".into()))?
            .clone();

        Ok(JmapSession {
            api_url: session.api_url,
            account_id,
            state: session.state,
            identity_id: OnceLock::new(),
            drafts_mailbox_id: OnceLock::new(),
        })
    }

    /// Apply authentication to a request.
    fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.auth {
            JmapAuth::Basic { username, password } => req.basic_auth(username, Some(password)),
            JmapAuth::Bearer { token } => req.bearer_auth(token),
        }
    }

    /// Fetch the first submission identity if not cached.
    async fn get_identity_id<'a>(
        &self,
        session: &'a Arc<JmapSession>,
    ) -> Result<&'a str, MailError> {
        if let Some(id) = session.identity_id.get() {
            return Ok(id);
        }

        // Fetch identities from server
        let request = JmapRequest {
            using: vec![
                "urn:ietf:params:jmap:core".into(),
                "urn:ietf:params:jmap:submission".into(),
            ],
            method_calls: vec![(
                "Identity/get".into(),
                json!({
                    "accountId": session.account_id,
                }),
                "i0".into(),
            )],
        };

        let req = self.apply_auth(self.client.post(&session.api_url));
        let response = req.json(&request).send().await?;

        if !response.status().is_success() {
            return Err(MailError::provider_with_status(
                "jmap",
                "Failed to fetch identities",
                response.status().as_u16(),
            ));
        }

        let jmap_response = self.read_method_response(session, response).await?;

        let mut identity_id = None;
        for (method, result, _) in &jmap_response.method_responses {
            if method == "error" {
                return Err(match known_jmap_method_error(result["type"].as_str()) {
                    Some(code) => MailError::provider_with_code(
                        "jmap",
                        code,
                        format!("Identity/get failed: {code}"),
                        None,
                    ),
                    None => MailError::provider("jmap", "Identity/get failed"),
                });
            }
            if method == "Identity/get" {
                identity_id = result["list"]
                    .as_array()
                    .and_then(|list| list.first())
                    .and_then(|identity| identity["id"].as_str());
            }
        }

        // Account IDs are not identity IDs; submission requires a real identity.
        let id = identity_id
            .filter(|id| !id.is_empty())
            .ok_or_else(|| MailError::provider("jmap", "Identity/get returned no identity"))?;
        Ok(session.identity_id.get_or_init(|| id.to_owned()))
    }

    /// Fetch drafts mailbox ID if not cached.
    ///
    /// Per RFC 8621, emails must belong to at least one mailbox. We use the
    /// drafts mailbox for outgoing emails, falling back to inbox if drafts
    /// doesn't exist. The email is automatically destroyed after successful
    /// submission via `onSuccessDestroyEmail`.
    async fn get_drafts_mailbox_id<'a>(
        &self,
        session: &'a Arc<JmapSession>,
    ) -> Result<&'a str, MailError> {
        if let Some(id) = session.drafts_mailbox_id.get() {
            return Ok(id);
        }

        // Fetch mailboxes from server
        let request = JmapRequest {
            using: vec![
                "urn:ietf:params:jmap:core".into(),
                "urn:ietf:params:jmap:mail".into(),
            ],
            method_calls: vec![(
                "Mailbox/get".into(),
                json!({
                    "accountId": session.account_id,
                }),
                "m0".into(),
            )],
        };

        let req = self.apply_auth(self.client.post(&session.api_url));
        let response = req.json(&request).send().await?;

        if !response.status().is_success() {
            return Err(MailError::provider_with_status(
                "jmap",
                "Failed to fetch mailboxes",
                response.status().as_u16(),
            ));
        }

        let jmap_response = self.read_method_response(session, response).await?;

        // Find drafts mailbox (role = "drafts") or fall back to first mailbox
        for (method, result, _) in jmap_response.method_responses {
            if method == "Mailbox/get"
                && let Some(list) = result.get("list").and_then(|l| l.as_array())
            {
                let find_by_role = |role| {
                    list.iter()
                        .filter(|mailbox| mailbox["role"].as_str() == Some(role))
                        .filter_map(|mailbox| mailbox["id"].as_str())
                        .find(|id| !id.is_empty())
                };
                if let Some(id) = find_by_role("drafts")
                    .or_else(|| find_by_role("inbox"))
                    .or_else(|| {
                        list.first()
                            .and_then(|mailbox| mailbox["id"].as_str())
                            .filter(|id| !id.is_empty())
                    })
                {
                    return Ok(session.drafts_mailbox_id.get_or_init(|| id.to_owned()));
                }
            }
        }

        Err(MailError::Configuration("No mailboxes found".into()))
    }

    /// Build the JMAP Email object from our Email struct.
    async fn build_email_object(
        &self,
        email: &Email,
        mailbox_id: &str,
    ) -> Result<Value, MailError> {
        let from = email.from.as_ref().ok_or(MailError::MissingField("from"))?;

        if email.to.is_empty() {
            return Err(MailError::MissingField("to"));
        }

        validate_jmap_headers(email)?;

        let recipients = email.deduplicated_recipients();

        // Build address objects
        let from_addrs: Vec<Value> = vec![jmap_address(from)?];

        let to_addrs: Vec<Value> = recipients
            .to
            .into_iter()
            .map(jmap_address)
            .collect::<Result<_, _>>()?;

        let cc_addrs = super::map_optional_addresses(&recipients.cc, jmap_address)?;
        let bcc_addrs = super::map_optional_addresses(&recipients.bcc, jmap_address)?;

        let reply_to: Option<Vec<Value>> = if email.reply_to.is_empty() {
            None
        } else {
            Some(
                email
                    .reply_to
                    .iter()
                    .map(jmap_address)
                    .collect::<Result<_, _>>()?,
            )
        };

        // Build body parts
        let mut body_values: HashMap<String, Value> = HashMap::new();
        let mut text_body: Vec<Value> = vec![];
        let mut html_body: Vec<Value> = vec![];

        if let Some(ref text) = email.text_body {
            body_values.insert(
                "text".into(),
                json!({
                    "value": text,
                    "isEncodingProblem": false,
                    "isTruncated": false,
                }),
            );
            text_body.push(json!({
                "partId": "text",
                "type": "text/plain",
            }));
        }

        if let Some(ref html) = email.html_body {
            body_values.insert(
                "html".into(),
                json!({
                    "value": html,
                    "isEncodingProblem": false,
                    "isTruncated": false,
                }),
            );
            html_body.push(json!({
                "partId": "html",
                "type": "text/html",
            }));
        }

        // Build attachments
        let attachments: Option<Vec<Value>> = if email.attachments.is_empty() {
            None
        } else {
            let mut attachments = Vec::with_capacity(email.attachments.len());
            for (i, a) in email.attachments.iter().enumerate() {
                let part_id = format!("att{}", i);
                body_values.insert(
                    part_id.clone(),
                    json!({
                        "value": a.base64_data_async().await?,
                        "isEncodingProblem": false,
                        "isTruncated": false,
                    }),
                );
                let mut att = json!({
                    "partId": part_id,
                    "type": a.content_type,
                    "name": a.filename,
                    "disposition": if a.is_inline() { "inline" } else { "attachment" },
                });
                if let Some(ref cid) = a.content_id {
                    att["cid"] = json!(cid);
                }
                attachments.push(att);
            }
            Some(attachments)
        };

        // Group custom headers by ASCII case-insensitive name (preserving
        // first-seen casing and same-name insertion order) for RFC 8621
        // Section 4.1.3 `header:<name>` / `header:<name>:all` properties.
        // RFC 8621 Section 4.6 forbids the `headers` property in Email/set.create.
        let mut grouped_headers: Vec<(&str, Vec<&str>)> = Vec::new();
        let mut group_indices: HashMap<String, usize> = HashMap::new();
        for (name, value) in &email.headers {
            let key = name.to_ascii_lowercase();
            if let Some(&idx) = group_indices.get(&key) {
                grouped_headers[idx].1.push(value.as_str());
            } else {
                let idx = grouped_headers.len();
                group_indices.insert(key, idx);
                grouped_headers.push((name.as_str(), vec![value.as_str()]));
            }
        }

        let mut email_obj = json!({
            "mailboxIds": { mailbox_id: true },
            "from": from_addrs,
            "to": to_addrs,
            "subject": email.subject,
            "bodyValues": body_values,
        });

        // Add optional fields
        if !text_body.is_empty() {
            email_obj["textBody"] = json!(text_body);
        }
        if !html_body.is_empty() {
            email_obj["htmlBody"] = json!(html_body);
        }
        if let Some(cc) = cc_addrs {
            email_obj["cc"] = json!(cc);
        }
        if let Some(bcc) = bcc_addrs {
            email_obj["bcc"] = json!(bcc);
        }
        if let Some(rt) = reply_to {
            email_obj["replyTo"] = json!(rt);
        }
        if let Some(atts) = attachments {
            email_obj["attachments"] = json!(atts);
        }
        for (name, values) in grouped_headers {
            if values.len() == 1 {
                email_obj[format!("header:{name}")] = json!(values[0]);
            } else {
                email_obj[format!("header:{name}:all")] = json!(values);
            }
        }

        // Mark for sending without saving to mailbox
        email_obj["keywords"] = json!({ "$draft": true });

        Ok(email_obj)
    }
}

/// Builder for JmapMailer.
#[must_use = "JmapBuilder configuration methods return a modified builder; chain or assign the returned value"]
pub struct JmapBuilder {
    session_url: String,
    auth: Option<JmapAuth>,
    client: Option<Client>,
    /// Pre-configured session for testing (bypasses session discovery)
    test_session: Option<(String, String, Option<String>)>, // (api_url, account_id, drafts_mailbox_id)
}

impl std::fmt::Debug for JmapBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JmapBuilder")
            .field("session_url", &super::REDACTED)
            .field("auth", &self.auth)
            .field("has_custom_client", &self.client.is_some())
            .field("has_test_session", &self.test_session.is_some())
            .finish()
    }
}

impl JmapBuilder {
    /// Set basic authentication credentials.
    pub fn credentials(mut self, username: &str, password: &str) -> Self {
        self.auth = Some(JmapAuth::Basic {
            username: username.to_string(),
            password: password.to_string(),
        });
        self
    }

    /// Set bearer token authentication (OAuth2).
    pub fn bearer_token(mut self, token: &str) -> Self {
        self.auth = Some(JmapAuth::Bearer {
            token: token.to_string(),
        });
        self
    }

    /// Use a custom reqwest client.
    pub fn client(mut self, client: Client) -> Self {
        self.client = Some(client);
        self
    }

    /// Set a pre-configured session for testing (bypasses session discovery).
    ///
    /// This is useful for unit tests where you want to mock the JMAP API
    /// without needing to mock the session discovery endpoint.
    #[doc(hidden)]
    pub fn test_session(mut self, api_url: &str, account_id: &str) -> Self {
        self.test_session = Some((api_url.to_string(), account_id.to_string(), None));
        self
    }

    /// Set a pre-configured session with drafts mailbox for testing.
    #[doc(hidden)]
    pub fn test_session_with_mailbox(
        mut self,
        api_url: &str,
        account_id: &str,
        drafts_mailbox_id: &str,
    ) -> Self {
        self.test_session = Some((
            api_url.to_string(),
            account_id.to_string(),
            Some(drafts_mailbox_id.to_string()),
        ));
        self
    }

    /// Build the JMAP mailer.
    ///
    /// # Errors
    ///
    /// Returns [`MailError::Configuration`] if authentication is missing or empty.
    pub fn build(self) -> Result<JmapMailer, MailError> {
        let auth = self
            .auth
            .filter(|auth| match auth {
                JmapAuth::Basic { username, password } => {
                    !username.is_empty() && !password.is_empty()
                }
                JmapAuth::Bearer { token } => !token.trim().is_empty(),
            })
            .ok_or_else(|| {
                MailError::Configuration(
                    "JMAP requires a bearer token or both a username and password".into(),
                )
            })?;

        let session = self
            .test_session
            .map(|(api_url, account_id, drafts_mailbox_id)| {
                Arc::new(JmapSession {
                    api_url,
                    account_id,
                    state: None,
                    identity_id: OnceLock::from("default".to_string()),
                    drafts_mailbox_id: drafts_mailbox_id.map(OnceLock::from).unwrap_or_default(),
                })
            });

        Ok(JmapMailer {
            session_url: self.session_url,
            auth,
            client: self
                .client
                .map(Into::into)
                .unwrap_or_else(super::default_http_client),
            session: RwLock::new(JmapSessionCache {
                session,
                ..JmapSessionCache::default()
            }),
        })
    }
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for JmapMailer {
    fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
        PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
        for email in emails {
            validate_jmap_headers(email.as_email())?;
        }
        Ok(())
    }

    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let raw = email.as_email();
        validate_jmap_headers(raw)?;
        // Get session info
        let session = self.get_session().await?;
        let identity_id = self.get_identity_id(&session).await?;
        let mailbox_id = self.get_drafts_mailbox_id(&session).await?;

        // Build email object
        let email_obj = self.build_email_object(raw, mailbox_id).await?;

        // Build JMAP request with Email/set and EmailSubmission/set
        let request = JmapRequest {
            using: vec![
                "urn:ietf:params:jmap:core".into(),
                "urn:ietf:params:jmap:mail".into(),
                "urn:ietf:params:jmap:submission".into(),
            ],
            method_calls: vec![
                // First create the email
                (
                    "Email/set".into(),
                    json!({
                        "accountId": session.account_id,
                        "create": {
                            "draft": email_obj,
                        },
                    }),
                    "e0".into(),
                ),
                // Then submit it for delivery
                (
                    "EmailSubmission/set".into(),
                    json!({
                        "accountId": session.account_id,
                        "create": {
                            "sub": {
                                "emailId": "#draft",
                                "identityId": identity_id,
                            },
                        },
                        "onSuccessDestroyEmail": ["#sub"],
                    }),
                    "s0".into(),
                ),
            ],
        };

        // Send request
        let req = self.apply_auth(self.client.post(&session.api_url));
        let response = req.json(&request).send().await?;

        let status = response.status();

        if !status.is_success() {
            let bytes = super::read_bounded_bytes(response, "jmap").await?;
            return Err(parse_jmap_http_error(&bytes, status.as_u16()));
        }

        let jmap_response = self.read_method_response(&session, response).await?;

        let mut first_error = None;
        let mut invalidate_cache = false;
        for (method, result, call_id) in &jmap_response.method_responses {
            if matches!(method.as_str(), "Email/set" | "EmailSubmission/set") {
                if let Some(error) = result["notCreated"]
                    .as_object()
                    .and_then(|errors| errors.values().next())
                {
                    // A removed mailbox or identity need not change the session state.
                    invalidate_cache = true;
                    first_error.get_or_insert((error, "creation failed"));
                }
            } else if method == "error" {
                first_error.get_or_insert((result, "method error"));
                let id_property = match call_id.as_str() {
                    "e0" => Some("mailboxIds"),
                    "s0" => Some("identityId"),
                    _ => None,
                };
                if let (Some(id_property), Some(properties)) =
                    (id_property, result["properties"].as_array())
                    && properties
                        .iter()
                        .any(|property| property.as_str() == Some(id_property))
                {
                    invalidate_cache = true;
                }
            }
        }

        if invalidate_cache {
            self.invalidate_session(&session)?;
        }
        if let Some((error, fallback_message)) = first_error {
            return Err(match known_jmap_method_error(error["type"].as_str()) {
                Some(code) => MailError::provider_with_code(
                    "jmap",
                    code,
                    format!("{code}: {fallback_message}"),
                    None,
                ),
                None => MailError::provider("jmap", fallback_message),
            });
        }

        let submission_id = jmap_response
            .method_responses
            .iter()
            .find(|(method, _, _)| method == "EmailSubmission/set")
            .and_then(|(_, result, _)| result.pointer("/created/sub/id"))
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| {
                MailError::provider(
                    "jmap",
                    "EmailSubmission/set returned no created submission ID",
                )
            })?;

        Ok(DeliveryResult::with_response(
            submission_id,
            json!({ "provider": "jmap" }),
        ))
    }

    fn provider_name(&self) -> &'static str {
        "jmap"
    }
}

// ============================================================================
// JMAP Protocol Types
// ============================================================================

fn known_jmap_problem_type(raw: Option<&str>) -> Option<&'static str> {
    match raw?.trim() {
        "urn:ietf:params:jmap:error:unknownCapability" => {
            Some("urn:ietf:params:jmap:error:unknownCapability")
        }
        "urn:ietf:params:jmap:error:notJSON" => Some("urn:ietf:params:jmap:error:notJSON"),
        "urn:ietf:params:jmap:error:notRequest" => Some("urn:ietf:params:jmap:error:notRequest"),
        "urn:ietf:params:jmap:error:limit" => Some("urn:ietf:params:jmap:error:limit"),
        _ => None,
    }
}

fn known_jmap_method_error(raw: Option<&str>) -> Option<&'static str> {
    match raw?.trim() {
        // RFC 8620 Section 3.6.2 MethodError types
        "serverUnavailable" => Some("serverUnavailable"),
        "serverFail" => Some("serverFail"),
        "serverPartialFail" => Some("serverPartialFail"),
        "unknownMethod" => Some("unknownMethod"),
        "invalidArguments" => Some("invalidArguments"),
        "invalidResultReference" => Some("invalidResultReference"),
        "forbidden" => Some("forbidden"),
        "accountNotFound" => Some("accountNotFound"),
        "accountNotSupportedByMethod" => Some("accountNotSupportedByMethod"),
        "accountReadOnly" => Some("accountReadOnly"),
        "requestTooLarge" => Some("requestTooLarge"),
        "cannotCalculateChanges" => Some("cannotCalculateChanges"),
        "stateMismatch" => Some("stateMismatch"),
        "anchorNotFound" => Some("anchorNotFound"),
        "unsupportedSort" => Some("unsupportedSort"),
        "unsupportedFilter" => Some("unsupportedFilter"),
        "tooManyChanges" => Some("tooManyChanges"),
        "fromAccountNotFound" => Some("fromAccountNotFound"),
        "fromAccountNotSupportedByMethod" => Some("fromAccountNotSupportedByMethod"),
        // RFC 8620 Section 5.3 & RFC 8621 Section 4/7 SetError types
        "overQuota" => Some("overQuota"),
        "tooLarge" => Some("tooLarge"),
        "rateLimit" => Some("rateLimit"),
        "notFound" => Some("notFound"),
        "invalidProperties" => Some("invalidProperties"),
        "singleton" => Some("singleton"),
        "alreadyExists" => Some("alreadyExists"),
        "invalidPatch" => Some("invalidPatch"),
        "willDestroy" => Some("willDestroy"),
        "mailboxHasChild" => Some("mailboxHasChild"),
        "mailboxHasEmail" => Some("mailboxHasEmail"),
        "blobNotFound" => Some("blobNotFound"),
        "tooManyKeywords" => Some("tooManyKeywords"),
        "tooManyMailboxes" => Some("tooManyMailboxes"),
        "invalidEmail" => Some("invalidEmail"),
        "tooManyRecipients" => Some("tooManyRecipients"),
        "noRecipients" => Some("noRecipients"),
        "invalidRecipients" => Some("invalidRecipients"),
        "forbiddenMailFrom" => Some("forbiddenMailFrom"),
        "forbiddenFrom" => Some("forbiddenFrom"),
        "forbiddenToSend" => Some("forbiddenToSend"),
        "cannotUnsend" => Some("cannotUnsend"),
        _ => None,
    }
}

fn parse_jmap_http_error(bytes: &[u8], status_code: u16) -> MailError {
    let Ok(problem) = serde_json::from_slice::<JmapProblemDetails>(bytes) else {
        return super::unparseable_json_error("jmap", status_code);
    };

    match known_jmap_problem_type(problem.problem_type.as_deref()) {
        Some(code) => MailError::provider_with_code(
            "jmap",
            code,
            format!("[{code}] JMAP request failed (HTTP {status_code})"),
            Some(status_code),
        ),
        None => MailError::provider_with_status(
            "jmap",
            format!("JMAP request failed (HTTP {status_code})"),
            status_code,
        ),
    }
}

#[derive(Debug, Deserialize)]
struct JmapProblemDetails {
    #[serde(default, rename = "type")]
    problem_type: Option<String>,
}

#[derive(Debug, Serialize)]
struct JmapRequest {
    using: Vec<String>,
    #[serde(rename = "methodCalls")]
    method_calls: Vec<(String, Value, String)>,
}

#[derive(Debug, Deserialize)]
struct JmapResponse {
    #[serde(rename = "methodResponses")]
    method_responses: Vec<(String, Value, String)>,
    #[serde(rename = "sessionState")]
    session_state: Option<String>,
}

#[derive(Debug, Deserialize)]
struct JmapSessionResponse {
    #[serde(rename = "apiUrl")]
    api_url: String,
    accounts: HashMap<String, Value>,
    #[serde(rename = "primaryAccounts", default)]
    primary_accounts: HashMap<String, String>,
    state: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_discovery_cannot_install_after_invalidation() {
        let mut cache = JmapSessionCache::default();
        let session = || JmapSession {
            api_url: "https://jmap.example.com/api".into(),
            account_id: "account".into(),
            state: None,
            identity_id: OnceLock::new(),
            drafts_mailbox_id: OnceLock::new(),
        };
        let generation = cache.generation;
        let old = cache.install(generation, session()).unwrap();
        cache.invalidate(&old).unwrap();

        assert_eq!(cache.generation, generation + 1);
        assert!(cache.install(generation, session()).is_none());
        let fresh = cache.install(cache.generation, session()).unwrap();
        assert!(Arc::ptr_eq(
            &fresh,
            &cache.install(generation, session()).unwrap()
        ));
        cache.invalidate(&old).unwrap();
        assert!(Arc::ptr_eq(&fresh, cache.session.as_ref().unwrap()));
    }
}
