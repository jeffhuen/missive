//! Storage trait and implementations for local/test mailers.

use std::collections::HashMap;
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use jiff::Timestamp;

use crate::email::Email;

/// A stored email with metadata.
#[derive(Debug, Clone)]
pub struct StoredEmail {
    /// Unique identifier for this email.
    pub id: String,
    /// The email content.
    pub email: Email,
    /// When the email was "sent" (stored).
    pub sent_at: Timestamp,
}

/// Trait for email storage backends.
pub trait Storage: Send + Sync {
    /// Store an email and return its ID.
    fn push(&self, email: Email) -> String;

    /// Pop and return the most recent email.
    fn pop(&self) -> Option<StoredEmail>;

    /// Get an email by ID.
    fn get(&self, id: &str) -> Option<StoredEmail>;

    /// Get all stored emails, newest first.
    fn all(&self) -> Vec<StoredEmail>;

    /// Delete an email by ID.
    fn delete(&self, id: &str) -> bool;

    /// Clear all stored emails.
    fn clear(&self);

    /// Get the count of stored emails.
    fn count(&self) -> usize;

    /// Remove and return all stored emails.
    fn flush(&self) -> Vec<StoredEmail>;
}

/// Thread-safe in-memory storage for emails.
///
/// Used by `LocalMailer` for development and testing. Clones share the mailbox.
/// Access panics if the storage lock is poisoned.
#[derive(Clone, Debug, Default)]
pub struct MemoryStorage {
    state: Arc<RwLock<MemoryState>>,
}

#[derive(Debug, Default)]
struct MemoryState {
    emails: HashMap<String, Arc<StoredEmail>>,
    order: Vec<String>,
}

impl MemoryState {
    fn newest_first(&self) -> impl Iterator<Item = &Arc<StoredEmail>> {
        self.order.iter().rev().filter_map(|id| self.emails.get(id))
    }
}

impl MemoryStorage {
    /// Create a new empty storage.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create storage wrapped in an Arc for sharing.
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    pub(crate) fn len_if_unpoisoned(&self) -> Option<usize> {
        self.state.read().ok().map(|state| state.order.len())
    }

    /// Get the most recently stored email without removing it.
    pub fn last(&self) -> Option<StoredEmail> {
        let state = read_lock(&self.state);
        state
            .order
            .last()
            .and_then(|id| state.emails.get(id))
            .map(|stored| (**stored).clone())
    }

    // Snapshot references so callers can filter without holding the lock.
    pub(crate) fn snapshot(&self) -> Vec<Arc<StoredEmail>> {
        read_lock(&self.state).newest_first().cloned().collect()
    }

    // Only for internal predicates: they must not call back into storage.
    pub(crate) fn any<F>(&self, predicate: F) -> bool
    where
        F: Fn(&Email) -> bool,
    {
        read_lock(&self.state)
            .emails
            .values()
            .any(|stored| predicate(&stored.email))
    }
}

fn read_lock<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read()
        .unwrap_or_else(|_| panic!("memory storage lock poisoned"))
}

fn write_lock<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(|_| panic!("memory storage lock poisoned"))
}

impl Storage for MemoryStorage {
    fn push(&self, email: Email) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let sent_at = Timestamp::now();

        // Store sent_at in the email's private field
        let mut email = email;
        email.private.insert(
            "sent_at".to_string(),
            serde_json::json!(sent_at.to_string()),
        );

        let stored = StoredEmail {
            id: id.clone(),
            email,
            sent_at,
        };

        let mut state = write_lock(&self.state);
        state.emails.insert(id.clone(), Arc::new(stored));
        state.order.push(id.clone());

        id
    }

    fn pop(&self) -> Option<StoredEmail> {
        let stored = {
            let mut state = write_lock(&self.state);
            let id = state.order.pop()?;
            state.emails.remove(&id)
        };
        stored.map(Arc::unwrap_or_clone)
    }

    fn get(&self, id: &str) -> Option<StoredEmail> {
        read_lock(&self.state)
            .emails
            .get(id)
            .map(|stored| (**stored).clone())
    }

    fn all(&self) -> Vec<StoredEmail> {
        read_lock(&self.state)
            .newest_first()
            .map(|stored| (**stored).clone())
            .collect()
    }

    fn delete(&self, id: &str) -> bool {
        let mut state = write_lock(&self.state);

        if state.emails.remove(id).is_some() {
            state.order.retain(|x| x != id);
            true
        } else {
            false
        }
    }

    fn clear(&self) {
        let mut state = write_lock(&self.state);
        state.emails.clear();
        state.order.clear();
    }

    fn count(&self) -> usize {
        read_lock(&self.state).emails.len()
    }

    fn flush(&self) -> Vec<StoredEmail> {
        let MemoryState { mut emails, order } = std::mem::take(&mut *write_lock(&self.state));
        order
            .into_iter()
            .rev()
            .filter_map(|id| emails.remove(&id))
            .map(Arc::unwrap_or_clone)
            .collect()
    }
}

impl Storage for Arc<MemoryStorage> {
    fn push(&self, email: Email) -> String {
        (**self).push(email)
    }

    fn pop(&self) -> Option<StoredEmail> {
        (**self).pop()
    }

    fn get(&self, id: &str) -> Option<StoredEmail> {
        (**self).get(id)
    }

    fn all(&self) -> Vec<StoredEmail> {
        (**self).all()
    }

    fn delete(&self, id: &str) -> bool {
        (**self).delete(id)
    }

    fn clear(&self) {
        (**self).clear()
    }

    fn count(&self) -> usize {
        (**self).count()
    }

    fn flush(&self) -> Vec<StoredEmail> {
        (**self).flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_memory_storage() {
        let storage = MemoryStorage::new();

        let email = Email::new()
            .from("test@example.com")
            .to("recipient@example.com")
            .subject("Test");

        // Push and retrieve
        let id = storage.push(email);
        assert_eq!(storage.count(), 1);

        let stored = storage.get(&id).unwrap();
        assert_eq!(stored.email.subject, "Test");

        // All returns newest first
        let email2 = Email::new().subject("Second");
        let id2 = storage.push(email2);

        let all = storage.all();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].id, id2); // Newest first

        // Delete
        assert!(storage.delete(&id));
        assert_eq!(storage.count(), 1);
        assert!(storage.get(&id).is_none());

        // Clear
        storage.clear();
        assert_eq!(storage.count(), 0);
    }

    #[test]
    fn poisoned_storage_panics_on_reads_and_writes_through_clone() {
        use std::panic::catch_unwind;

        let storage = MemoryStorage::new();
        let clone = storage.clone();

        let poisoner = std::thread::spawn(move || {
            let _guard = storage.state.write().unwrap();
            panic!("poison the memory storage lock");
        });
        assert!(poisoner.join().is_err());

        assert!(catch_unwind(|| clone.count()).is_err());
        assert!(catch_unwind(|| clone.push(Email::new())).is_err());
    }

    #[test]
    fn concurrent_push_and_flush_through_clones_preserve_every_email_once() {
        use std::sync::Barrier;
        use std::thread;

        let storage = MemoryStorage::new();
        let writer = storage.clone();
        let barrier = Arc::new(Barrier::new(2));
        let thread_barrier = Arc::clone(&barrier);
        let worker = thread::spawn(move || {
            thread_barrier.wait();
            (0..128)
                .map(|_| writer.push(Email::new()))
                .collect::<Vec<_>>()
        });

        barrier.wait();
        let mut actual = Vec::new();
        for _ in 0..128 {
            actual.extend(storage.flush().into_iter().map(|stored| stored.id));
            thread::yield_now();
        }
        let mut expected = worker.join().unwrap();
        actual.extend(storage.flush().into_iter().map(|stored| stored.id));

        actual.sort_unstable();
        expected.sort_unstable();
        assert_eq!(actual, expected);
        assert!(storage.last().is_none());
        assert_eq!(storage.count(), 0);
    }

    #[test]
    fn test_flush() {
        let storage = MemoryStorage::new();

        // Add some emails
        let email1 = Email::new()
            .from("test@example.com")
            .to("recipient@example.com")
            .subject("First");
        let email2 = Email::new()
            .from("test@example.com")
            .to("recipient@example.com")
            .subject("Second");
        let email3 = Email::new()
            .from("test@example.com")
            .to("recipient@example.com")
            .subject("Third");

        storage.push(email1);
        storage.push(email2);
        storage.push(email3);
        assert_eq!(storage.count(), 3);

        // Flush returns all emails (newest first) and clears storage
        let flushed = storage.flush();
        assert_eq!(flushed.len(), 3);
        assert_eq!(flushed[0].email.subject, "Third"); // Newest first
        assert_eq!(flushed[1].email.subject, "Second");
        assert_eq!(flushed[2].email.subject, "First");

        // Storage should be empty after flush
        assert_eq!(storage.count(), 0);
        assert!(storage.all().is_empty());

        // Flush on empty storage returns empty vec
        let empty_flush = storage.flush();
        assert!(empty_flush.is_empty());
    }
}
