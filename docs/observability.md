# Observability

Monitor Missive deliveries with structured [`tracing`](https://docs.rs/tracing) spans and optional [`metrics`](https://docs.rs/metrics) counters and histograms.

## Contents

- [Telemetry with tracing](#telemetry-with-tracing)
  - [Configure a subscriber](#configure-a-subscriber)
  - [Emitted spans](#emitted-spans)
  - [Log levels](#log-levels)
  - [Filter logs with `RUST_LOG`](#filter-logs-with-rust_log)
  - [Emit JSON logs](#emit-json-logs)
  - [Export traces with OpenTelemetry](#export-traces-with-opentelemetry)
  - [Wrap deliveries in custom spans](#wrap-deliveries-in-custom-spans)
- [Metrics](#metrics)
  - [Enable the `metrics` feature](#enable-the-metrics-feature)
  - [Emitted metrics](#emitted-metrics)
  - [Export to Prometheus](#export-to-prometheus)
  - [Export to StatsD](#export-to-statsd)
  - [PromQL queries for Grafana](#promql-queries-for-grafana)
  - [Alert rules](#alert-rules)
- [Production setup](#production-setup)
- [Propagate distributed trace context](#propagate-distributed-trace-context)

## Telemetry with tracing

`EmailClient` emits a `tracing` span for every single and batch delivery. Default `INFO` and `ERROR` logs record counts, provider name, status, and duration without logging recipient addresses, subjects, or message bodies.

```
missive.deliver { provider="resend", recipient_count=1, attachment_count=0, status="success", duration_ms=142 }
  ├── DEBUG: Delivering email
  ├── INFO: Email delivered { provider="resend", status="success", recipient_count=1, attachment_count=0, duration_ms=142 }
  └── DEBUG: Provider message id { message_id="abc123" }
```

### Configure a subscriber

Install a `tracing_subscriber` at application startup:

```rust
fn main() {
    tracing_subscriber::fmt::init();
}
```

### Emitted spans

| Span | Level | Fields | Description |
|------|-------|--------|-------------|
| `missive.deliver` | `INFO` | `provider`, `recipient_count`, `attachment_count`, `status`, `duration_ms` | Single email delivery |
| `missive.deliver_many` | `INFO` | `provider`, `count` | Batch email delivery |

**Span and event fields:**

- **`provider`.** Mailer identifier such as `resend`, `sendgrid`, or `smtp`.
- **`recipient_count`.** Total number of `to`, `cc`, and `bcc` addresses on the email.
- **`attachment_count`.** Number of attachments on the email.
- **`count`.** Number of emails in a batch (`missive.deliver_many`).
- **`status`.** `"success"` or `"error"`.
- **`duration_ms`.** Delivery time in milliseconds.
- **`error_kind`.** Low-cardinality error category from `MailError::kind()` on `ERROR` events.
- **`message_id`.** Provider message ID logged at `DEBUG` level after single-email success.

### Log levels

| Level | Events |
|-------|--------|
| `ERROR` | Failed single and batch deliveries with `provider`, `status`, counts, `duration_ms`, and `error_kind` |
| `INFO` | Successful single and batch deliveries with `provider`, `status`, counts, and `duration_ms` |
| `DEBUG` | Pre-delivery marker (`"Delivering email"`), `message_id` on single-email success, and redacted `error` details on single-email failure |

### Filter logs with `RUST_LOG`

Control log verbosity with `RUST_LOG`:

```bash
# Errors only
RUST_LOG=missive=error cargo run

# Info and above (recommended for production)
RUST_LOG=missive=info cargo run

# Include debug details such as message_id and error Display text
RUST_LOG=missive=debug cargo run

# Combine with other crates
RUST_LOG=info,missive=debug cargo run
```

### Emit JSON logs

For structured log aggregators such as ELK or Loki, enable `tracing-subscriber`'s `json` feature:

```toml
[dependencies]
tracing-subscriber = { version = "0.3", features = ["json"] }
```

```rust
fn main() {
    tracing_subscriber::fmt()
        .json()
        .init();
}
```

Example output:

```json
{"timestamp":"2026-11-28T10:30:00Z","level":"INFO","target":"missive::client","span":{"name":"missive.deliver","provider":"resend","recipient_count":1,"attachment_count":0,"status":"success","duration_ms":142},"fields":{"provider":"resend","status":"success","recipient_count":1,"attachment_count":0,"duration_ms":142,"message":"Email delivered"}}
```

### Export traces with OpenTelemetry

Export `tracing` spans to Jaeger, Zipkin, or an OpenTelemetry collector:

```toml
[dependencies]
tracing = "0.1"
tracing-subscriber = "0.3"
tracing-opentelemetry = "0.22"
opentelemetry = "0.21"
opentelemetry-jaeger = "0.20"
```

```rust
use tracing_subscriber::prelude::*;

fn main() {
    let tracer = opentelemetry_jaeger::new_agent_pipeline()
        .with_service_name("my-app")
        .install_simple()
        .expect("failed to install Jaeger exporter");

    let telemetry = tracing_opentelemetry::layer().with_tracer(tracer);

    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer())
        .with(telemetry)
        .init();
}
```

### Wrap deliveries in custom spans

Attach application context by instrumenting your calling function:

```rust
use missive::{Email, EmailClient, MailError, Mailer};
use tracing::instrument;

#[instrument(skip(client, user), fields(user_id = %user.id))]
async fn send_welcome_email<M: Mailer>(
    client: &EmailClient<M>,
    user: &User,
) -> Result<(), MailError> {
    let email = Email::new()
        .to(&user.email)
        .subject("Welcome!");

    client.deliver(email).await?;
    Ok(())
}
```

Span hierarchy:

```
send_welcome_email { user_id=42 }
  └── missive.deliver { provider="resend", recipient_count=1, attachment_count=0, status="success", duration_ms=142 }
```

## Metrics

Missive emits counters and histograms through the `metrics` facade when the `metrics` feature is enabled.

### Enable the `metrics` feature

```toml
[dependencies]
missive = { version = "0.8.0", features = ["resend", "metrics"] }
```

### Emitted metrics

| Metric | Type | Labels | Description |
|--------|------|--------|-------------|
| `missive_emails_total` | Counter | `provider`, `status` | Total individual emails processed |
| `missive_delivery_duration_seconds` | Histogram | `provider` (plus `batch="true"` for `deliver_many`) | Delivery latency in seconds |
| `missive_batch_total` | Counter | `provider`, `status` | Total `deliver_many` calls |
| `missive_batch_size` | Histogram | `provider` | Number of emails per `deliver_many` call |

**Labels and batch accounting:**

- **`provider`.** Provider name such as `resend`, `sendgrid`, or `smtp`.
- **`status`.** `"success"` or `"error"`.
- **Partial batch failures.** When `deliver_many` returns `MailError::BatchFailure`, `missive_emails_total` increments `status="success"` by the count of succeeded messages and `status="error"` by the count of failed messages. `missive_batch_total` increments `status="error"` by `1`.

### Export to Prometheus

Install a Prometheus recorder:

```toml
[dependencies]
metrics-exporter-prometheus = "0.16"
```

```rust
use metrics_exporter_prometheus::PrometheusBuilder;

fn main() {
    PrometheusBuilder::new()
        .install()
        .expect("failed to install Prometheus recorder");
}
```

Expose a `/metrics` route in Axum:

```rust
use axum::{Router, routing::get};
use metrics_exporter_prometheus::PrometheusBuilder;

#[tokio::main]
async fn main() {
    let recorder = PrometheusBuilder::new()
        .install_recorder()
        .expect("failed to install Prometheus recorder");

    let app = Router::new()
        .route("/metrics", get(move || {
            std::future::ready(recorder.render())
        }));

    // Bind and serve app here.
}
```

Example scrape output:

```
# HELP missive_emails_total Total emails sent
# TYPE missive_emails_total counter
missive_emails_total{provider="resend",status="success"} 142
missive_emails_total{provider="resend",status="error"} 3

# HELP missive_delivery_duration_seconds Time to deliver email
# TYPE missive_delivery_duration_seconds histogram
missive_delivery_duration_seconds_bucket{provider="resend",le="0.1"} 95
missive_delivery_duration_seconds_bucket{provider="resend",le="0.5"} 140
missive_delivery_duration_seconds_bucket{provider="resend",le="+Inf"} 142
```

### Export to StatsD

```toml
[dependencies]
metrics-exporter-statsd = "0.7"
```

```rust
use metrics_exporter_statsd::StatsdBuilder;

fn main() {
    StatsdBuilder::from("127.0.0.1", 8125)
        .install()
        .expect("failed to install StatsD recorder");
}
```

### PromQL queries for Grafana

```promql
# Emails sent per minute
rate(missive_emails_total[1m])

# Success rate
sum(rate(missive_emails_total{status="success"}[5m])) /
sum(rate(missive_emails_total[5m]))

# Average delivery time
rate(missive_delivery_duration_seconds_sum[5m]) /
rate(missive_delivery_duration_seconds_count[5m])

# 95th percentile delivery time
histogram_quantile(0.95, rate(missive_delivery_duration_seconds_bucket[5m]))

# Errors by provider
sum by (provider) (rate(missive_emails_total{status="error"}[5m]))
```

### Alert rules

Example Prometheus alert rules:

```yaml
- alert: EmailDeliveryErrors
  expr: |
    sum(rate(missive_emails_total{status="error"}[5m])) /
    sum(rate(missive_emails_total[5m])) > 0.05
  for: 5m
  labels:
    severity: warning
  annotations:
    summary: "Email delivery error rate above 5%"

- alert: SlowEmailDelivery
  expr: |
    histogram_quantile(0.95, rate(missive_delivery_duration_seconds_bucket[5m])) > 5
  for: 10m
  labels:
    severity: warning
  annotations:
    summary: "95th percentile email delivery time above 5 seconds"
```

### Overhead when disabled

- If you omit the `metrics` feature, Cargo excludes the `metrics` crate and compiles no metric calls.
- If you enable `metrics` without installing a recorder, metric calls become no-ops.

## Production setup

Combine JSON tracing logs with Prometheus metrics:

```toml
[dependencies]
missive = { version = "0.8.0", features = ["resend", "metrics"] }
tracing-subscriber = { version = "0.3", features = ["json", "env-filter"] }
metrics-exporter-prometheus = "0.16"
```

```rust
use metrics_exporter_prometheus::PrometheusBuilder;
use tracing_subscriber::EnvFilter;

fn setup_observability() {
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(EnvFilter::new("info,missive=info"))
        .init();

    PrometheusBuilder::new()
        .install()
        .expect("failed to install metrics");
}
```

**Production recommendations:**

1. **Run at `INFO` level.** `DEBUG` logs per-message IDs and error details, while `ERROR` omits successful deliveries.
2. **Emit JSON logs.** Log aggregators such as ELK and Loki index JSON fields directly.
3. **Export OpenTelemetry spans.** Connect email deliveries to upstream HTTP request traces.
4. **Collect both traces and metrics.** Use metrics for dashboards and alerts, and use traces to debug individual failures.

## Propagate distributed trace context

Attach the parent trace context from incoming requests so email deliveries appear inside the same trace:

```rust
use opentelemetry::global;
use tracing::{Instrument, info_span};
use tracing_opentelemetry::OpenTelemetrySpanExt;

async fn handle_request<M: missive::Mailer>(
    client: &missive::EmailClient<M>,
    headers: HeaderMap,
    email: missive::Email,
) -> Result<(), missive::MailError> {
    let parent_cx = global::get_text_map_propagator(|propagator| {
        propagator.extract(&HeaderExtractor(&headers))
    });

    let span = info_span!("handle_request");
    span.set_parent(parent_cx);

    async move {
        client.deliver(email).await?;
        Ok(())
    }
    .instrument(span)
    .await
}
```
