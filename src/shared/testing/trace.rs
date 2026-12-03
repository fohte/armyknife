use std::io::{self, Write};
use std::sync::{Arc, Mutex, OnceLock};

#[cfg(test)]
use std::future::Future;

struct TraceBufferWriter(Arc<Mutex<Vec<u8>>>);

#[derive(Debug)]
struct CallsiteInterestLayer;

impl<S> tracing_subscriber::Layer<S> for CallsiteInterestLayer
where
    S: tracing::Subscriber,
{
    fn register_callsite(
        &self,
        _: &'static tracing::Metadata<'static>,
    ) -> tracing::subscriber::Interest {
        tracing::subscriber::Interest::sometimes()
    }

    fn enabled(
        &self,
        _: &tracing::Metadata<'_>,
        _: tracing_subscriber::layer::Context<'_, S>,
    ) -> bool {
        false
    }
}

static CALLSITE_INTEREST_SUBSCRIBER: OnceLock<()> = OnceLock::new();

fn ensure_callsite_interest_subscriber() {
    use tracing_subscriber::prelude::*;

    CALLSITE_INTEREST_SUBSCRIBER.get_or_init(|| {
        let subscriber = tracing_subscriber::registry().with(CallsiteInterestLayer);
        tracing::subscriber::set_global_default(subscriber)
            .expect("tests must not set a global tracing subscriber");
    });
}

impl Write for TraceBufferWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut output = self
            .0
            .lock()
            .map_err(|_| io::Error::other("trace buffer lock was poisoned"))?;
        output.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) fn capture_json_events<T>(
    level: tracing::Level,
    operation: impl FnOnce() -> T,
) -> (T, Vec<serde_json::Value>) {
    use tracing_subscriber::prelude::*;

    ensure_callsite_interest_subscriber();

    let log_output = Arc::new(Mutex::new(Vec::new()));
    let writer_output = log_output.clone();
    let fmt_layer = tracing_subscriber::fmt::layer()
        .json()
        .flatten_event(true)
        .without_time()
        .with_level(false)
        .with_target(false)
        .with_writer(move || TraceBufferWriter(writer_output.clone()))
        .with_filter(tracing_subscriber::filter::dynamic_filter_fn(
            move |metadata, _| *metadata.level() == level,
        ));
    let subscriber = tracing_subscriber::registry().with(fmt_layer);
    let result = tracing::subscriber::with_default(subscriber, operation);
    let log_output = log_output.lock().expect("trace buffer lock").clone();
    let log_events = String::from_utf8(log_output)
        .expect("trace output should be UTF-8")
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<Vec<serde_json::Value>, _>>()
        .expect("trace output should contain JSON events");

    (result, log_events)
}

#[cfg(test)]
pub(crate) async fn capture_json_events_async<T>(
    level: tracing::Level,
    operation: impl Future<Output = T>,
) -> (T, Vec<serde_json::Value>) {
    use tracing::instrument::WithSubscriber;
    use tracing_subscriber::prelude::*;

    ensure_callsite_interest_subscriber();

    let log_output = Arc::new(Mutex::new(Vec::new()));
    let writer_output = log_output.clone();
    let fmt_layer = tracing_subscriber::fmt::layer()
        .json()
        .flatten_event(true)
        .without_time()
        .with_level(false)
        .with_target(false)
        .with_writer(move || TraceBufferWriter(writer_output.clone()))
        .with_filter(tracing_subscriber::filter::dynamic_filter_fn(
            move |metadata, _| *metadata.level() == level,
        ));
    let subscriber = tracing_subscriber::registry().with(fmt_layer);
    let result = operation.with_subscriber(subscriber).await;

    let log_output = log_output.lock().expect("trace buffer lock").clone();
    let log_events = String::from_utf8(log_output)
        .expect("trace output should be UTF-8")
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<Vec<serde_json::Value>, _>>()
        .expect("trace output should contain JSON events");

    (result, log_events)
}
