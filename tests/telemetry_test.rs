//! Integration tests for tracing spans, events, and metrics.

#![cfg(feature = "local")]

use missive::providers::{LocalMailer, LoggerMailer};
use missive::{Email, MailError, configure, deliver, deliver_with, mailer, reset, try_configure};
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::Mutex as AsyncMutex;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};

static GLOBAL_MAILER_LOCK: AsyncMutex<()> = AsyncMutex::const_new(());

#[derive(Clone, Debug)]
struct CapturedTelemetry {
    name: String,
    level: Option<Level>,
    fields: Vec<(String, String)>,
}

#[derive(Clone, Default)]
struct CapturingSubscriber {
    spans: Arc<Mutex<Vec<CapturedTelemetry>>>,
    events: Arc<Mutex<Vec<CapturedTelemetry>>>,
}

impl Subscriber for CapturingSubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, attrs: &Attributes<'_>) -> Id {
        let mut visitor = FieldVisitor::default();
        attrs.record(&mut visitor);

        let mut spans = self.spans.lock().unwrap_or_else(PoisonError::into_inner);
        spans.push(CapturedTelemetry {
            name: attrs.metadata().name().to_string(),
            level: Some(*attrs.metadata().level()),
            fields: visitor.fields,
        });

        Id::from_u64(spans.len() as u64)
    }

    fn record(&self, span: &Id, values: &Record<'_>) {
        let mut visitor = FieldVisitor::default();
        values.record(&mut visitor);

        let span_index = span.clone().into_u64() as usize - 1;
        if let Some(captured) = self
            .spans
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(span_index)
        {
            captured.fields.extend(visitor.fields);
        }
    }

    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut visitor = FieldVisitor::default();
        event.record(&mut visitor);

        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(CapturedTelemetry {
                name: event.metadata().name().to_string(),
                level: Some(*event.metadata().level()),
                fields: visitor.fields,
            });
    }

    fn enter(&self, _span: &Id) {}

    fn exit(&self, _span: &Id) {}
}

#[derive(Default)]
struct FieldVisitor {
    fields: Vec<(String, String)>,
}

impl Visit for FieldVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.fields
            .push((field.name().to_string(), format!("{value:?}")));
    }
}

struct ResetGlobalMailer;

impl Drop for ResetGlobalMailer {
    fn drop(&mut self) {
        reset();
    }
}

#[tokio::test(flavor = "current_thread")]
async fn delivery_spans_do_not_record_recipient_or_subject() {
    let _global_lock = GLOBAL_MAILER_LOCK.lock().await;
    reset();
    let _reset = ResetGlobalMailer;

    let subscriber = CapturingSubscriber::default();
    let spans = Arc::clone(&subscriber.spans);
    let events = Arc::clone(&subscriber.events);
    let _guard = tracing::subscriber::set_default(subscriber);

    let mailer = LocalMailer::new();
    let email = Email::new()
        .from("noreply@example.com")
        .to("steve.rogers@example.com")
        .cc("natasha.romanova@example.com")
        .subject("Sensitive password reset")
        .text_body("Hello");

    deliver_with(&email, &mailer).await.unwrap();
    configure(LocalMailer::new());
    deliver(&email).await.unwrap();

    let spans = spans.lock().unwrap();
    let delivery_spans: Vec<_> = spans
        .iter()
        .filter(|span| span.name == "missive.deliver")
        .collect();
    assert_eq!(delivery_spans.len(), 2);

    for span in delivery_spans {
        let field_names: Vec<&str> = span
            .fields
            .iter()
            .map(|(name, _value)| name.as_str())
            .collect();
        assert!(field_names.contains(&"provider"));
        assert!(field_names.contains(&"recipient_count"));
        assert!(field_names.contains(&"attachment_count"));
        assert!(field_names.contains(&"status"));
        assert!(field_names.contains(&"duration_ms"));
        assert!(!field_names.contains(&"to"));
        assert!(!field_names.contains(&"subject"));
        assert!(!field_names.contains(&"message_id"));

        let rendered_fields = span
            .fields
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join(" ");
        assert!(!rendered_fields.contains("steve.rogers@example.com"));
        assert!(!rendered_fields.contains("natasha.romanova@example.com"));
        assert!(!rendered_fields.contains("Sensitive password reset"));
    }

    let events = events.lock().unwrap();
    let default_level_events: Vec<_> = events
        .iter()
        .filter(|event| matches!(event.level, Some(Level::INFO | Level::ERROR)))
        .collect();

    for event in &default_level_events {
        let field_names: Vec<&str> = event
            .fields
            .iter()
            .map(|(name, _value)| name.as_str())
            .collect();
        assert!(!field_names.contains(&"to"));
        assert!(!field_names.contains(&"subject"));
        assert!(!field_names.contains(&"message_id"));

        let rendered_fields = event
            .fields
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join(" ");
        assert!(!rendered_fields.contains("steve.rogers@example.com"));
        assert!(!rendered_fields.contains("natasha.romanova@example.com"));
        assert!(!rendered_fields.contains("Sensitive password reset"));
    }

    let delivery_events: Vec<_> = default_level_events
        .iter()
        .filter(|event| {
            let field_names: Vec<&str> = event
                .fields
                .iter()
                .map(|(name, _value)| name.as_str())
                .collect();
            field_names.contains(&"provider")
                && field_names.contains(&"status")
                && field_names.contains(&"recipient_count")
                && field_names.contains(&"attachment_count")
                && field_names.contains(&"duration_ms")
        })
        .collect();
    assert_eq!(delivery_events.len(), 2);
}

#[tokio::test(flavor = "current_thread")]
async fn configure_overwrite_emits_warning_and_try_configure_preserves_existing() {
    let _global_lock = GLOBAL_MAILER_LOCK.lock().await;
    reset();
    let _reset = ResetGlobalMailer;

    let subscriber = CapturingSubscriber::default();
    let events = Arc::clone(&subscriber.events);
    let _guard = tracing::subscriber::set_default(subscriber);

    try_configure(LocalMailer::new()).unwrap();
    assert_eq!(mailer().unwrap().provider_name(), "local");

    let err = try_configure(LoggerMailer::new()).unwrap_err();
    assert!(matches!(err, MailError::Configuration(_)));
    assert_eq!(mailer().unwrap().provider_name(), "local");
    assert!(
        events
            .lock()
            .unwrap()
            .iter()
            .all(|event| event.level != Some(Level::WARN))
    );

    configure(LoggerMailer::new());
    assert_eq!(mailer().unwrap().provider_name(), "logger");

    let warnings: Vec<CapturedTelemetry> = events
        .lock()
        .unwrap()
        .iter()
        .filter(|event| event.level == Some(Level::WARN))
        .cloned()
        .collect();
    assert_eq!(warnings.len(), 1);
    let rendered = warnings[0]
        .fields
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join(" ");
    assert!(rendered.contains("previous=\"local\""), "{rendered}");
    assert!(rendered.contains("replacement=\"logger\""), "{rendered}");
    assert!(
        rendered.contains("replacing already-configured global mailer"),
        "{rendered}"
    );
}

#[cfg(feature = "metrics")]
mod metrics_tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, PoisonError};

    use async_trait::async_trait;
    use metrics::{
        Counter, CounterFn, Gauge, Histogram, Key, KeyName, Metadata, Recorder, SharedString, Unit,
    };
    use missive::{DeliveryResult, Email, EmailClient, MailError, Mailer, PreparedEmail};

    type CounterKey = (String, Vec<(String, String)>);

    #[derive(Clone, Default)]
    struct CounterStore {
        values: Arc<Mutex<HashMap<CounterKey, u64>>>,
    }

    impl CounterStore {
        fn get(&self, name: &str, labels: &[(&str, &str)]) -> u64 {
            let mut key_labels: Vec<(String, String)> = labels
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect();
            key_labels.sort();
            self.values
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&(name.to_string(), key_labels))
                .copied()
                .unwrap_or(0)
        }
    }

    struct MapCounter {
        store: CounterStore,
        key: CounterKey,
    }

    impl CounterFn for MapCounter {
        fn increment(&self, value: u64) {
            let mut values = self
                .store
                .values
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *values.entry(self.key.clone()).or_insert(0) += value;
        }

        fn absolute(&self, value: u64) {
            let mut values = self
                .store
                .values
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            values.insert(self.key.clone(), value);
        }
    }

    #[derive(Clone, Default)]
    struct CapturingRecorder {
        counters: CounterStore,
    }

    impl Recorder for CapturingRecorder {
        fn describe_counter(&self, _key: KeyName, _unit: Option<Unit>, _description: SharedString) {
        }

        fn describe_gauge(&self, _key: KeyName, _unit: Option<Unit>, _description: SharedString) {}

        fn describe_histogram(
            &self,
            _key: KeyName,
            _unit: Option<Unit>,
            _description: SharedString,
        ) {
        }

        fn register_counter(&self, key: &Key, _metadata: &Metadata<'_>) -> Counter {
            let mut labels: Vec<(String, String)> = key
                .labels()
                .map(|label| (label.key().to_string(), label.value().to_string()))
                .collect();
            labels.sort();
            Counter::from_arc(Arc::new(MapCounter {
                store: self.counters.clone(),
                key: (key.name().to_string(), labels),
            }))
        }

        fn register_gauge(&self, _key: &Key, _metadata: &Metadata<'_>) -> Gauge {
            Gauge::noop()
        }

        fn register_histogram(&self, _key: &Key, _metadata: &Metadata<'_>) -> Histogram {
            Histogram::noop()
        }
    }

    struct PartialFailureMailer;

    #[async_trait]
    impl Mailer for PartialFailureMailer {
        async fn deliver_prepared(
            &self,
            _email: &PreparedEmail,
        ) -> Result<DeliveryResult, MailError> {
            Ok(DeliveryResult::new("single-ok"))
        }

        async fn deliver_many_prepared(
            &self,
            _emails: &[PreparedEmail],
        ) -> Result<Vec<DeliveryResult>, MailError> {
            Err(MailError::batch_failure(
                "mock_batch",
                vec![
                    Ok(DeliveryResult::new("msg-accepted")),
                    Err(MailError::provider_with_status(
                        "mock_batch",
                        "[406] delivery rejected",
                        200,
                    )),
                ],
            ))
        }

        fn provider_name(&self) -> &'static str {
            "mock_batch"
        }
    }

    #[test]
    fn deliver_many_batch_failure_counts_success_and_error_emails_separately() {
        let recorder = CapturingRecorder::default();
        let client = EmailClient::new(PartialFailureMailer);
        let emails = vec![
            Email::new()
                .from("sender@example.com")
                .to("accepted@example.com")
                .subject("Accepted")
                .text_body("Hi"),
            Email::new()
                .from("sender@example.com")
                .to("rejected@example.com")
                .subject("Rejected")
                .text_body("Hi"),
        ];

        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("current-thread runtime should build");

        metrics::with_local_recorder(&recorder, || {
            rt.block_on(async {
                let err = client
                    .deliver_many(emails)
                    .await
                    .expect_err("partial batch failure must return Err");
                assert_eq!(err.kind(), "batch_failure");
            });
        });

        assert_eq!(
            recorder.counters.get(
                "missive_emails_total",
                &[("provider", "mock_batch"), ("status", "success")],
            ),
            1
        );
        assert_eq!(
            recorder.counters.get(
                "missive_emails_total",
                &[("provider", "mock_batch"), ("status", "error")],
            ),
            1
        );
        assert_eq!(
            recorder.counters.get(
                "missive_batch_total",
                &[("provider", "mock_batch"), ("status", "error")],
            ),
            1
        );
        assert_eq!(
            recorder.counters.get(
                "missive_batch_total",
                &[("provider", "mock_batch"), ("status", "success")],
            ),
            0
        );
    }
}
