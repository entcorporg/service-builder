//! What the measured steps tell: how many times each ran, how long it took, and whether the flow went on after it.
//!
//! A step with a `metric` name is wrapped by [`measure`]: `sb_step_runs_total{service, step, outcome}` counts its runs
//! (`ok`: the flow went on; `stopped`: the step ended it, by an error, a refusal or a response) and
//! `sb_step_duration_seconds{service, step}` is the histogram of their durations. The numbers are kept in memory, by
//! instance, and leave by the exporters the project turned on ([`init`]):
//!
//! * **Prometheus**: `GET /metrics` on `METRICS_PORT`, in the text format. Like the ready-made services, it asks for
//!   `Authorization: Bearer $METRICS_TOKEN` and answers nobody without a token, unless `METRICS_ALLOW_OPEN=true`.
//! * **OTLP** (OpenTelemetry): the same numbers pushed as OTLP/HTTP JSON to `OTEL_EXPORTER_OTLP_METRICS_ENDPOINT`, or
//!   `OTEL_EXPORTER_OTLP_ENDPOINT` + `/v1/metrics` (`http://localhost:4318` by default), every
//!   `OTEL_METRIC_EXPORT_INTERVAL` milliseconds (60000), with the headers of `OTEL_EXPORTER_OTLP_HEADERS`.
//! * **Loki**: one line per run (`{"duration_ms": ..., "trace_id": "..."}`, the trace of the request the step ran for, see
//!   [`crate::trace`]) in the stream `{service, step, outcome}`, pushed to
//!   `LOKI_URL` + `/loki/api/v1/push` every `LOKI_PUSH_EVERY_MS` (2000); `LOKI_TENANT` is sent as `X-Scope-OrgID` and
//!   `LOKI_AUTH` as `Authorization`. Lines wait in memory (10 000 at most, the oldest leave first).
//!
//! The dead-letter topics of the consumers leave with them (see [`crate::dead_letters`]).
//!
//! Measuring never fails a flow: an exporter that cannot send says so in the log and tries again.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The upper bounds of the histogram, in seconds (a last bucket takes the rest).
pub const BOUNDS: [f64; 12] = [
    0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
];

/// The lines kept for Loki while it cannot be reached.
const LOKI_QUEUE: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exporter {
    Prometheus,
    Otlp,
    Loki,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Series {
    ok: u64,
    stopped: u64,
    /// Runs per bucket (not cumulated), the last one for what is over the last bound.
    buckets: [u64; BOUNDS.len() + 1],
    sum: f64,
}

impl Series {
    fn count(&self) -> u64 {
        self.ok + self.stopped
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Line {
    step: &'static str,
    ok: bool,
    at_nanos: u128,
    seconds: f64,
    /// The trace of the request the step ran for.
    trace_id: Option<String>,
}

#[derive(Default)]
struct State {
    service: String,
    /// What names this instance to an OTLP collector, `service.name` first.
    resource: Vec<(String, String)>,
    started_nanos: u128,
    series: BTreeMap<&'static str, Series>,
    /// The runs to tell Loki, when it is one of the exporters.
    lines: Option<std::collections::VecDeque<Line>>,
    dropped: u64,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default()))
}

fn lock() -> std::sync::MutexGuard<'static, State> {
    state().lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default()
}

/// A run of a measured step, from [`measure`] to [`Run::done`]. Dropped before `done` (the step returned an error,
/// refused or answered), it counts as `stopped`.
#[must_use = "a run is counted `ok` by `done()`, `stopped` when it is dropped"]
pub struct Run {
    step: &'static str,
    started: Instant,
    ok: bool,
}

/// Starts to measure a run of the step named `step`.
pub fn measure(step: &'static str) -> Run {
    Run {
        step,
        started: Instant::now(),
        ok: false,
    }
}

impl Run {
    /// The step is over and the flow goes on.
    pub fn done(mut self) {
        self.ok = true;
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        record(self.step, self.started.elapsed(), self.ok);
    }
}

fn record(step: &'static str, took: Duration, ok: bool) {
    let seconds = took.as_secs_f64();
    let mut state = lock();
    let series = state.series.entry(step).or_default();
    if ok {
        series.ok += 1;
    } else {
        series.stopped += 1;
    }
    let bucket = BOUNDS
        .iter()
        .position(|bound| seconds <= *bound)
        .unwrap_or(BOUNDS.len());
    series.buckets[bucket] += 1;
    series.sum += seconds;
    if state.lines.is_some() {
        let line = Line {
            step,
            ok,
            at_nanos: now_nanos(),
            seconds,
            trace_id: crate::trace::current().map(|trace| trace.trace_id),
        };
        let full = state.lines.as_ref().is_some_and(|l| l.len() >= LOKI_QUEUE);
        if full {
            state.dropped += 1;
        }
        if let Some(lines) = state.lines.as_mut() {
            if full {
                lines.pop_front();
            }
            lines.push_back(line);
        }
    }
}

fn outcome(ok: bool) -> &'static str {
    if ok { "ok" } else { "stopped" }
}

/// A label value, escaped for the text format of Prometheus.
fn escaped(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

/// The numbers in the text format of Prometheus.
pub fn prometheus() -> String {
    let state = lock();
    let service = escaped(&state.service);
    let mut out = String::new();
    out.push_str("# HELP sb_step_runs_total Runs of the measured steps, by outcome (ok: the flow went on; stopped: the step ended it).\n");
    out.push_str("# TYPE sb_step_runs_total counter\n");
    for (step, series) in &state.series {
        for (ok, runs) in [(true, series.ok), (false, series.stopped)] {
            out.push_str(&format!(
                "sb_step_runs_total{{service=\"{service}\",step=\"{step}\",outcome=\"{}\"}} {runs}\n",
                outcome(ok)
            ));
        }
    }
    out.push_str("# HELP sb_step_duration_seconds How long the measured steps took.\n");
    out.push_str("# TYPE sb_step_duration_seconds histogram\n");
    for (step, series) in &state.series {
        let mut cumulated = 0;
        for (i, runs) in series.buckets.iter().enumerate() {
            cumulated += runs;
            let le = match BOUNDS.get(i) {
                Some(bound) => bound.to_string(),
                None => "+Inf".to_string(),
            };
            out.push_str(&format!(
                "sb_step_duration_seconds_bucket{{service=\"{service}\",step=\"{step}\",le=\"{le}\"}} {cumulated}\n"
            ));
        }
        out.push_str(&format!(
            "sb_step_duration_seconds_sum{{service=\"{service}\",step=\"{step}\"}} {}\n",
            series.sum
        ));
        out.push_str(&format!(
            "sb_step_duration_seconds_count{{service=\"{service}\",step=\"{step}\"}} {}\n",
            series.count()
        ));
    }
    out.push_str(&crate::dead_letters::prometheus());
    out
}

/// The numbers as an OTLP `ExportMetricsServiceRequest` in JSON (cumulative since the service started).
pub fn otlp() -> serde_json::Value {
    use serde_json::json;
    let state = lock();
    let (start, now) = (state.started_nanos.to_string(), now_nanos().to_string());
    let text = |key: &str, value: &str| json!({ "key": key, "value": { "stringValue": value } });
    let mut runs = vec![];
    let mut durations = vec![];
    for (step, series) in &state.series {
        for (ok, count) in [(true, series.ok), (false, series.stopped)] {
            runs.push(json!({
                "attributes": [text("step", step), text("outcome", outcome(ok))],
                "startTimeUnixNano": start,
                "timeUnixNano": now,
                "asInt": count.to_string(),
            }));
        }
        durations.push(json!({
            "attributes": [text("step", step)],
            "startTimeUnixNano": start,
            "timeUnixNano": now,
            "count": series.count().to_string(),
            "sum": series.sum,
            "bucketCounts": series.buckets.iter().map(u64::to_string).collect::<Vec<_>>(),
            "explicitBounds": BOUNDS,
        }));
    }
    let mut metrics = vec![
        json!({
            "name": "sb.step.runs",
            "description": "Runs of the measured steps, by outcome.",
            "unit": "{run}",
            "sum": { "aggregationTemporality": 2, "isMonotonic": true, "dataPoints": runs },
        }),
        json!({
            "name": "sb.step.duration",
            "description": "How long the measured steps took.",
            "unit": "s",
            "histogram": { "aggregationTemporality": 2, "dataPoints": durations },
        }),
    ];
    metrics.extend(crate::dead_letters::otlp(&start, &now));
    json!({
        "resourceMetrics": [{
            "resource": { "attributes": resource_attributes(&state) },
            "scopeMetrics": [{
                "scope": { "name": "eda-runtime" },
                "metrics": metrics,
            }],
        }],
    })
}

fn duration_ms(line: &Line) -> f64 {
    (line.seconds * 1e6).round() / 1e3
}

/// The body of a push to Loki for these runs: one stream per step and outcome.
fn loki_body(service: &str, lines: &[Line]) -> serde_json::Value {
    let mut streams: BTreeMap<(&str, bool), Vec<serde_json::Value>> = BTreeMap::new();
    for line in lines {
        streams.entry((line.step, line.ok)).or_default().push(serde_json::json!([
            line.at_nanos.to_string(),
            match &line.trace_id {
                Some(trace_id) => serde_json::json!({ "duration_ms": duration_ms(line), "trace_id": trace_id }),
                None => serde_json::json!({ "duration_ms": duration_ms(line) }),
            }
            .to_string(),
        ]));
    }
    serde_json::json!({
        "streams": streams.into_iter().map(|((step, ok), values)| serde_json::json!({
            "stream": { "service": service, "step": step, "outcome": outcome(ok), "source": "sb_step" },
            "values": values,
        })).collect::<Vec<_>>(),
    })
}

/// Whether a scrape may read the numbers: the token, compared without telling where it differs.
fn allowed(authorization: Option<&str>, token: Option<&str>, open: bool) -> bool {
    use sha2::{Digest, Sha256};
    match token.filter(|t| !t.is_empty()) {
        Some(token) => authorization
            .and_then(|a| a.strip_prefix("Bearer "))
            .is_some_and(|given| Sha256::digest(given.as_bytes()) == Sha256::digest(token.as_bytes())),
        None => open,
    }
}

/// The attributes of the OTLP resource: those [`init`] computed, or the name of the service alone before it.
fn resource_attributes(state: &State) -> Vec<serde_json::Value> {
    let text = |key: &str, value: &str| serde_json::json!({ "key": key, "value": { "stringValue": value } });
    if state.resource.is_empty() {
        return vec![text("service.name", &state.service)];
    }
    state.resource.iter().map(|(name, value)| text(name, value)).collect()
}

/// What an instance says of itself, as the OpenTelemetry SDKs read it: `OTEL_SERVICE_NAME` wins over the `service.name` of
/// `OTEL_RESOURCE_ATTRIBUTES` (`name=value,name=value`), which wins over the name of the design. `service.instance.id` is
/// always there (`instance` unless the environment gives one): without it a collector merges the cumulative series of the
/// replicas of a service, whose counters then overwrite each other.
fn resource(service: &str, name: Option<String>, attributes: Option<String>, instance: &str) -> Vec<(String, String)> {
    let mut given: Vec<(String, String)> = Vec::new();
    for pair in attributes.as_deref().unwrap_or("").split(',') {
        if let Some((key, value)) = pair.split_once('=') {
            let (key, value) = (key.trim(), value.trim());
            if !key.is_empty() && !given.iter().any(|(k, _)| k == key) {
                given.push((key.to_string(), value.to_string()));
            }
        }
    }
    let take = |given: &mut Vec<(String, String)>, key: &str| {
        given.iter().position(|(k, _)| k == key).map(|at| given.remove(at).1).filter(|v| !v.is_empty())
    };
    let from_attributes = take(&mut given, "service.name");
    let service_name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).or(from_attributes).unwrap_or_else(|| service.to_string());
    let instance_id = take(&mut given, "service.instance.id").unwrap_or_else(|| instance.to_string());
    let mut out = vec![("service.name".to_string(), service_name), ("service.instance.id".to_string(), instance_id)];
    out.extend(given);
    out
}

/// Names the service, remembers when it started, and starts the exporters. `port` is where Prometheus scrapes when
/// `METRICS_PORT` says nothing else. Call once, in `main`, inside the Tokio runtime.
pub fn init(service: &str, exporters: &[Exporter], port: u16) {
    {
        let mut state = lock();
        state.service = service.to_string();
        state.resource = resource(
            service,
            std::env::var("OTEL_SERVICE_NAME").ok(),
            std::env::var("OTEL_RESOURCE_ATTRIBUTES").ok(),
            &uuid::Uuid::new_v4().to_string(),
        );
        state.started_nanos = now_nanos();
        if exporters.contains(&Exporter::Loki) {
            state.lines = Some(Default::default());
        }
    }
    if exporters.contains(&Exporter::Prometheus) {
        let port = std::env::var("METRICS_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(port);
        tokio::spawn(async move {
            if let Err(error) = serve(port).await {
                tracing::error!(%error, port, "the metrics are not served");
            }
        });
    }
    #[cfg(feature = "metrics-push")]
    {
        if exporters.contains(&Exporter::Otlp) {
            tokio::spawn(push::otlp());
        }
        if exporters.contains(&Exporter::Loki) {
            tokio::spawn(push::loki());
        }
    }
}

/// Answers `GET /metrics` on `port`, to whoever has the token.
async fn serve(port: u16) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    let token = std::env::var("METRICS_TOKEN").ok();
    let open = std::env::var("METRICS_ALLOW_OPEN").is_ok_and(|v| v == "true");
    if token.as_deref().is_none_or(str::is_empty) && !open {
        tracing::warn!("no METRICS_TOKEN: /metrics answers 401 to everyone (METRICS_ALLOW_OPEN=true opens it)");
    }
    tracing::info!(port, "metrics on /metrics");
    serve_on(listener, token, open).await
}

async fn serve_on(
    listener: tokio::net::TcpListener,
    token: Option<String>,
    open: bool,
) -> std::io::Result<()> {
    loop {
        let (stream, _) = listener.accept().await?;
        let token = token.clone();
        tokio::spawn(async move {
            let _ = tokio::time::timeout(Duration::from_secs(5), answer(stream, token, open)).await;
        });
    }
}

/// One request, one answer, and the connection is closed: a scrape asks for nothing more.
async fn answer(
    mut stream: tokio::net::TcpStream,
    token: Option<String>,
    open: bool,
) -> std::io::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut head = Vec::new();
    let mut chunk = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < 8192 {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        head.extend_from_slice(&chunk[..n]);
    }
    let head = String::from_utf8_lossy(&head);
    let mut lines = head.split("\r\n");
    let mut request = lines.next().unwrap_or_default().split(' ');
    let (method, target) = (request.next().unwrap_or_default(), request.next().unwrap_or_default());
    let authorization = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
        .map(|(_, value)| value.trim());
    let path = target.split('?').next().unwrap_or_default();
    let (status, kind, body) = if method != "GET" || path != "/metrics" {
        ("404 Not Found", "text/plain", String::new())
    } else if !allowed(authorization, token.as_deref(), open) {
        ("401 Unauthorized", "text/plain", String::new())
    } else {
        ("200 OK", "text/plain; version=0.0.4; charset=utf-8", prometheus())
    };
    let answer = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(answer.as_bytes()).await?;
    stream.shutdown().await
}

#[cfg(feature = "metrics-push")]
mod push {
    use super::*;

    fn env_ms(key: &str, default: u64) -> Duration {
        Duration::from_millis(
            std::env::var(key)
                .ok()
                .and_then(|v| v.parse().ok())
                .filter(|ms| *ms > 0)
                .unwrap_or(default),
        )
    }

    /// Says a failure once, then again only after a success: a collector that is down is not a line per push.
    fn tell(failing: &mut bool, to: &str, result: Result<(), String>) {
        match result {
            Ok(()) => *failing = false,
            Err(error) if !*failing => {
                *failing = true;
                tracing::warn!(%error, to, "the metrics could not be sent; trying again");
            }
            Err(_) => {}
        }
    }

    async fn post(
        client: &reqwest::Client,
        url: &str,
        headers: &[(String, String)],
        body: &serde_json::Value,
    ) -> Result<(), String> {
        let mut request = client.post(url).json(body);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let response = request.send().await.map_err(|e| e.to_string())?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(format!("HTTP {}", response.status()))
        }
    }

    fn client() -> reqwest::Client {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_default()
    }

    pub async fn otlp() {
        let url = std::env::var("OTEL_EXPORTER_OTLP_METRICS_ENDPOINT").unwrap_or_else(|_| {
            let base = std::env::var("OTEL_EXPORTER_OTLP_ENDPOINT")
                .unwrap_or_else(|_| "http://localhost:4318".into());
            format!("{}/v1/metrics", base.trim_end_matches('/'))
        });
        // `name=value,name=value`, as the OpenTelemetry SDKs read it.
        let headers: Vec<(String, String)> = std::env::var("OTEL_EXPORTER_OTLP_HEADERS")
            .unwrap_or_default()
            .split(',')
            .filter_map(|pair| pair.split_once('='))
            .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
            .collect();
        let every = env_ms("OTEL_METRIC_EXPORT_INTERVAL", 60_000);
        let client = client();
        let mut failing = false;
        tracing::info!(%url, "metrics pushed in OTLP");
        loop {
            tokio::time::sleep(every).await;
            let body = super::otlp();
            tell(&mut failing, &url, post(&client, &url, &headers, &body).await);
        }
    }

    pub async fn loki() {
        let Ok(base) = std::env::var("LOKI_URL") else {
            tracing::warn!("no LOKI_URL: the runs of the measured steps are not sent to Loki");
            lock().lines = None;
            return;
        };
        let url = format!("{}/loki/api/v1/push", base.trim_end_matches('/'));
        let mut headers = vec![];
        if let Ok(tenant) = std::env::var("LOKI_TENANT") {
            headers.push(("X-Scope-OrgID".to_string(), tenant));
        }
        if let Ok(auth) = std::env::var("LOKI_AUTH") {
            headers.push(("Authorization".to_string(), auth));
        }
        let every = env_ms("LOKI_PUSH_EVERY_MS", 2_000);
        let client = client();
        let mut failing = false;
        tracing::info!(%url, "runs of the measured steps pushed to Loki");
        loop {
            tokio::time::sleep(every).await;
            let (service, lines, dropped) = {
                let mut state = lock();
                let lines: Vec<Line> = state.lines.as_mut().map(|l| l.drain(..).collect()).unwrap_or_default();
                (state.service.clone(), lines, std::mem::take(&mut state.dropped))
            };
            if dropped > 0 {
                tracing::warn!(dropped, "runs left out: Loki did not take them in time");
            }
            if lines.is_empty() {
                continue;
            }
            let sent = post(&client, &url, &headers, &loki_body(&service, &lines)).await;
            if sent.is_err() {
                // Back in the queue, before what ran meanwhile, as long as there is room.
                let mut state = lock();
                let state = &mut *state;
                if let Some(queue) = state.lines.as_mut() {
                    for line in lines.into_iter().rev() {
                        if queue.len() >= LOKI_QUEUE {
                            state.dropped += 1;
                        } else {
                            queue.push_front(line);
                        }
                    }
                }
            }
            tell(&mut failing, &url, sent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers are one per process: the tests that read them run one at a time, on names of their own.
    fn alone() -> std::sync::MutexGuard<'static, ()> {
        static ALONE: Mutex<()> = Mutex::new(());
        ALONE.lock().unwrap_or_else(|p| p.into_inner())
    }

    #[test]
    fn a_run_counts_ok_when_done_and_stopped_when_dropped() {
        let _alone = alone();
        lock().service = "Orders \"eu\"".into();
        measure("t_hash").done();
        measure("t_hash").done();
        drop(measure("t_hash"));
        record("t_slow", Duration::from_secs(30), true);
        let text = prometheus();
        assert!(text.contains(r#"sb_step_runs_total{service="Orders \"eu\"",step="t_hash",outcome="ok"} 2"#), "{text}");
        assert!(text.contains(r#"step="t_hash",outcome="stopped"} 1"#));
        assert!(text.contains(r#"sb_step_duration_seconds_count{service="Orders \"eu\"",step="t_hash"} 3"#));
        // Cumulated buckets: a quick run is in every one, a run over the last bound in `+Inf` only.
        assert!(text.contains(r#"step="t_hash",le="0.001"} 3"#), "{text}");
        assert!(text.contains(r#"step="t_slow",le="10"} 0"#));
        assert!(text.contains(r#"step="t_slow",le="+Inf"} 1"#));
        assert!(text.contains("# TYPE sb_step_duration_seconds histogram"));
    }

    #[test]
    fn an_instance_names_itself_so_that_replicas_do_not_overwrite_each_other() {
        let pairs = |r: Vec<(String, String)>| r.into_iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>();
        assert_eq!(pairs(resource("Orders", None, None, "i-1")), ["service.name=Orders", "service.instance.id=i-1"]);
        // The environment wins, as with the OpenTelemetry SDKs, and its other attributes follow.
        assert_eq!(
            pairs(resource("Orders", None, Some("deployment.environment=prod, service.name=shop ,service.instance.id=pod-7,broken".into()), "i-1")),
            ["service.name=shop", "service.instance.id=pod-7", "deployment.environment=prod"]
        );
        assert_eq!(
            pairs(resource("Orders", Some("named".into()), Some("service.name=shop".into()), "i-1")),
            ["service.name=named", "service.instance.id=i-1"]
        );
        let _alone = alone();
        {
            let mut state = lock();
            state.service = "Orders".into();
            state.resource = resource("Orders", None, None, "i-2");
        }
        let attributes = otlp()["resourceMetrics"][0]["resource"]["attributes"].clone();
        lock().resource.clear();
        assert_eq!(attributes[0]["value"]["stringValue"], "Orders");
        assert_eq!(attributes[1]["key"], "service.instance.id");
        assert_eq!(attributes[1]["value"]["stringValue"], "i-2");
    }

    #[test]
    fn the_otlp_request_carries_a_cumulative_sum_and_a_histogram() {
        let _alone = alone();
        {
            let mut state = lock();
            state.service = "Orders".into();
            state.started_nanos = 42;
        }
        record("t_otlp", Duration::from_millis(20), true);
        record("t_otlp", Duration::from_millis(700), false);
        let body = otlp();
        let resource = &body["resourceMetrics"][0];
        assert_eq!(resource["resource"]["attributes"][0]["value"]["stringValue"], "Orders");
        let metrics = &resource["scopeMetrics"][0]["metrics"];
        assert_eq!(metrics[0]["name"], "sb.step.runs");
        assert_eq!(metrics[0]["sum"]["aggregationTemporality"], 2);
        assert_eq!(metrics[0]["sum"]["isMonotonic"], true);
        let points = metrics[0]["sum"]["dataPoints"].as_array().unwrap();
        let of = |outcome: &str| {
            points
                .iter()
                .find(|p| p["attributes"][0]["value"]["stringValue"] == "t_otlp" && p["attributes"][1]["value"]["stringValue"] == outcome)
                .unwrap()
        };
        // 64-bit integers are texts in OTLP JSON.
        assert_eq!(of("ok")["asInt"], "1");
        assert_eq!(of("stopped")["asInt"], "1");
        assert_eq!(of("ok")["startTimeUnixNano"], "42");
        let histogram = metrics[1]["histogram"]["dataPoints"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["attributes"][0]["value"]["stringValue"] == "t_otlp")
            .unwrap();
        assert_eq!(histogram["count"], "2");
        assert_eq!(histogram["explicitBounds"].as_array().unwrap().len(), BOUNDS.len());
        let buckets = histogram["bucketCounts"].as_array().unwrap();
        assert_eq!(buckets.len(), BOUNDS.len() + 1);
        assert_eq!(buckets[3], "1"); // 20 ms: (0.01, 0.025]
        assert_eq!(buckets[8], "1"); // 700 ms: (0.5, 1]
    }

    #[test]
    fn loki_gets_one_stream_per_step_and_outcome_and_the_queue_is_bounded() {
        let _alone = alone();
        let line = |step, ok, at| Line { step, ok, at_nanos: at, seconds: 0.0125, trace_id: None };
        let traced = Line { trace_id: Some("4bf92f3577b34da6a3ce929d0e0e4736".into()), ..line("a", false, 3) };
        let body = loki_body("Orders", &[line("a", true, 1), line("a", true, 2), traced]);
        let streams = body["streams"].as_array().unwrap();
        assert_eq!(streams.len(), 2);
        let ok = streams.iter().find(|s| s["stream"]["outcome"] == "ok").unwrap();
        assert_eq!(ok["stream"]["service"], "Orders");
        assert_eq!(ok["stream"]["step"], "a");
        assert_eq!(ok["values"][1][0], "2");
        assert_eq!(ok["values"][0][1], r#"{"duration_ms":12.5}"#);
        let stopped = streams.iter().find(|s| s["stream"]["outcome"] == "stopped").unwrap();
        assert_eq!(stopped["values"][0][1], r#"{"duration_ms":12.5,"trace_id":"4bf92f3577b34da6a3ce929d0e0e4736"}"#);

        lock().lines = Some(Default::default());
        for _ in 0..LOKI_QUEUE + 5 {
            record("t_loki", Duration::ZERO, true);
        }
        let mut state = lock();
        assert_eq!(state.lines.as_ref().unwrap().len(), LOKI_QUEUE);
        // (At least: a test that serves the numbers may record a run meanwhile.)
        assert!(state.dropped >= 5);
        state.lines = None;
        state.dropped = 0;
    }

    #[test]
    fn a_scrape_needs_the_token_unless_the_metrics_are_open() {
        assert!(allowed(Some("Bearer s3cret"), Some("s3cret"), false));
        assert!(!allowed(Some("Bearer other"), Some("s3cret"), false));
        assert!(!allowed(Some("s3cret"), Some("s3cret"), false));
        assert!(!allowed(None, Some("s3cret"), true));
        assert!(!allowed(None, None, false));
        assert!(!allowed(None, Some(""), false));
        assert!(allowed(None, None, true));
    }

    #[tokio::test]
    async fn the_numbers_are_served_on_metrics_and_nothing_else() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(serve_on(listener, Some("tok".into()), false));
        measure("t_served").done();
        let ask = |request: String| async move {
            let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            stream.write_all(request.as_bytes()).await.unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).await.unwrap();
            answer
        };
        let ok = ask("GET /metrics HTTP/1.1\r\nHost: x\r\nauthorization: Bearer tok\r\n\r\n".into()).await;
        assert!(ok.starts_with("HTTP/1.1 200 OK\r\n"), "{ok}");
        assert!(ok.contains("text/plain; version=0.0.4"));
        assert!(ok.contains(r#"step="t_served",outcome="ok"} 1"#), "{ok}");
        let length: usize = ok
            .split("\r\n")
            .find_map(|l| l.strip_prefix("Content-Length: "))
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(ok.split_once("\r\n\r\n").unwrap().1.len(), length);
        assert!(ask("GET /metrics HTTP/1.1\r\n\r\n".into()).await.starts_with("HTTP/1.1 401 "));
        assert!(ask("GET /other HTTP/1.1\r\nAuthorization: Bearer tok\r\n\r\n".into()).await.starts_with("HTTP/1.1 404 "));
        assert!(ask("POST /metrics HTTP/1.1\r\nAuthorization: Bearer tok\r\n\r\n".into()).await.starts_with("HTTP/1.1 404 "));
    }
}
