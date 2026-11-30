//! The `--debug` request trace: one stderr line per physical HTTP attempt.
use std::{
    fmt,
    sync::atomic::{AtomicU64, Ordering},
};
use tracing::{
    Event, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{
    fmt::{FmtContext, FormatEvent, FormatFields, format::Writer},
    registry::LookupSpan,
};

pub fn start() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter("remarkable_cloud::http=debug")
        .event_format(RequestLine::default())
        .with_writer(std::io::stderr)
        .try_init();
}

#[derive(Default)]
struct RequestLine {
    count: AtomicU64,
}

#[derive(Default)]
struct Attempt {
    method: String,
    path: String,
    filename: String,
    outcome: String,
    status: Option<u16>,
    elapsed_ms: u64,
}
impl Visit for Attempt {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        let target = match field.name() {
            "method" => &mut self.method,
            "path" => &mut self.path,
            "filename" => &mut self.filename,
            "outcome" => &mut self.outcome,
            _ => return,
        };
        *target = format!("{value:?}");
    }
    fn record_str(&mut self, field: &Field, value: &str) {
        self.record_debug(field, &format_args!("{value}"));
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        match field.name() {
            "status" => self.status = u16::try_from(value).ok(),
            "elapsed_ms" => self.elapsed_ms = value,
            _ => {}
        }
    }
}

impl<S, N> FormatEvent<S, N> for RequestLine
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        _: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let mut attempt = Attempt::default();
        event.record(&mut attempt);
        let number = self.count.fetch_add(1, Ordering::Relaxed) + 1;
        write!(
            writer,
            "[API #{number}] {} {}",
            attempt.method, attempt.path
        )?;
        if !attempt.filename.is_empty() {
            write!(writer, " ({})", attempt.filename)?;
        }
        let result = match (attempt.outcome.as_str(), attempt.status) {
            ("response", Some(status)) => {
                let reason = reqwest::StatusCode::from_u16(status)
                    .ok()
                    .and_then(|status| status.canonical_reason())
                    .unwrap_or_default();
                format!("{status} {reason}")
            }
            (outcome, _) => format!("ERR: {outcome}"),
        };
        writeln!(writer, " -> {result} ({}ms)", attempt.elapsed_ms)
    }
}
