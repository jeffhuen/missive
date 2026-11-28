# CLAUDE.md

@AGENTS.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Build and Test

**All `cargo` commands require `--features full`** — tests, clippy, and most builds fail or skip coverage without it (e.g. `cargo test --features full`, `cargo clippy --features full`).

## Feature Flags

This crate uses Cargo features for conditional compilation. Use `--features full` to enable everything. Key feature groups:

- **Providers**: `smtp`, `resend`, `sendgrid`, `postmark`, `brevo`, `mailgun`, `amazon_ses`, `mailtrap`, `unsent`
- **Development**: `local` (in-memory storage + test assertions), `preview` (web UI), `dev` (both)
- **Extras**: `templates` (Askama integration), `metrics` (Prometheus counters/histograms)
- **Bundles**: `full` (all providers + templates), `dev` (local + preview)

Internal features prefixed with `_` (`_http`, `_aws_sig`) are shared dependencies and not meant for direct use.

## Architecture

For detailed architectural decisions and rationale, see `docs/architecture.md`.

**Dynamic dispatch with `async_trait`**: The `Mailer` trait uses `#[async_trait]` instead of native async traits to enable `Arc<dyn Mailer>`, allowing runtime provider selection from environment variables. The heap allocation cost (~10ns) is negligible vs. network I/O (50-500ms). See `src/mailer.rs`.

**Wrapper pattern for extensions**: Features like interceptors use the wrapper/decorator pattern — a struct that holds an inner `Mailer` and implements `Mailer` itself — enabling composition without modifying core types. See `src/interceptor.rs`.

**Global mailer**: `deliver(&email)` uses a global mailer auto-configured from env vars; `deliver_with(&email, &mailer)` uses a specific instance; `configure(mailer)` sets the global manually. See `src/lib.rs`.

## Environment Variables

The library auto-configures from environment:
- `EMAIL_PROVIDER` - Which provider to use (auto-detected if not set)
- `EMAIL_FROM` / `EMAIL_FROM_NAME` - Default sender
- Provider-specific: `RESEND_API_KEY`, `SENDGRID_API_KEY`, `SMTP_HOST`, etc.

## graphify

This project has a knowledge graph at graphify-out/ with god nodes, community structure, and cross-file relationships.

Rules:
- For codebase questions, first run `graphify query "<question>"` when graphify-out/graph.json exists. Use `graphify path "<A>" "<B>"` for relationships and `graphify explain "<concept>"` for focused concepts. These return a scoped subgraph, usually much smaller than GRAPH_REPORT.md or raw grep output.
- If graphify-out/wiki/index.md exists, use it for broad navigation instead of raw source browsing.
- Read graphify-out/GRAPH_REPORT.md only for broad architecture review or when query/path/explain do not surface enough context.
- After modifying code, run `graphify update .` to keep the graph current (AST-only, no API cost).
