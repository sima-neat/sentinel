//! Contract tests for the `/v1` API and its metric keys.
//!
//! Each case sends a request to the real API server, running on the fixed
//! cache and saved runs in `contract/v1/fixtures`, and checks the response
//! twice:
//!
//! - against `contract/v1/current/<case>.json`, exactly. Any change, an added
//!   field included, fails until the file is regenerated with
//!   `UPDATE_CONTRACT=1 cargo test contract`, so every change to a response
//!   shows up in review.
//! - against every `contract/v1/released/<version>/<case>.json`, for
//!   compatibility. A field may be added, but a released field may not be
//!   removed, renamed, or change type or value. Released files are never
//!   regenerated: a failure here is a breaking change.
//!
//! Values that differ on every run, such as the ID and start time of a trace
//! the test starts, are replaced by a placeholder for their JSON type, such as
//! `"<string>"`, before comparing. See `contract/README.md`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Map, Value};

use crate::peripherals::{Peripheral, Provider, ProviderError};

const UPDATE_ENV: &str = "UPDATE_CONTRACT";
/// The contract file for metric keys, checked by `metric_keys_match_the_contract`.
const METRIC_KEYS: &str = "metric_keys";
/// The contract file for the peripherals catalog, checked by
/// `peripherals_catalog_matches_the_contract`.
const CATALOG: &str = "peripherals_catalog";
/// Contract files that are not API cases, each checked by its own test.
const DOCUMENTS: [&str; 2] = [METRIC_KEYS, CATALOG];

fn contract_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("contract/v1")
}

fn updating() -> bool {
    std::env::var_os(UPDATE_ENV).is_some()
}

/// One recorded response, as stored in a contract file.
fn document(request: &str, status: u16, body: Value) -> Value {
    json!({"request": request, "status": status, "body": body})
}

/// Replace the value of every field named in `volatile`, at any depth, with a
/// placeholder for its JSON type. `null` stays `null`.
fn normalize(value: &mut Value, volatile: &[&str]) {
    match value {
        Value::Object(map) => {
            for (key, field) in map.iter_mut() {
                if volatile.contains(&key.as_str()) {
                    *field = placeholder(field);
                } else {
                    normalize(field, volatile);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| normalize(item, volatile)),
        _ => {}
    }
}

fn placeholder(value: &Value) -> Value {
    match value {
        Value::Null => Value::Null,
        Value::Bool(_) => json!("<bool>"),
        Value::Number(_) => json!("<number>"),
        Value::String(_) => json!("<string>"),
        Value::Array(_) => json!("<array>"),
        Value::Object(_) => json!("<object>"),
    }
}

/// Differences that would break a client written against `expected`: a
/// missing field, a shorter array, or a changed value or type. Fields and
/// array items that `actual` adds are allowed.
fn breaking_changes(expected: &Value, actual: &Value) -> Vec<String> {
    let mut changes = Vec::new();
    compare(expected, actual, "", &mut changes);
    changes
}

fn compare(expected: &Value, actual: &Value, path: &str, changes: &mut Vec<String>) {
    match (expected, actual) {
        (Value::Object(expected), Value::Object(actual)) => {
            for (key, value) in expected {
                let path = format!("{path}/{key}");
                match actual.get(key) {
                    Some(found) => compare(value, found, &path, changes),
                    None => changes.push(format!("{path}: removed")),
                }
            }
        }
        (Value::Array(expected), Value::Array(actual)) => {
            if actual.len() < expected.len() {
                changes.push(format!(
                    "{path}: {} items, expected at least {}",
                    actual.len(),
                    expected.len()
                ));
            }
            for (index, (value, found)) in expected.iter().zip(actual).enumerate() {
                compare(value, found, &format!("{path}/{index}"), changes);
            }
        }
        (expected, actual) if expected == actual => {}
        (expected, actual) => changes.push(format!(
            "{}: was {expected}, now {actual}",
            if path.is_empty() { "/" } else { path }
        )),
    }
}

/// Check `results` (case name to recorded document) against the current and
/// released contract files, or rewrite the current files when updating.
fn check_contract(results: &BTreeMap<String, Value>) {
    let current = contract_dir().join("current");
    if updating() {
        fs::create_dir_all(&current).unwrap();
        for entry in fs::read_dir(&current).unwrap() {
            let path = entry.unwrap().path();
            let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
            if is_case_file(&path)
                && !results.contains_key(&stem)
                && !DOCUMENTS.contains(&stem.as_str())
            {
                fs::remove_file(path).unwrap();
            }
        }
        for (name, value) in results {
            write_json(&current.join(format!("{name}.json")), value);
        }
    }

    let mut failures = Vec::new();
    for (name, value) in results {
        let path = current.join(format!("{name}.json"));
        match read_json(&path) {
            Some(expected) if &expected == value => {}
            Some(_) => failures.push(format!(
                "{}: response changed; review it, then run `{UPDATE_ENV}=1 cargo test contract`",
                relative(&path)
            )),
            None => failures.push(format!(
                "{}: missing; run `{UPDATE_ENV}=1 cargo test contract`",
                relative(&path)
            )),
        }
    }
    for path in case_files(&current) {
        let stem = path.file_stem().unwrap().to_str().unwrap();
        if !results.contains_key(stem) && !DOCUMENTS.contains(&stem) {
            failures.push(format!("{}: no test produces this case", relative(&path)));
        }
    }
    failures.extend(released_breaks(results, |stem| !DOCUMENTS.contains(&stem)));
    assert!(failures.is_empty(), "\n{}\n", failures.join("\n"));
}

/// Check one contract document, such as the metric keys, exactly against
/// `current/<name>.json` and for compatibility against every released one.
fn check_document(name: &str, value: Value) {
    let results = BTreeMap::from([(name.to_string(), value)]);
    let path = contract_dir().join(format!("current/{name}.json"));
    if updating() {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_json(&path, &results[name]);
    }
    let mut failures = Vec::new();
    match read_json(&path) {
        Some(expected) if expected == results[name] => {}
        Some(_) => failures.push(format!(
            "{}: changed; review it, then run `{UPDATE_ENV}=1 cargo test contract`",
            relative(&path)
        )),
        None => failures.push(format!(
            "{}: missing; run `{UPDATE_ENV}=1 cargo test contract`",
            relative(&path)
        )),
    }
    failures.extend(released_breaks(&results, |stem| stem == name));
    assert!(failures.is_empty(), "\n{}\n", failures.join("\n"));
}

/// Breaking changes against every released contract, for the released files
/// that `select` picks by name.
fn released_breaks(
    results: &BTreeMap<String, Value>,
    select: impl Fn(&str) -> bool,
) -> Vec<String> {
    let mut failures = Vec::new();
    let released = contract_dir().join("released");
    let Ok(versions) = fs::read_dir(&released) else {
        return failures;
    };
    let mut versions: Vec<_> = versions.map(|entry| entry.unwrap().path()).collect();
    versions.sort();
    for version in versions.into_iter().filter(|path| path.is_dir()) {
        for path in case_files(&version) {
            let stem = path.file_stem().unwrap().to_str().unwrap();
            if !select(stem) {
                continue;
            }
            let expected = read_json(&path).unwrap();
            let Some(actual) = results.get(stem) else {
                failures.push(format!("{}: this case no longer exists", relative(&path)));
                continue;
            };
            for change in breaking_changes(&expected, actual) {
                failures.push(format!("{}: breaking change at {change}", relative(&path)));
            }
        }
    }
    failures
}

fn is_case_file(path: &Path) -> bool {
    path.extension().and_then(|extension| extension.to_str()) == Some("json")
}

fn case_files(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .map(|entry| entry.unwrap().path())
        .filter(|path| is_case_file(path))
        .collect();
    files.sort();
    files
}

fn read_json(path: &Path) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    Some(serde_json::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display())))
}

fn write_json(path: &Path, value: &Value) {
    let mut text = serde_json::to_string_pretty(value).unwrap();
    text.push('\n');
    fs::write(path, text).unwrap();
}

fn relative(path: &Path) -> String {
    path.strip_prefix(env!("CARGO_MANIFEST_DIR"))
        .unwrap_or(path)
        .display()
        .to_string()
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            fs::copy(&path, &target).unwrap();
        }
    }
}

fn temp_root(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "sentinel-contract-{label}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&root).unwrap();
    root
}

/// Send one HTTP request over the API socket; return the status, the
/// `Content-Type` and the JSON body.
fn send(socket: &Path, method: &str, target: &str, body: Option<&str>) -> (u16, String, Value) {
    let body = body.unwrap_or("");
    send_raw(
        socket,
        &format!(
            "{method} {target} HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    )
}

fn send_raw(socket: &Path, request: &str) -> (u16, String, Value) {
    let mut stream = UnixStream::connect(socket).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (head, json) = response.split_once("\r\n\r\n").unwrap();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    let content_type = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value.trim().to_string())
        .unwrap_or_default();
    (status, content_type, serde_json::from_str(json).unwrap())
}

/// A discovery provider that finds nothing, so the peripherals routes run
/// without hardware.
struct NoDevices;

impl Provider for NoDevices {
    fn name(&self) -> &'static str {
        "contract.none"
    }
    fn subsystems(&self) -> &'static [&'static str] {
        &[]
    }
    fn discover(&mut self) -> Result<Vec<Peripheral>, ProviderError> {
        Ok(Vec::new())
    }
}

/// Records each case's normalized response, in request order.
struct Recorder {
    socket: PathBuf,
    results: BTreeMap<String, Value>,
}

impl Recorder {
    /// Send a request and record it as case `name`. `shown` is the request
    /// line stored in the contract file, for requests whose real path holds a
    /// generated ID.
    fn case(
        &mut self,
        name: &str,
        method: &str,
        target: &str,
        shown: Option<&str>,
        body: Option<&str>,
        volatile: &[&str],
    ) -> Value {
        let mut request = format!("{method} {}", shown.unwrap_or(target));
        if let Some(body) = body {
            request.push(' ');
            request.push_str(body);
        }
        let reply = send(&self.socket, method, target, body);
        self.record(name, &request, reply, volatile)
    }

    /// Record a reply as case `name`, with `request` as its stored request.
    fn record(
        &mut self,
        name: &str,
        request: &str,
        (status, content_type, response): (u16, String, Value),
        volatile: &[&str],
    ) -> Value {
        let mut normalized = response.clone();
        normalize(&mut normalized, volatile);
        let case = json!({
            "request": request,
            "status": status,
            "content_type": content_type,
            "body": normalized,
        });
        let previous = self.results.insert(name.into(), case);
        assert!(previous.is_none(), "duplicate contract case {name}");
        response
    }
}

/// Every `/v1` route, its error responses, and the request bodies clients
/// send, against the fixed fixtures.
#[test]
fn v1_responses_match_the_contract() {
    let root = temp_root("api");
    let fixtures = contract_dir().join("fixtures");
    let cache_path = root.join("cache.json");
    let runs_dir = root.join("runs");
    fs::copy(fixtures.join("cache.json"), &cache_path).unwrap();
    copy_dir(&fixtures.join("runs"), &runs_dir);

    let stopped = Arc::new(AtomicBool::new(false));
    let socket = root.join("api.sock");
    let server = crate::api::spawn(&socket, &cache_path, &runs_dir, None, stopped.clone()).unwrap();
    let worker = crate::peripherals::start(vec![Box::new(NoDevices)]).unwrap();
    let peripherals_socket = root.join("peripherals.sock");
    let peripherals_server = crate::api::spawn(
        &peripherals_socket,
        &cache_path,
        &runs_dir,
        Some(worker.handle()),
        stopped.clone(),
    )
    .unwrap();

    // Fields set from the clock or the host when the test starts a trace.
    const TRACE: &[&str] = &["id", "started_at", "ended_at", "duration_ms", "system"];
    const ERROR: &[&str] = &["error"];
    let baseline = "20261201T101000.000Z-baseline";

    let mut recorder = Recorder {
        socket: socket.clone(),
        results: BTreeMap::new(),
    };
    let r = &mut recorder;
    r.case("health", "GET", "/v1/health", None, None, &[]);
    r.case("cache", "GET", "/v1/cache", None, None, &[]);
    r.case("metrics", "GET", "/v1/metrics", None, None, &[]);
    r.case(
        "samples_latest",
        "GET",
        "/v1/samples/latest",
        None,
        None,
        &[],
    );
    r.case(
        "traces_active_none",
        "GET",
        "/v1/traces/active",
        None,
        None,
        &[],
    );
    r.case("runs", "GET", "/v1/runs", None, None, &[]);
    r.case("run_by_name", "GET", "/v1/runs/baseline", None, None, &[]);
    let by_id = format!("/v1/runs/{baseline}");
    r.case("run_by_id", "GET", &by_id, None, None, &[]);
    let compare = "/v1/compare?runs=baseline,candidate";
    r.case("compare", "GET", compare, None, None, &["generated_at"]);
    let raw = "/v1/compare?runs=baseline,candidate&raw=1";
    r.case("compare_raw", "GET", raw, None, None, &["generated_at"]);
    let raw_true = "/v1/compare?runs=baseline,candidate&raw=true";
    r.case(
        "compare_raw_true",
        "GET",
        raw_true,
        None,
        None,
        &["generated_at"],
    );
    // Run names with spaces arrive percent-encoded, in the path and the query.
    let encoded = "/v1/runs/after%20fix";
    r.case("run_by_encoded_name", "GET", encoded, None, None, &[]);
    let encoded = "/v1/compare?runs=after%20fix,baseline";
    r.case(
        "compare_encoded_names",
        "GET",
        encoded,
        None,
        None,
        &["generated_at"],
    );

    // Trace lifecycle, with the request bodies clients send.
    r.case(
        "trace_start_name_only",
        "POST",
        "/v1/traces",
        None,
        Some(r#"{"name":"contract-minimal"}"#),
        TRACE,
    );
    r.case(
        "health_with_active_trace",
        "GET",
        "/v1/health",
        None,
        None,
        TRACE,
    );
    let active = r.case(
        "traces_active",
        "GET",
        "/v1/traces/active",
        None,
        None,
        TRACE,
    );
    let active_id = active["trace"]["id"].as_str().unwrap().to_string();
    r.case(
        "runs_with_active_trace",
        "GET",
        "/v1/runs",
        None,
        None,
        TRACE,
    );
    r.case(
        "trace_start_while_active",
        "POST",
        "/v1/traces",
        None,
        Some(r#"{"name":"contract-second"}"#),
        ERROR,
    );
    r.case(
        "trace_stop_stale_id",
        "POST",
        "/v1/traces/20200101T000000.000Z-stale/stop",
        None,
        None,
        ERROR,
    );
    r.case("trace_stop", "POST", "/v1/traces/stop", None, None, TRACE);
    r.case(
        "trace_start_all_fields",
        "POST",
        "/v1/traces",
        None,
        Some(r#"{"name":"contract-full","note":"contract test","tags":["a","b"]}"#),
        TRACE,
    );
    let full = send(&socket, "GET", "/v1/traces/active", None).2;
    let full_id = full["trace"]["id"].as_str().unwrap().to_string();
    assert_ne!(full_id, active_id);
    r.case(
        "trace_stop_by_id",
        "POST",
        &format!("/v1/traces/{full_id}/stop"),
        Some("/v1/traces/{id}/stop"),
        None,
        TRACE,
    );
    // Requests up to 64 KiB are accepted, so a long note must still work.
    let note = "n".repeat(60 * 1024);
    let large = format!(r#"{{"name":"contract-large","note":"{note}"}}"#);
    let started = send(&socket, "POST", "/v1/traces", Some(&large));
    let shown = r#"POST /v1/traces {"name":"contract-large","note":"<60 KiB>"}"#;
    let large_trace: &[&str] = &[
        "id",
        "started_at",
        "ended_at",
        "duration_ms",
        "system",
        "note",
    ];
    r.record("trace_start_60_kib", shown, started, large_trace);
    r.case(
        "trace_stop_60_kib",
        "POST",
        "/v1/traces/stop",
        None,
        None,
        large_trace,
    );
    let oversized = "POST /v1/traces HTTP/1.1\r\nHost: localhost\r\nContent-Length: 70000\r\n\r\n";
    let rejected = send_raw(&socket, oversized);
    r.record(
        "request_over_64_kib",
        "POST /v1/traces <70000-byte body>",
        rejected,
        ERROR,
    );
    r.case(
        "trace_stop_none_active",
        "POST",
        "/v1/traces/stop",
        None,
        None,
        ERROR,
    );

    // Errors clients handle.
    let invalid = Some("{");
    r.case(
        "trace_start_invalid_json",
        "POST",
        "/v1/traces",
        None,
        invalid,
        ERROR,
    );
    let empty = Some(r#"{"name":"  "}"#);
    r.case(
        "trace_start_empty_name",
        "POST",
        "/v1/traces",
        None,
        empty,
        ERROR,
    );
    let taken = Some(r#"{"name":"baseline"}"#);
    r.case(
        "trace_start_name_taken",
        "POST",
        "/v1/traces",
        None,
        taken,
        ERROR,
    );
    r.case(
        "run_unknown",
        "GET",
        "/v1/runs/unknown-run",
        None,
        None,
        ERROR,
    );
    let one = "/v1/compare?runs=baseline";
    r.case("compare_one_run", "GET", one, None, None, ERROR);
    let missing = "/v1/compare?runs=baseline,unknown-run";
    r.case("compare_unknown_run", "GET", missing, None, None, ERROR);
    r.case("unknown_route", "GET", "/v1/unknown", None, None, ERROR);

    // Peripherals, with discovery disabled and running.
    r.case(
        "peripherals_disabled",
        "GET",
        "/v1/peripherals",
        None,
        None,
        ERROR,
    );
    let refresh = "/v1/peripherals/refresh";
    r.case(
        "peripherals_refresh_disabled",
        "POST",
        refresh,
        None,
        None,
        ERROR,
    );
    r.socket = peripherals_socket.clone();
    // The board block and its read errors come from the machine running the
    // test; `docs/peripherals/catalog-example.json` covers their contents.
    let scanned = &["revision", "observed_at", "board", "errors"];
    r.case("peripherals_refresh", "POST", refresh, None, None, scanned);
    r.case("peripherals", "GET", "/v1/peripherals", None, None, scanned);

    let results = std::mem::take(&mut recorder.results);
    worker.stop();
    stopped.store(true, Ordering::Relaxed);
    server.join().unwrap();
    peripherals_server.join().unwrap();
    fs::remove_dir_all(root).unwrap();

    check_contract(&results);
}

/// The key, unit and group of every metric definition, per power profile.
/// CPU core keys depend on the machine, so they collapse to
/// `cpu_core_{N}_usage_pct`.
fn metric_contract() -> Value {
    use crate::power::{power_metric_definitions, rails_for_profile, PowerConfig, PowerProfile};

    let mut profiles = Map::new();
    for profile in [PowerProfile::ModalixSom, PowerProfile::ModalixDvt] {
        let mut definitions = crate::thermal::thermal_metric_definitions();
        definitions.extend(crate::system::system_metric_definitions());
        definitions.extend(power_metric_definitions(&PowerConfig {
            profile,
            sample_interval: std::time::Duration::from_secs(1),
            rails: rails_for_profile(profile),
        }));
        let mut keys = Map::new();
        for definition in definitions {
            let key = collapse_core_key(&definition.key);
            let entry = json!({"unit": definition.unit, "group": definition.group});
            if let Some(previous) = keys.insert(key.clone(), entry.clone()) {
                assert_eq!(previous, entry, "{key} has different units or groups");
            }
        }
        profiles.insert(profile.name().into(), Value::Object(keys));
    }
    document("metric definitions", 200, Value::Object(profiles))
}

fn collapse_core_key(key: &str) -> String {
    let core = key
        .strip_prefix("cpu_core_")
        .and_then(|rest| rest.strip_suffix("_usage_pct"));
    match core {
        Some(index) if !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit()) => {
            "cpu_core_{N}_usage_pct".into()
        }
        _ => key.into(),
    }
}

/// Metric keys clients read must stay, with the same unit and group. The
/// contract covers definitions that do not depend on the machine running the
/// test; the NVMe keys, which appear only when `/media/nvme` is mounted, are
/// left out.
#[test]
fn metric_keys_match_the_contract() {
    let mut contract = metric_contract();
    for profile in contract["body"].as_object_mut().unwrap().values_mut() {
        profile
            .as_object_mut()
            .unwrap()
            .retain(|key, _| !key.starts_with("disk_nvme_"));
    }
    check_document(METRIC_KEYS, contract);
}

/// Every key a collector reports has a definition, so `/v1/metrics` describes
/// every value in `/v1/samples/latest`.
#[test]
fn collected_keys_have_definitions() {
    let mut defined: Vec<String> = crate::thermal::thermal_metric_definitions()
        .into_iter()
        .chain(crate::system::system_metric_definitions())
        .map(|definition| definition.key)
        .collect();
    defined.sort();
    let mut collected: Vec<String> = crate::thermal::ThermalCollector::new()
        .unwrap()
        .sample()
        .into_keys()
        .collect();
    let mut system = crate::system::SystemCollector::new();
    system.sample();
    collected.extend(system.sample().into_keys());
    let undefined: Vec<_> = collected
        .iter()
        .filter(|key| defined.binary_search(key).is_err())
        .collect();
    assert!(undefined.is_empty(), "no definition for {undefined:?}");
}

/// Files written by released versions of Sentinel, captured from their
/// daemons, must still be served: the live cache, completed runs, and a
/// trace left recording when the daemon stopped.
#[test]
fn files_from_released_versions_are_still_served() {
    let legacy = contract_dir().join("fixtures/released");
    let mut versions: Vec<_> = fs::read_dir(&legacy)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    versions.sort();
    assert!(!versions.is_empty(), "no files from released versions");
    for version in versions {
        let label = version.file_name().unwrap().to_str().unwrap().to_string();
        let root = temp_root(&format!("released-{label}"));
        let cache_path = root.join("cache.json");
        let runs_dir = root.join("runs");
        fs::copy(version.join("cache.json"), &cache_path).unwrap();
        copy_dir(&version.join("runs"), &runs_dir);
        crate::cache::read_cache(cache_path.to_str().unwrap())
            .unwrap_or_else(|error| panic!("{label} cache: {error:#}"));

        let stopped = Arc::new(AtomicBool::new(false));
        let socket = root.join("api.sock");
        let server =
            crate::api::spawn(&socket, &cache_path, &runs_dir, None, stopped.clone()).unwrap();
        let ok = |target: &str| {
            let (status, _, body) = send(&socket, "GET", target, None);
            assert_eq!(status, 200, "{label} {target}: {body}");
            body
        };
        for target in [
            "/v1/health",
            "/v1/cache",
            "/v1/metrics",
            "/v1/samples/latest",
        ] {
            ok(target);
        }
        let active = ok("/v1/traces/active");
        assert!(
            active["trace"].is_object(),
            "{label}: recording trace lost: {active}"
        );
        let runs = ok("/v1/runs")["runs"].as_array().unwrap().clone();
        assert!(
            runs.len() >= 2,
            "{label}: expected the completed runs and the recording one"
        );
        let names: Vec<_> = runs
            .iter()
            .map(|run| run["name"].as_str().unwrap())
            .collect();
        for name in &names {
            ok(&format!("/v1/runs/{name}"));
        }
        ok(&format!("/v1/compare?runs={}&raw=1", names.join(",")));
        let (status, _, body) = send(&socket, "POST", "/v1/traces/stop", None);
        assert_eq!(status, 200, "{label}: stop the recording trace: {body}");

        stopped.store(true, Ordering::Relaxed);
        server.join().unwrap();
        fs::remove_dir_all(root).unwrap();
    }
}

/// Keys every Linux machine can produce are reported, in the units their
/// definitions give: memory in MB and CPU usage in percent.
#[test]
fn collectors_report_linux_keys_in_their_units() {
    let mut system = crate::system::SystemCollector::new();
    system.sample();
    // Keep one core busy, so CPU usage over the interval is at least a share
    // of one core.
    let busy_until = std::time::Instant::now() + std::time::Duration::from_millis(400);
    let mut spin = 0u64;
    while std::time::Instant::now() < busy_until {
        spin = std::hint::black_box(spin.wrapping_add(1));
    }
    let values = system.sample();

    let cores = values
        .keys()
        .filter(|key| collapse_core_key(key) != **key)
        .count();
    assert!(cores > 0, "no cpu_core_N_usage_pct keys: {values:?}");
    for key in [
        "cpu_usage_pct",
        "cpu_load_1",
        "cpu_load_1_pct",
        "cpu_core_0_usage_pct",
        "linux_mem_used_mb",
        "linux_mem_used_pct",
    ] {
        let value = values.get(key).copied();
        assert!(
            value.is_some_and(f64::is_finite),
            "{key} not reported: {value:?}"
        );
    }

    let meminfo = fs::read_to_string("/proc/meminfo").unwrap();
    let field = |name: &str| -> f64 {
        meminfo
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
            .and_then(|rest| rest.split_whitespace().next()?.parse().ok())
            .unwrap_or_else(|| panic!("{name} missing from /proc/meminfo"))
    };
    let (total_kb, available_kb) = (field("MemTotal"), field("MemAvailable"));
    let used_mb = (total_kb - available_kb) / 1024.0;
    let reported_mb = values["linux_mem_used_mb"];
    assert!(
        (reported_mb - used_mb).abs() <= used_mb * 0.25 + 64.0,
        "linux_mem_used_mb is {reported_mb}, /proc/meminfo gives {used_mb} MB"
    );
    let used_pct = (total_kb - available_kb) / total_kb * 100.0;
    let reported_pct = values["linux_mem_used_pct"];
    assert!(
        (reported_pct - used_pct).abs() <= 10.0,
        "linux_mem_used_pct is {reported_pct}, /proc/meminfo gives {used_pct}%"
    );

    let usage = values["cpu_usage_pct"];
    assert!((0.0..=100.0).contains(&usage), "cpu_usage_pct is {usage}");
    // Half of one busy core, as a percentage of all cores. On machines with
    // more than 50 cores this falls below 1% and cannot tell percent from a
    // 0-1 fraction, so it is not checked there.
    let floor = 50.0 / cores as f64;
    if floor > 1.0 {
        assert!(
            usage >= floor,
            "cpu_usage_pct is {usage} with one of {cores} cores busy; expected at least {floor}"
        );
    }
}

/// `docs/peripherals/catalog-example.json` is the published peripherals
/// contract. `the_published_example_matches_the_schema` keeps it equal to
/// what Sentinel serves; this keeps it compatible with released versions.
#[test]
fn peripherals_catalog_matches_the_contract() {
    let text = include_str!("../docs/peripherals/catalog-example.json");
    let example: Value = serde_json::from_str(text).unwrap();
    check_document(
        CATALOG,
        document("docs/peripherals/catalog-example.json", 200, example),
    );
}

mod comparator {
    use super::*;

    #[test]
    fn added_fields_and_items_are_compatible() {
        let expected = json!({"a": 1, "list": [{"b": "x"}]});
        let actual = json!({"a": 1, "new": true, "list": [{"b": "x", "c": 2}, {"b": "y"}]});
        assert!(breaking_changes(&expected, &actual).is_empty());
    }

    #[test]
    fn removed_renamed_and_retyped_fields_break() {
        let expected = json!({"a": 1, "b": "x", "c": [1, 2], "d": null});
        let actual = json!({"a": "1", "renamed": "x", "c": [1], "d": 0});
        assert_eq!(
            breaking_changes(&expected, &actual),
            [
                "/a: was 1, now \"1\"",
                "/b: removed",
                "/c: 1 items, expected at least 2",
                "/d: was null, now 0",
            ]
        );
    }

    #[test]
    fn volatile_fields_keep_only_their_type() {
        let mut value = json!({"id": "x", "n": {"id": 3, "keep": "y"}, "gone": null});
        normalize(&mut value, &["id", "gone"]);
        assert_eq!(
            value,
            json!({"id": "<string>", "n": {"id": "<number>", "keep": "y"}, "gone": null})
        );
    }
}
