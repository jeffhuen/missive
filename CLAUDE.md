# CLAUDE.md

@AGENTS.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Crate metadata and lints

- Crate version: `0.8.0`, Rust Edition `2024`, MSRV `1.96`.
- `Cargo.toml` enforces `[lints.rust]` (`unsafe_code = "forbid"`, `missing_docs = "warn"`) and `[lints.clippy]` (`unwrap_used = "warn"`, `expect_used = "warn"`, `allow_attributes = "warn"`, `return_self_not_must_use = "warn"`).
- `clippy.toml` enables `allow-unwrap-in-tests = true` and `allow-expect-in-tests = true` so unit and integration tests can use `unwrap` and `expect` while `src/` and `examples/` forbid them.

## Build and test

**Every `cargo` command requires features.** The default feature set is empty, so bare `cargo test` or `cargo clippy` skips almost all adapters.

```bash
cargo fmt --all --check
cargo clippy --all-features --all-targets -- -D warnings
cargo test --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --all-features --no-deps
```

Each single feature and `--no-default-features` must also build cleanly under `RUSTFLAGS="-D warnings"`. WASM checks run against `wasm32-unknown-unknown` with `wasm` plus all WASM-compatible providers, and verify that `tokio` and `parking_lot` are absent from the WASM dependency tree.

## Feature flags

This crate uses additive Cargo features for conditional compilation. Use `--all-features` for full verification or `--features full` for all providers, `local`, `templates`, and `preview` (excluding `metrics`).

- **Providers**: `smtp`, `resend`, `unsent`, `postmark`, `sendgrid`, `brevo`, `mailgun`, `amazon_ses`, `mailtrap`, `mailjet`, `socketlabs`, `gmail`, `protonbridge`, `jmap`
- **Development**: `local` (`LocalMailer`, `MemoryStorage`, and `testing` assertions), `preview` (standalone `tiny_http` preview server and public `preview::core` helpers, which also enables `local`), `dev` (`local` and `preview`)
- **Extras**: `templates` (`askama` `0.16` integration with default features disabled), `metrics` (Prometheus-style counters and histograms), `wasm` (opt-in target marker for `wasm32-unknown-unknown`)
- **Bundles**: `full` (all 14 providers, `local`, `templates`, and `preview`), `dev` (`local` and `preview`)

Internal features prefixed with `_` (`_http`, `_aws_sig`, `_async_attachment_io`) wire shared dependencies and are not for direct use. `reqwest/multipart` is enabled only by the `mailgun` feature.

## Dependencies and architecture

For detailed architectural decisions and rationale, see `docs/architecture.md`.

- **Client-first delivery**: `EmailClient<M>` is the primary instance-owned delivery API. The legacy global mailer facade (`deliver`, `deliver_with`, `deliver_many`, `configure`, `try_configure`) stays for small apps and compatibility. See `src/client.rs` and `src/lib.rs`.
- **Unified validation boundary**: `PreparedEmail` validates addresses, subjects, headers, attachments, and provider scope before adapter serialization. It exposes direct read accessors and `as_email()` rather than `Deref<Target = Email>`. Custom middleware forwards `Mailer::prepare_with_context(PrepareContext)` to preserve crate-internal interceptor tracking. See `src/email.rs`, `src/mailer.rs`, and `src/interceptor.rs`.
- **Dynamic dispatch with `async_trait`**: The `Mailer` trait uses `#[async_trait]` to support `Arc<dyn Mailer>` for runtime provider selection. The ~10ns future boxing cost is negligible next to 50 to 500ms network I/O. See `src/mailer.rs`.
- **Wrapper pattern for extensions**: Interceptors wrap an inner `Mailer` in `WithInterceptor` and route through the same `prepare_with_context`, `deliver_prepared`, and `deliver_many_prepared` pipeline. See `src/interceptor.rs`.
- **Encapsulated configuration and redaction**: All provider `*Config` structs keep fields private behind validated constructors, builders, and non-secret accessors, and redact secrets and custom URLs in `Debug` output. See `src/config.rs`.
- **Lean runtime dependencies**: Standard library locks (`std::sync::RwLock` and `std::sync::Mutex`) handle synchronization without `parking_lot`. Timestamps use `jiff::Timestamp` instead of `chrono`. Standalone preview uses `tiny_http` plus framework-agnostic `missive::preview::core` without Axum or Actix dependencies.

## Environment variables

Explicit environment loading (`EmailClient::from_env()` and `MailerConfig::from_env()`) reads:

- `EMAIL_PROVIDER`: selects the provider explicitly (auto-detected when unset).
- `EMAIL_FROM` and `EMAIL_FROM_NAME`: optional default sender.
- Provider-specific variables such as `RESEND_API_KEY`, `SENDGRID_API_KEY`, `SMTP_HOST`, `MAILGUN_API_KEY`, `MAILGUN_DOMAIN`, `AWS_REGION`, and `JMAP_URL`.

## graphify

This project has a knowledge graph at graphify-out/ with god nodes, community structure, and cross-file relationships.

Rules:
- For codebase questions, first run `graphify query "<question>"` when graphify-out/graph.json exists. Use `graphify path "<A>" "<B>"` for relationships and `graphify explain "<concept>"` for focused concepts. These return a scoped subgraph, usually much smaller than GRAPH_REPORT.md or raw grep output.
- If graphify-out/wiki/index.md exists, use it for broad navigation instead of raw source browsing.
- Read graphify-out/GRAPH_REPORT.md only for broad architecture review or when query/path/explain do not surface enough context.
- After modifying code, run `graphify update .` to keep the graph current (AST-only, no API cost).
