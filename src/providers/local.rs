//! Local mailer for development and testing.
//!
//! Stores emails in memory for viewing via the mailbox preview UI or for
//! programmatic assertions in tests.
//!
//! # Development Usage
//!
//! ```rust,no_run
//! # #[cfg(feature = "preview")]
//! # fn example() -> std::io::Result<()> {
//! use missive::providers::LocalMailer;
//! use missive::preview::PreviewServer;
//!
//! let mailer = LocalMailer::new();
//! let storage = mailer.storage();
//!
//! // Start the standalone preview server
//! let handle = PreviewServer::new("127.0.0.1:3025", storage)?.spawn();
//! # handle.shutdown()?;
//! # Ok(())
//! # }
//! ```
//!
//! # Testing Usage
//!
//! ```rust
//! use missive::{Email, EmailClient};
//! use missive::providers::LocalMailer;
//! use missive::testing::*;
//!
//! # tokio::runtime::Builder::new_current_thread()
//! #     .enable_all()
//! #     .build()
//! #     .unwrap()
//! #     .block_on(async {
//! let mailer = LocalMailer::new();
//! let client = EmailClient::new(mailer.clone())
//!     .with_default_from("noreply@example.com");
//!
//! let email = Email::new()
//!     .to("user@example.com")
//!     .subject("Welcome!");
//! client.deliver(email).await.unwrap();
//!
//! // Assertions
//! assert_email_sent(&mailer);
//! assert_email_to(&mailer, "user@example.com");
//! assert_email_subject_contains(&mailer, "Welcome");
//! # });
//! ```

use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use async_trait::async_trait;

use crate::email::{Email, PreparedEmail};
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};
use crate::storage::{MemoryStorage, Storage, StoredEmail};

/// Local mailer that stores emails in memory.
///
/// Use for:
/// - **Development**: View emails via the [preview UI](crate::preview)
/// - **Testing**: Assert on sent emails with [testing helpers](crate::testing)
#[derive(Clone)]
#[must_use = "LocalMailer values should be delivered with or stored for later use"]
pub struct LocalMailer {
    storage: Arc<MemoryStorage>,
    /// If set, deliver() will return this error (for testing error paths).
    fail_with: Arc<RwLock<Option<String>>>,
}

impl std::fmt::Debug for LocalMailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let has_failure = self.fail_with.read().ok().is_some_and(|g| g.is_some());
        f.debug_struct("LocalMailer")
            .field("stored_emails", &self.storage.len_if_unpoisoned())
            .field("has_failure", &has_failure)
            .finish()
    }
}

fn read_lock<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read()
        .unwrap_or_else(|_| panic!("local mailer lock poisoned"))
}

fn write_lock<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(|_| panic!("local mailer lock poisoned"))
}

impl LocalMailer {
    /// Create a new local mailer with fresh storage.
    pub fn new() -> Self {
        Self::with_storage(MemoryStorage::shared())
    }

    /// Create a local mailer with existing storage.
    ///
    /// Useful for sharing storage between mailer and preview UI.
    pub fn with_storage(storage: Arc<MemoryStorage>) -> Self {
        Self {
            storage,
            fail_with: Arc::default(),
        }
    }

    // =========================================================================
    // Storage Access (for preview UI)
    // =========================================================================

    /// Get a reference to the underlying storage.
    ///
    /// Use this to share storage with the mailbox preview router.
    pub fn storage(&self) -> Arc<MemoryStorage> {
        Arc::clone(&self.storage)
    }

    // =========================================================================
    // Failure Simulation (for testing)
    // =========================================================================

    /// Configure the mailer to fail with an error message.
    ///
    /// Useful for testing error handling paths. Clones share the failure state.
    ///
    /// ```rust
    /// use missive::{Email, EmailClient};
    /// use missive::providers::LocalMailer;
    ///
    /// # tokio::runtime::Builder::new_current_thread()
    /// #     .enable_all()
    /// #     .build()
    /// #     .unwrap()
    /// #     .block_on(async {
    /// let mailer = LocalMailer::new();
    /// mailer.set_failure("SMTP connection refused");
    ///
    /// let client = EmailClient::new(mailer)
    ///     .with_default_from("noreply@example.com");
    /// let email = Email::new()
    ///     .to("user@example.com")
    ///     .subject("Test");
    ///
    /// let result = client.deliver(email).await;
    /// assert!(result.is_err());
    /// # });
    /// ```
    pub fn set_failure(&self, message: impl Into<String>) {
        let message = message.into();
        *write_lock(&self.fail_with) = Some(message);
    }

    /// Clear the failure state.
    pub fn clear_failure(&self) {
        *write_lock(&self.fail_with) = None;
    }

    // =========================================================================
    // Email Access (for testing assertions)
    // =========================================================================

    /// Get all captured emails (newest first).
    pub fn emails(&self) -> Vec<StoredEmail> {
        self.storage.all()
    }

    /// Get the most recently sent email.
    pub fn last_email(&self) -> Option<StoredEmail> {
        self.storage.last()
    }

    /// Get the count of sent emails.
    pub fn email_count(&self) -> usize {
        self.storage.count()
    }

    /// Clear all captured emails.
    pub fn clear(&self) {
        self.storage.clear();
    }

    /// Remove and return all captured emails.
    ///
    /// Useful for multi-phase tests where you want to check emails
    /// from one phase without them affecting assertions in the next.
    pub fn flush(&self) -> Vec<StoredEmail> {
        self.storage.flush()
    }

    /// Check if any email was sent.
    pub fn has_emails(&self) -> bool {
        self.storage.count() > 0
    }

    // =========================================================================
    // Query Helpers (for testing)
    // =========================================================================

    /// Check if an email was sent to a specific address.
    pub fn sent_to(&self, email: &str) -> bool {
        self.storage.any(|message| {
            message
                .to
                .iter()
                .any(|addr| addr.email.eq_ignore_ascii_case(email))
        })
    }

    /// Check if an email with matching subject was sent.
    pub fn sent_with_subject(&self, subject: &str) -> bool {
        self.storage.any(|message| message.subject == subject)
    }

    /// Check if an email with subject containing text was sent.
    pub fn sent_with_subject_containing(&self, text: &str) -> bool {
        self.storage.any(|message| message.subject.contains(text))
    }

    /// Find emails matching a predicate.
    pub fn find_emails<F>(&self, predicate: F) -> Vec<StoredEmail>
    where
        F: Fn(&Email) -> bool,
    {
        self.storage
            .snapshot()
            .into_iter()
            .filter(|stored| predicate(&stored.email))
            .map(Arc::unwrap_or_clone)
            .collect()
    }
}

impl Default for LocalMailer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for LocalMailer {
    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;

        // Check for configured failure
        if let Some(ref message) = *read_lock(&self.fail_with) {
            return Err(MailError::SendError(message.clone()));
        }

        let message_id = self.storage.push(email.as_email().clone());
        Ok(DeliveryResult::new(message_id))
    }

    fn provider_name(&self) -> &'static str {
        "local"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_email(subject: &str) -> Email {
        Email::new()
            .from("sender@example.com")
            .to("recipient@example.com")
            .subject(subject)
    }

    #[tokio::test]
    async fn test_local_mailer() {
        let mailer = LocalMailer::new();

        let email = Email::new()
            .from("sender@example.com")
            .to("recipient@example.com")
            .subject("Test Email")
            .text_body("Hello!");

        let result = mailer.deliver(&email).await.unwrap();
        assert!(!result.message_id.is_empty());

        // Verify stored
        let storage = mailer.storage();
        assert_eq!(storage.count(), 1);

        let stored = storage.get(&result.message_id).unwrap();
        assert_eq!(stored.email.subject, "Test Email");
    }

    #[tokio::test]
    async fn test_shared_storage() {
        let storage = MemoryStorage::shared();
        let mailer = LocalMailer::with_storage(Arc::clone(&storage));

        let email = valid_email("Shared Test");
        mailer.deliver(&email).await.unwrap();

        // Storage is shared
        assert_eq!(storage.count(), 1);
        assert_eq!(mailer.storage().count(), 1);
    }

    #[tokio::test]
    async fn test_captures_emails() {
        let mailer = LocalMailer::new();

        let email = Email::new()
            .from("sender@example.com")
            .to("recipient@example.com")
            .subject("Test Subject");

        mailer.deliver(&email).await.unwrap();

        assert!(mailer.has_emails());
        assert_eq!(mailer.email_count(), 1);
        assert!(mailer.sent_to("recipient@example.com"));
        assert!(mailer.sent_with_subject("Test Subject"));
        assert!(mailer.sent_with_subject_containing("Subject"));
    }

    #[tokio::test]
    async fn test_can_fail() {
        let mailer = LocalMailer::new();
        mailer.set_failure("Simulated failure");

        let email = valid_email("Test");
        let result = mailer.deliver(&email).await;

        assert!(result.is_err());
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("Simulated failure")
        );

        // Clear failure and try again
        mailer.clear_failure();
        let result = mailer.deliver(&email).await;
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn clone_shares_failure_state_with_client() {
        let mailer = LocalMailer::new();
        let client = crate::EmailClient::new(mailer.clone());

        mailer.set_failure("Simulated failure");
        let error = client.deliver(valid_email("Test")).await.unwrap_err();
        assert!(matches!(error, MailError::SendError(message) if message == "Simulated failure"));
        assert_eq!(mailer.email_count(), 0);

        mailer.clone().clear_failure();
        let result = client.deliver(valid_email("Test")).await.unwrap();
        assert_eq!(mailer.last_email().unwrap().id, result.message_id);
    }

    #[test]
    fn find_emails_allows_predicate_to_modify_storage() {
        let mailer = LocalMailer::new();
        mailer.storage().push(Email::new().subject("Test"));

        let matches = mailer.find_emails(|_| {
            mailer.clear();
            true
        });

        assert_eq!(matches.len(), 1);
        assert_eq!(mailer.email_count(), 0);
    }

    #[tokio::test]
    async fn test_find_emails() {
        let mailer = LocalMailer::new();

        mailer
            .deliver(
                &Email::new()
                    .from("sender@example.com")
                    .to("a@example.com")
                    .subject("Welcome"),
            )
            .await
            .unwrap();

        mailer
            .deliver(
                &Email::new()
                    .from("sender@example.com")
                    .to("b@example.com")
                    .subject("Goodbye"),
            )
            .await
            .unwrap();

        let welcome_emails = mailer.find_emails(|e| e.subject.contains("Welcome"));
        assert_eq!(welcome_emails.len(), 1);
        assert!(
            welcome_emails[0]
                .email
                .to
                .iter()
                .any(|a| a.email == "a@example.com")
        );
    }

    #[tokio::test]
    async fn test_flush() {
        let mailer = LocalMailer::new();

        mailer.deliver(&valid_email("Email 1")).await.unwrap();
        mailer.deliver(&valid_email("Email 2")).await.unwrap();

        let flushed = mailer.flush();
        assert_eq!(flushed.len(), 2);
        assert_eq!(mailer.email_count(), 0);
    }

    #[tokio::test]
    async fn test_clone() {
        let mailer = LocalMailer::new();
        mailer.deliver(&valid_email("Test")).await.unwrap();

        let cloned = mailer.clone();

        // Storage is shared
        assert_eq!(cloned.email_count(), 1);

        // Deliver through clone
        cloned.deliver(&valid_email("Test 2")).await.unwrap();
        assert_eq!(mailer.email_count(), 2);
    }
}
