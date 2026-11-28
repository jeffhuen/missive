# Changelog

## [Unreleased]

## [0.8.1] - 2026-11-28

### Added

- Implemented `Debug` for `EmailClient` (including `EmailClient<Arc<dyn Mailer>>`), all provider mailers and builders, `PreviewServer`, `PreviewServerHandle`, and `missive::preview::core` response types (`EmailListItem`, `ProviderOption`, `EmailListResponse`, and `AttachmentData`), redacting credentials, hosts and custom endpoint URLs, sender and recipient PII, provider option values, CSP nonces, and raw attachment payloads.
- Enabled `missing_debug_implementations` and `clippy::redundant_clone` lints in `Cargo.toml`.
- Added a `cargo-semver-checks` job to CI.

### Fixed

- Removed redundant clones in Amazon SES request signing and memory storage tests.

## [0.8.0] - 2026-11-28

### Breaking changes

- Raised the Rust edition to `2024` and declared `rust-version = "1.96"` in `Cargo.toml`.
- Removed infallible `From<&str>` and `From<String>` implementations for `Address`. Parse addresses with `Address::parse`, `Address::parse_with_name`, `FromStr`, or `TryFrom`.
- Removed `impl Deref<Target = Email>` from `PreparedEmail`. Read fields through `PreparedEmail` accessors (`from_address()`, `to_addresses()`, `cc_addresses()`, `bcc_addresses()`, `reply_to_addresses()`, `subject_line()`, `text_body_content()`, `html_body_content()`, `attachments()`, `headers()`, `header_value()`, `header_values()`, `assigns()`, `private()`, `provider_options()`, `all_recipients()`, `unique_recipients()`) or `as_email()`.
- Changed `Email::headers()` (and serialized `Email.headers` JSON) from `HashMap<String, String>` to `Vec<(String, String)>`, matching `Attachment::headers()`. Existing JSON payloads with `"headers": {}` or `"headers": {"X-Key": "val"}` must be converted to `"headers": []` or `"headers": [["X-Key", "val"]]`. `PreparedEmail` now validates on `Deserialize` and rejects `Serialize` when provider-scoped. Changed `EmailListItem.headers` and `AttachmentInfo.headers` in `missive::preview::core` to `Vec<(String, String)>`. `Email::header()` appends headers in deterministic insertion order and preserves repeated header names instead of overwriting earlier values. Single-value providers (Resend, SendGrid, Brevo, Mailjet, Mailtrap, SMTP, Proton Bridge, and Gmail) reject ASCII case-insensitive duplicate header names with `MailError::UnsupportedFeature` before delivery. Amazon SES rejects duplicate AWS-restricted single-occurrence headers, and JMAP rejects top-level `Content-*` headers, custom headers that collide with emitted structured `Email` fields, and duplicate RFC 5322 or RFC 8621 singleton headers with `MailError::UnsupportedFeature`.
- Changed `UnsentMailer` to reject emails containing attachments or custom headers with `MailError::UnsupportedFeature` before sending instead of silently ignoring them.
- Changed `BrevoMailer` batch delivery to reject batches where subsequent emails specify a differing sender, `sender_id`, attachments, `tags`, or `schedule_at` with `MailError::UnsupportedFeature`.
- Changed all nine `provider_options` adapters (Resend, SendGrid, Postmark, Brevo, Mailgun, Amazon SES, Mailtrap, Mailjet, and SocketLabs) to validate option value types and nested schemas and return `MailError::BuildError` on mistyped JSON options instead of silently ignoring them.
- Marked `MailError::ProviderError`, `MailError::AttachmentReadError`, and `MailError::BatchFailure` struct variants as `#[non_exhaustive]`, so downstream pattern matches require `..` and external callers must construct provider errors through `MailError::provider`, `MailError::provider_with_status`, or `MailError::provider_with_code`.
- Changed `From<reqwest::Error> for MailError` on `wasm32-unknown-unknown` to return a redacted `MailError::SendError` with no retained JavaScript error source instead of `MailError::HttpError`. Native targets still return `MailError::HttpError`, with request URLs stripped through `without_url()`.
- Encapsulated all fields on provider configuration structs (`ApiKeyConfig`, `ResendConfig`, `SmtpConfig`, `MailgunConfig`, `AmazonSesConfig`, `MailtrapConfig`, `MailjetConfig`, `SocketLabsConfig`, `ProtonBridgeConfig`, and `JmapConfig`) behind validated constructors, builders, and non-secret accessors. Changed `ApiKeyConfig::new(api_key_name, api_key)` to `ApiKeyConfig::new(api_key)`, and replaced `JmapAuthConfig` with non-secret `JmapAuthKind` read through `JmapConfig::auth_kind()`.
- Replaced `SendGridMailer::compress(bool)` with `SendGridMailer::compression(SendGridCompression)` and `SendGridMailer::with_gzip()`.
- Replaced `LoggerMailer::log_full(bool)` with `LoggerMailer::verbosity(LoggerVerbosity)` and changed `MailerConfig::Logger { full: bool }` to `MailerConfig::Logger { verbosity: LoggerVerbosity }`.
- Replaced `pub use config::*;` in `src/lib.rs` with explicit feature-gated re-exports.
- Replaced `chrono::DateTime<chrono::Utc>` with `jiff::Timestamp` in `StoredEmail::sent_at` and `ResendEmailExt::resend_scheduled_at`.
- Upgraded `askama` from `0.13` to `0.16` for the `templates` feature (with `default-features = false, features = ["std"]`).
- Changed `JmapBuilder::build()` to return `Result<JmapMailer, MailError>` and reject missing or blank credentials at build time.
- Changed `SmtpMailer::new` and `SmtpConfig::new` to default port `465` to implicit TLS (`TlsMode::Tls`) instead of STARTTLS, and added a 30-second default network timeout.
- Changed `PreviewServer::spawn()` to return `PreviewServerHandle` instead of `()`.
- Changed the `full` feature bundle to enable standalone `preview` instead of `preview-axum`.
- Removed the `preview-axum` and `preview-actix` features along with `missive::preview::Router`, `missive::preview::reexports`, `mailbox_router`, `mailbox_router_with_config`, `ActixAppState`, `actix_configure`, and direct `axum`, `actix-web`, and `tower-http` dependencies.
- Removed the deprecated `missive::local_storage()` function.

### Security

- Redacted provider credentials and custom endpoint URLs from configuration `Debug` output.
- Redacted `PreparedEmail` and `PrepareContext` `Debug` output to emit non-sensitive metadata only, and redacted sensitive `provider_options` keys such as `security_token` from `Email` `Debug` output.
- Stripped request URLs from native `MailError::HttpError` values through `without_url()` and mapped `wasm32-unknown-unknown` HTTP transport errors to static `MailError::SendError` messages so credential-bearing URLs and browser Fetch exceptions do not leak into logs or `Error::source()`.
- Redacted provider error diagnostics across all HTTP adapters with per-provider static error-code allowlists so raw response bodies, PII, and credential-shaped tokens are not echoed into `MailError`.
- Added a 30-second default timeout to HTTP requests made by default provider clients and to SMTP delivery connections, with a separate bounded timeout for SMTP `QUIT` cleanup after `DATA 250`.
- Bounded all HTTP provider response body reads to 1 MiB, including incremental streaming on `wasm32-unknown-unknown`, while preserving HTTP status codes on post-header body read errors.
- Hardened the preview UI and `missive::preview::core`: added `Content-Security-Policy: sandbox` to rendered HTML previews, escaped attachment download `Content-Disposition` filenames, sanitized `Content-Type` headers, redacted sensitive `provider_options` keys, and validated email UUIDs and attachment indices in the preview script.
- Rejected lone or blank SMTP credentials, invalid `provider_options` types and nested schemas, and unescaped URL path segments in provider endpoints such as the Mailgun domain.
- Enforced `unsafe_code = "forbid"` in `Cargo.toml` `[lints.rust]`.

### Fixed

- Fixed `MailtrapMailer` returning a fabricated UUID when a 2xx response omits `message_ids`. It now returns `MailError::ProviderError`.
- Fixed Amazon SES raw MIME body encoding and XML response parsing to validate XML declarations, quoted attributes, UTF-8, and US-ASCII byte rules.
- Fixed JMAP session handling to cache identity and drafts mailbox IDs, refresh discovery after stale ID rejections, and preserve the first delivery error.
- Fixed SMTP and Gmail inline attachments by sharing MIME assembly in `lettre_mime`, setting the `multipart/related` root type, validating inline content IDs, and preserving the `Bcc` header in `GmailMailer` RFC 2822 payloads.
- Fixed `lettre`-backed custom header handling so overriding a prebuilt `From`, `Subject`, or structured `Reply-To` header replaces it in place while unique custom headers and raw `To`, `Cc`, and `Bcc` overrides preserve insertion order.
- Fixed RFC 2047 encoded-word detection to run in linear O(n) time and avoided double-encoding verbatim raw recipient headers.
- Fixed `Address` parsing, ASCII normalization, and duplicate-recipient deduplication for RFC 5321 and RFC 5322 quoted local parts containing `@`, such as `"team@ops"@example.com`.
- Fixed `GmailMailer`, `SmtpMailer`, and `ProtonBridgeMailer` batch delivery to run full `lettre_mime` validation in `validate_batch` before sending the first message.
- Fixed standalone preview server responsiveness during slow attachment downloads by offloading up to eight concurrent downloads to background workers and keeping pipelined requests off the receive loop.
- Fixed single-provider `dead_code` warnings in `src/attachment.rs` under `unsent`, `mailgun`, and `gmail`.
- Fixed all `missing_docs` and rustdoc warnings so `RUSTDOCFLAGS="-D warnings" cargo doc --all-features --no-deps` builds clean.
- Fixed avoidable hot-path allocations in `src/client.rs` (counting recipients without allocating a temporary `Vec`) and `src/lib.rs::deliver_many` (passing `emails.iter().cloned()` directly instead of `emails.to_vec()`).

### Added

- Added `MailError::BatchFailure` with `MailError::batch_failure()` and `MailError::batch_results()` to report per-message partial batch outcomes in input order.
- Added structured `code: Option<String>` to `MailError::ProviderError`, along with `MailError::provider_with_code()` and `MailError::provider_code()`.
- Added `Email::replace_header()`, `Email::header_value()`, and `Email::header_values()` for case-insensitive header replacement and lookup.
- Added `Email::unique_recipients()` and `PreparedEmail::unique_recipients()` implementing RFC 5321 duplicate-recipient deduplication with `To > Cc > Bcc` precedence, case-sensitive local parts, and ASCII-lowercased IDN domains.
- Added `PreparedEmail::provider_scope()`, `PreparedEmail::ensure_provider()`, and `PreparedEmail::ensure_all_for_provider()` to keep provider-scoped prepared messages isolated to their owning provider.
- Added opaque `PrepareContext` and `Mailer::prepare_with_context()` so custom `Mailer` middleware can forward preparation while preserving crate-internal interceptor tracking state.
- Added `missive::try_configure()` and `missive::try_configure_arc()` to fail with `MailError::Configuration` when a global mailer is already set.
- Added `SmtpBuilder::timeout()` and `SmtpBuilder::no_timeout()` for explicit SMTP timeout control.
- Added `SendGridCompression`, `LoggerVerbosity`, and `JmapAuthKind` enums.
- Added public `missive::preview::core` helpers (`delete_email`, `get_attachment`, `AttachmentError`, `safe_content_type`, and `content_disposition_attachment`) for integrating preview routes into custom HTTP frameworks.
- Added RFC 5321 IPv4 and IPv6 address literal support in `Address` validation.
- Added `docs/migration-v0.8.md` covering every v0.7 to v0.8 breaking change.
- Added central `[lints.rust]` and `[lints.clippy]` configuration in `Cargo.toml`, `clippy.toml` test exemptions, and expanded CI checks covering `--no-default-features`, every single feature under `-D warnings`, MSRV `1.96`, and `cargo doc`.

### Changed

- Unified validation around `PreparedEmail` so direct mailer calls, `EmailClient`, batch delivery, and `WithInterceptor` all pass through one preparation and delivery pipeline.
- Moved internal interceptor tracking off `Email` onto `PreparedEmail` and routed `WithInterceptor` through `prepare_with_context`, `deliver_prepared`, and `deliver_many_prepared`.
- Updated `missive::configure()` and `missive::configure_arc()` to emit a `tracing::warn!` event naming both the previous and replacement providers when overwriting an existing global mailer.
- Centralized `User-Agent` attachment and HTTP helpers on the shared `HttpClient`.
- Replaced `parking_lot` with `std::sync::RwLock` and `std::sync::Mutex` with explicit poison handling.
- Narrowed `reqwest`'s `multipart` feature to the `mailgun` feature only so other HTTP providers do not compile multipart support.
- Migrated Amazon SES SigV4 timestamps from `chrono` to `jiff`.
- Converted `src/` doctests from `rust,ignore` to runnable and `rust,no_run` compile-checked examples.
- Added `readme` and `documentation` package metadata to `Cargo.toml`.

### Removed

- Removed the `parking_lot` dependency.
- Removed the `chrono` dependency.
- Removed the `preview-axum` and `preview-actix` features and their `axum`, `actix-web`, and `tower-http` dependencies.
- Removed the deprecated `missive::local_storage()` function.

## [0.7.0] - 2026-05-28

### Changed

- **Breaking:** Made `Email`, `Address`, and `Attachment` fields private. Use
  builder methods for construction and accessor methods such as
  `email.to_addresses()`, `email.subject_line()`, `address.email()`, and
  `attachment.data()` for reads.
- **Breaking:** Changed `Attachment::base64_data()` to return
  `Result<String, MailError>` and propagate attachment read failures during
  delivery instead of substituting empty content.
- **Breaking:** Changed `SmtpBuilder::build()` and
  `ProtonBridgeBuilder::build()` to return `Result<_, MailError>`.
- **Breaking:** Changed `MailError` to preserve source errors for HTTP, SMTP,
  lettre build, template, and attachment I/O failures. `MailError` no longer
  implements `Clone`.
- **Breaking:** Marked `MailError`, `MailerConfig`, and SMTP `TlsMode` as
  non-exhaustive so downstream matches need a wildcard arm.
- Preferred explicit `EmailClient<M>` ownership over process-global delivery
  configuration for application integration and dependency injection.
- Changed default delivery telemetry so recipient addresses and subjects are no
  longer recorded at info level.
- Changed provider address serialization to normalize internationalized domains
  with IDNA/Punycode where provider APIs require ASCII addresses.

### Added

- Added `EmailClient<M>` as the primary instance-owned delivery API.
- Added environment configuration through `EmailClient::from_env()`,
  `EmailClient::from_env_with(...)`, and `MailerConfig::from_env()`.
- Added typed Resend provider options through `ResendEmailExt`.
- Added Mailjet provider selection and credential auto-detection through
  `EMAIL_PROVIDER=mailjet`, `MAILJET_API_KEY`, and `MAILJET_SECRET_KEY`,
  fixing [#3](https://github.com/jeffhuen/missive/issues/3) and porting the
  intent of [#4](https://github.com/jeffhuen/missive/pull/4). Thanks
  [@emmiegit](https://github.com/emmiegit).
- Added `wasm32-unknown-unknown` support for core types, logger/local mailers,
  and HTTP JSON providers, addressing
  [#2](https://github.com/jeffhuen/missive/issues/2).
- Added a public `wasm` marker feature for explicit WASM builds, for example
  `missive = { features = ["wasm", "resend"] }`.

### Removed

- **Breaking:** Removed the deprecated `MailerExt::validate()` trait method. Use
  `Email::is_valid()` for a quick local check or delivery-time validation for
  default sender handling.
- **Breaking:** Removed process-global local preview storage behavior.
  `local_storage()` is retained only as a deprecated compatibility facade and
  returns `None`; create `LocalMailer` explicitly and pass `mailer.storage()` to
  preview APIs.

### Fixed

- Fixed lazy/path-backed attachments so missing files fail delivery instead of
  sending empty content.
- Fixed zero-byte attachments so intentionally empty files can be sent.
- Fixed SMTP and Gmail invalid attachment MIME fallback to use
  `application/octet-stream`.
- Fixed Amazon SES Bcc delivery and inline attachment handling.
- Fixed WASM compile support for supported providers and feature combinations.
- Fixed SMTP TLS configuration so `SMTP_TLS` accepts `starttls`, `tls`, or
  `none`, and rejects `opportunistic` rather than allowing silent downgrade.
- Fixed Amazon SES raw MIME generation for non-ASCII headers, attachment
  filenames, and CR/LF header-injection rejection.
- Fixed feature-bundle documentation for `full`, `dev`, preview, and WASM
  combinations.

## [0.6.2] - 2026-01-19

### Changed

- Deprecated `MailerExt::validate()` because it does not apply the
  `EMAIL_FROM` fallback. Use `Email::is_valid()` for a quick local check or
  delivery-time validation through `deliver()` and `deliver_with()`. Removed in
  0.7.0. ([#1](https://github.com/jeffhuen/missive/issues/1))

## [0.6.1] - 2026-01-17

### Fixed

- Fixed Clippy lint errors in the JMAP provider.
- Fixed formatting issues in the JMAP provider and test module ordering.

## [0.6.0] - 2026-01-17

### Added

- Added JMAP provider support through the `jmap` feature, including session
  discovery, basic authentication, bearer token authentication, and email
  submission.
- Added Proton Mail Bridge support through the `protonbridge` feature.
- Added a Docker-based JMAP testing guide in `docs/jmap-testing.md`.

## [0.5.0] - 2026-01-13

### Added

- Added Gmail API provider support through the `gmail` feature.
- Added SocketLabs Injection API provider support through the `socketlabs`
  feature.
- Added HTTP client architecture documentation.

## [0.4.0] - 2026-01-09

### Changed

- Changed the `preview` feature to use the standalone `tiny_http` preview
  server instead of aliasing to `preview-axum`.
- Changed the `dev` feature bundle to use the standalone preview server.

### Added

- Added standalone preview server support through the `preview` feature.
- Added `PreviewServer::new(addr, storage)`, `PreviewServer::spawn()`,
  `PreviewServer::run()`, and `serve(addr, storage)`.

## [0.3.0] - 2026-01-08

### Added

- Added interceptors for modifying or blocking emails before delivery.
- Added `Interceptor`, `InterceptorExt`, closure-based interceptors, and
  interceptor chaining.

## [0.2.0] - 2026-01-07

### Changed

- Refactored preview routing into shared core logic with framework-specific
  adapters.

### Added

- Added Actix-web support for mailbox preview UI through the `preview-actix`
  feature.
- Added `preview-axum` and `preview-actix` feature flags.
- Added `actix_configure()` and `ActixAppState`.

## [0.1.0] - 2025-01-07

### Added

- Added SMTP, Resend, SendGrid, Postmark, Unsent, local, and logger mailers.
- Added fluent email composition for HTML and plain text bodies, multiple
  recipients, reply-to addresses, custom headers, provider options, and
  attachments.
- Added eager and lazy attachment loading, inline attachments, Content-ID
  support, and MIME type detection.
- Added address parsing, address formatting, IDN/Punycode conversion, and the
  `ToAddress` trait.
- Added local testing helpers and in-memory mail storage.
- Added mailbox preview UI for development.

[Unreleased]: https://github.com/jeffhuen/missive/compare/v0.8.1...HEAD
[0.8.1]: https://github.com/jeffhuen/missive/compare/v0.8.0...v0.8.1
[0.8.0]: https://github.com/jeffhuen/missive/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/jeffhuen/missive/compare/v0.6.2...v0.7.0
[0.6.2]: https://github.com/jeffhuen/missive/compare/v0.6.1...v0.6.2
[0.6.1]: https://github.com/jeffhuen/missive/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/jeffhuen/missive/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/jeffhuen/missive/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/jeffhuen/missive/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/jeffhuen/missive/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/jeffhuen/missive/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/jeffhuen/missive/releases/tag/v0.1.0
