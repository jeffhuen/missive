# Changelog

## Unreleased

### Changed

- **Breaking:** Marked `MailError::ProviderError` and
  `MailError::AttachmentReadError` struct variants as `#[non_exhaustive]` so
  downstream pattern matches require `..`.
- **Breaking:** Replaced `chrono::DateTime<chrono::Utc>` with `jiff::Timestamp`
  in `StoredEmail::sent_at` and `ResendEmailExt::resend_scheduled_at`, and
  migrated Amazon SES SigV4 timestamps from `chrono` to `jiff`.
- **Breaking:** Upgraded `askama` from `0.13` to `0.16` for the `templates`
  feature.
- **Breaking:** Changed the `full` feature bundle to enable `preview` instead of
  `preview-axum`.
- **Breaking:** Changed `Email::headers()` (and internal `Email.headers` JSON
  serialization) from `HashMap<String, String>` to `Vec<(String, String)>`
  (matching `Attachment::headers()`), and changed `EmailListItem.headers` and
  `AttachmentInfo.headers` in `missive::preview::core` to
  `Vec<(String, String)>`. `Email::header()` now appends headers in
  deterministic insertion order and preserves repeated header names (such as
  `X-*` or `Received`) instead of overwriting previous values. Postmark,
  SocketLabs, Mailgun, and Amazon SES preserve insertion order and repeatable
  headers (Amazon SES rejects duplicate AWS-restricted single-occurrence
  headers such as `References`, `List-Unsubscribe`, `List-Id`, `Comments`,
  `Keywords`, `Accept-Language`, `DKIM-Signature`, `From`, `To`, `Subject`, or
  `Message-ID` with `MailError::UnsupportedFeature`). JMAP emits RFC 8621
  section 4.1.3 `header:<name>` and `header:<name>:all` properties on
  `Email/set.create`, preserving per-name value order while cross-name
  interleaving order is controlled by the JMAP server; JMAP rejects top-level
  `Content-*` custom headers, custom headers that collide with emitted
  structured `Email` fields (`from`, `to`, `subject`, `cc`, `bcc`, `replyTo`),
  and duplicate RFC 5322 / RFC 8621 singleton headers (`Date`, `From`,
  `Sender`, `Reply-To`, `To`, `Cc`, `Bcc`, `Message-ID`, `In-Reply-To`,
  `References`, `Subject`, `MIME-Version`) with
  `MailError::UnsupportedFeature` before delivery. Single-value providers
  (Resend, SendGrid, Brevo, Mailjet, Mailtrap, SMTP, Proton Bridge, Gmail)
  serialize unique headers in insertion order and reject ASCII
  case-insensitive duplicate header names with `MailError::UnsupportedFeature`
  before delivery. On `lettre`-backed transports (SMTP, Proton Bridge, Gmail),
  custom headers that override a prebuilt MIME header (`From`, `Subject`, or a
  structured `Reply-To`) replace that prebuilt header in place at its generated
  position (body-managed `Content-Type` and `MIME-Version` are applied by
  `lettre` after custom headers and are excluded from this guarantee), while
  all other unique custom headers and raw `To`/`Cc`/`Bcc` overrides preserve
  exact insertion order.
- **Breaking:** Removed `impl Deref<Target = Email>` from `PreparedEmail`. Read
  fields directly through `PreparedEmail` accessors (`from_address()`,
  `to_addresses()`, `cc_addresses()`, `bcc_addresses()`,
  `reply_to_addresses()`, `subject_line()`, `text_body_content()`,
  `html_body_content()`, `attachments()`, `headers()`, `header_value()`,
  `header_values()`, `assigns()`, `private()`, `provider_options()`,
  `all_recipients()`, `unique_recipients()`) or `as_email()`.
- **Breaking:** Encapsulated fields on all provider configuration structs
  (`ApiKeyConfig`, `ResendConfig`, `SmtpConfig`, `MailgunConfig`,
  `AmazonSesConfig`, `MailtrapConfig`, `MailjetConfig`, `SocketLabsConfig`,
  `ProtonBridgeConfig`, `JmapConfig`) behind validated constructors, builder
  methods, and non-secret read accessors. Replaced `JmapAuthConfig` with
  non-secret `JmapAuthKind` inspected through `JmapConfig::auth_kind()`.
- **Breaking:** Replaced `SendGridMailer::compress(bool)` with
  `SendGridMailer::compression(SendGridCompression)` and
  `SendGridMailer::with_gzip()`.
- **Breaking:** Replaced `LoggerMailer::log_full(bool)` with
  `LoggerMailer::verbosity(LoggerVerbosity)` and changed
  `MailerConfig::Logger { full: bool }` to
  `MailerConfig::Logger { verbosity: LoggerVerbosity }`.
- **Breaking:** Replaced `pub use config::*;` in `src/lib.rs` with explicit
  feature-gated re-exports.
- Moved internal interceptor tracking off `Email` onto `PreparedEmail` and
  routed all `WithInterceptor` deliveries through `Mailer`'s single
  `prepare_email` -> `deliver_prepared` / `deliver_many_prepared` pipeline.
- Updated `missive::configure` and `missive::configure_arc` to emit a
  `tracing::warn!` event naming both the previous and replacement providers when
  overwriting an already-configured global mailer.

### Added

- Added `missive::try_configure` and `missive::try_configure_arc` to fail with
  `MailError::Configuration` when a global mailer is already set without
  replacing it.
- Added opaque `PrepareContext` and `Mailer::prepare_with_context` (with a
  default implementation delegating to `prepare_email`) so custom `Mailer`
  middleware wrapping an inner mailer can forward preparation while preserving
  crate-internal interceptor tracking state across partial-stack `PreparedEmail`
  delivery.
- Added `SendGridCompression`, `LoggerVerbosity`, and `JmapAuthKind` enums, and
  exposed direct read accessors on `PreparedEmail`.
- Added `Email::replace_header()`, `Email::header_value()`, and
  `Email::header_values()` for case-insensitive header replacement and lookup.
- Added an optional structured `code: Option<String>` field to
  `MailError::ProviderError`, along with `MailError::provider_with_code(...)`
  and `MailError::provider_code()`.
- Exposed `missive::preview::core` publicly (including `delete_email`,
  `get_attachment`, `AttachmentError`, `safe_content_type`, and
  `content_disposition_attachment`) so callers can wire mailbox preview routes
  into any HTTP framework.

### Removed

- **Breaking:** Removed the deprecated `missive::local_storage()` function.
  Create `LocalMailer` explicitly and pass `mailer.storage()` to preview APIs
  instead.
- **Breaking:** Removed the `preview-axum` and `preview-actix` features along
  with `mailbox_router`, `mailbox_router_with_config`, `ActixAppState`,
  `actix_configure`, and their direct `axum`, `actix-web`, and `tower-http`
  dependencies. Use the standalone `preview` server or build custom routes with
  `missive::preview::core`.

### Fixed

- Redacted provider credentials from configuration `Debug` output.
- Added a 30-second timeout to HTTP requests made by default provider clients.
- Bounded all HTTP provider response body reads to 1 MiB (including incremental
  streaming on `wasm32-unknown-unknown`) and preserved known HTTP status codes
  when post-header body reads fail.
- Redacted provider error diagnostics across all HTTP adapters using
  per-provider static error-code allowlists, avoiding echoing raw response
  bodies, PII, or credential-shaped tokens.
- Centralized `User-Agent` attachment and native `reqwest` auth/JSON helpers on
  the shared HTTP client.
- Fixed `MailtrapMailer` returning a fabricated UUID when a 2xx response omits
  `message_ids`; it now returns `MailError::ProviderError`.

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
