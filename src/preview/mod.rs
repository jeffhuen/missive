//! Mailbox preview UI for development.
//!
//! Provides a web UI that displays emails stored in `MemoryStorage`.
//!
//! ## Features
//!
//! - CSP nonce support for Content Security Policy compliance
//! - Full JSON API with headers, provider options, and attachments
//! - Path-based attachment lazy loading
//! - RFC 5322 compliant recipient rendering
//!
//! # Standalone Server
//!
//! Run the built-in preview server during development with no web framework required:
//!
//! ```rust,no_run
//! # fn main() -> std::io::Result<()> {
//! use missive::providers::LocalMailer;
//! use missive::preview::serve;
//!
//! let mailer = LocalMailer::new();
//!
//! // Blocking - runs until error
//! serve("127.0.0.1:3025", mailer.storage())?;
//! # Ok(())
//! # }
//! ```
//!
//! For background execution:
//!
//! ```rust,no_run
//! # fn main() -> std::io::Result<()> {
//! use missive::providers::LocalMailer;
//! use missive::preview::PreviewServer;
//!
//! let mailer = LocalMailer::new();
//! let server = PreviewServer::new("127.0.0.1:3025", mailer.storage())?;
//! let handle = server.spawn();
//!
//! handle.shutdown()?;
//! # Ok(())
//! # }
//! ```
//!
//! # Custom Web Frameworks
//!
//! Use [`core`] to wire mailbox preview routes into any HTTP framework without
//! pulling framework dependencies into Missive.

pub mod core;
mod standalone;

// Re-export configuration type
pub use core::PreviewConfig;

// Standalone server API
pub use standalone::{PreviewServer, PreviewServerHandle, serve};
