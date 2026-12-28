//! Axum REST API, multiplexed SSE stream, container log streamer, and embedded Svelte SPA.

use crate::storage::PendingSample;
use crate::{AppState, auth, notifications};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::Utc;
use futures_util::StreamExt;
use lumen_core::{
    AgentIngestPayload, AiServerConfig, AlertRule, DiskScanResult, FleetResponse, HostMode,
    HostRecord, SshConfigImportResult, SshImportOutcome, StreamEvent,
};
use rust_embed::RustEmbed;
use serde::Deserialize;
use serde_json::json;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio_stream::wrappers::BroadcastStream;
use tower_http::compression::CompressionLayer;
use tower_http::cors::CorsLayer;

#[derive(RustEmbed)]
#[folder = "../../web/dist"]
struct WebAssets;

pub fn router(state: Arc<AppState>, local_only: bool) -> Router {
    let protected = state.auth.is_some();
    let api = Router::new()
        .route("/api/v1/fleet", get(get_fleet))
        .route("/api/v1/updates/latest", get(crate::updates::latest))
        .route("/api/v1/hosts", get(list_hosts).post(create_host))
        .route("/api/v1/hosts/test", post(test_host))
        .route("/api/v1/hosts/ssh-config", get(discover_ssh_config))
        .route("/api/v1/hosts/import-ssh-config", post(import_ssh_config))
        .route("/api/v1/hosts/{id}", delete(delete_host))
        .route("/api/v1/hosts/{id}/snapshot", get(get_host_snapshot))
        .route("/api/v1/hosts/{id}/hardware", get(get_hardware))
        .route("/api/v1/hosts/{id}/history", get(get_host_history))
        .route("/api/v1/hosts/{id}/temperatures", get(get_temperatures))
        .route("/api/v1/hosts/{id}/gpu-memory", post(host_gpu_memory))
        .route("/api/v1/hosts/{id}/disk-scan", get(host_disk_scan))
        .route(
            "/api/v1/hosts/{host_id}/containers/{id}/{action}",
            post(host_container_action),
        )
        .route(
            "/api/v1/hosts/{host_id}/containers/{id}/logs",
            get(host_container_logs),
        )
        .route(
            "/api/v1/hosts/{host_id}/containers/{id}/logs/stream",
            get(host_container_logs_stream),
        )
        .route("/api/v1/stream", get(sse_stream))
        .route("/api/v1/containers/{id}/{action}", post(container_action))
        .route("/api/v1/containers/{id}/logs", get(container_logs))
        .route(
            "/api/v1/containers/{id}/logs/stream",
            get(container_logs_stream),
        )
        .route(
            "/api/v1/ai-servers",
            get(list_ai_servers).post(create_ai_server),
        )
        .route("/api/v1/ai-servers/{id}", delete(delete_ai_server))
        .route(
            "/api/v1/notifications",
            get(notifications::list).post(notifications::save),
        )
        .route(
            "/api/v1/notifications/delivery",
            post(notifications::set_delivery),
        )
        .route(
            "/api/v1/notifications/telegram/chats",
            post(notifications::chats),
        )
        .route("/api/v1/notifications/{id}", delete(notifications::remove))
        .route("/api/v1/notifications/{id}/test", post(notifications::test))
        .route("/api/v1/alerts", get(get_alerts))
        .route("/api/v1/alerts/profiles", post(set_monitor_profile))
        .route(
            "/api/v1/alerts/events/{id}/retire-gpu",
            post(retire_missing_gpu),
        )
        .route("/api/v1/alerts/rules", post(create_alert_rule))
        .route("/api/v1/alerts/rules/{id}", delete(delete_alert_rule))
        .route(
            "/api/v1/desktop/zoom",
            get(get_desktop_zoom).post(set_desktop_zoom),
        )
        .route("/api/v1/desktop/theme", post(set_desktop_theme))
        .route("/api/v1/auth/password", post(auth::change).layer(axum::extract::DefaultBodyLimit::max(4096)))
        .route_layer(axum::middleware::from_fn_with_state(state.clone(), auth::require_session))
        // Explicitly public entry points. Agent ingestion has independent Bearer authentication.
        .route("/healthz", get(healthz))
        .route("/api/v1/auth/session", get(auth::status))
        .route("/api/v1/auth/setup", post(auth::setup).layer(axum::extract::DefaultBodyLimit::max(4096)))
        .route("/api/v1/auth/login", post(auth::login).layer(axum::extract::DefaultBodyLimit::max(4096)))
        .route("/api/v1/auth/logout", post(auth::logout))
        .route("/api/v1/ingest", post(agent_ingest))
        .with_state(state);

    let app = Router::new()
        .merge(api)
        .fallback(serve_spa)
        .layer(CompressionLayer::new());
    if local_only {
        app.layer(axum::middleware::from_fn(guard_browser_requests::<true, true>))
    } else if protected {
        app.layer(axum::middleware::from_fn(guard_browser_requests::<false, true>))
    } else {
        app.layer(axum::middleware::from_fn(guard_browser_requests::<false, false>))
            .layer(CorsLayer::permissive())
    }
}

// The loopback server may be reached through a local SSH forward. Don't expose
// its management API to unrelated pages opened in the same browser.
async fn guard_browser_requests<const LOCAL_ONLY: bool, const SAME_ORIGIN: bool>(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let path = req.uri().path();
    let headers = req.headers();
    if LOCAL_ONLY {
        let host = headers.get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .and_then(|h| h.parse::<axum::http::uri::Authority>().ok());
        if !host.is_some_and(|h| h.host().eq_ignore_ascii_case("localhost")
            || h.host() == "[::1]"
            || h.host().parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())) {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    if SAME_ORIGIN || path.starts_with("/api/v1/notifications") || path.starts_with("/api/v1/alerts")
        || path.ends_with("/gpu-memory")
    {
        if let Some(origin) = headers.get(header::ORIGIN) {
            let authority = origin
                .to_str()
                .ok()
                .and_then(|s| s.parse::<Uri>().ok())
                .and_then(|uri| uri.authority().map(|a| a.as_str().to_owned()));
            if authority.is_none()
                || authority.as_deref() != headers.get(header::HOST).and_then(|h| h.to_str().ok())
            {
                return StatusCode::FORBIDDEN.into_response();
            }
        }
    }
    let private = path.starts_with("/api/");
    let mut response = next.run(req).await;
    if private {
        response.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    }
    if SAME_ORIGIN {
        response.headers_mut().insert(header::X_FRAME_OPTIONS, header::HeaderValue::from_static("DENY"));
    }
    response
}

async fn healthz() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "name": "lumen",
        "version": lumen_core::VERSION,
    }))
}

#[derive(Deserialize)]
struct ZoomReq {
    factor: f64,
}

async fn get_desktop_zoom(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    if let Some(ctrl) = &state.desktop_window {
        Json(json!({ "supported": true, "factor": ctrl.get_zoom(), "theme": ctrl.get_theme() }))
            .into_response()
    } else {
        Json(json!({ "supported": false, "factor": 1.0 })).into_response()
    }
}

async fn set_desktop_zoom(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ZoomReq>,
) -> Response {
    let Some(ctrl) = &state.desktop_window else {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(json!({ "supported": false, "error": "Desktop zoom unavailable outside desktop app" })),
        )
            .into_response();
    };
    if !req.factor.is_finite() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Invalid zoom factor" })),
        )
            .into_response();
    }
    match ctrl.set_zoom(req.factor) {
        Ok(factor) => Json(json!({ "supported": true, "factor": factor })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct DesktopThemeReq {
    theme: crate::DesktopTheme,
}

async fn set_desktop_theme(
    State(state): State<Arc<AppState>>,
    Json(req): Json<DesktopThemeReq>,
) -> Response {
    let Some(ctrl) = &state.desktop_window else {
        return StatusCode::NOT_IMPLEMENTED.into_response();
    };
    match ctrl.set_theme(req.theme) {
        Ok(()) => Json(json!({ "theme": req.theme })).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": err })),
        )
            .into_response(),
    }
}

async fn get_fleet(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let hosts = state.ring.fleet_summaries(Utc::now().timestamp_millis());
    Json(FleetResponse {
        version: lumen_core::VERSION.to_string(),
        hosts,
    })
}

async fn get_hardware(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Response {
    match state.alerts.hardware(&id) {
        Ok(report) => Json(report).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn get_host_snapshot(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Response {
    match state.ring.latest(&id) {
        Some(snap) => Json(snap).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("Host '{id}' has no snapshot yet") })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct HistoryParams {
    #[serde(default = "default_range")]
    range: String,
}

fn default_range() -> String {
    "1h".to_string()
}

async fn get_temperatures(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(q): Query<HistoryParams>,
) -> Response {
    let hot = state.ring.temperatures(&id);
    let storage = state.storage.clone();
    let local_secs = state.local_sample_secs;
    match tokio::task::spawn_blocking(move || {
        storage.query_temperatures(&id, &q.range, local_secs, &hot)
    }).await {
        Ok(Ok(history)) => Json(history).into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn get_host_history(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(q): Query<HistoryParams>,
) -> Response {
    let (span_s, _) = crate::storage::parse_range(&q.range);
    let since_ts = Utc::now().timestamp() - span_s;
    let (hot_pts, hot_disk, hot_gpu, hot_gpu_procs) = state.ring.hot_points_since(&id, since_ts);

    let storage = state.storage.clone();
    let range = q.range.clone();
    let host_id = id.clone();

    let res = tokio::task::spawn_blocking(move || {
        storage.query_history(
            &host_id,
            &range,
            &hot_pts,
            &hot_disk,
            &hot_gpu,
            &hot_gpu_procs,
        )
    })
    .await;

    match res {
        Ok(Ok(history)) => Json(history).into_response(),
        Ok(Err(e)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn sse_stream(
    State(state): State<Arc<AppState>>,
) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
    let rx = state.events.subscribe();

    // Emit initial fleet + local snapshot immediately on connect
    let mut initial = Vec::new();
    let fleet = state.ring.fleet_summaries(Utc::now().timestamp_millis());
    if let Ok(json_str) = serde_json::to_string(&StreamEvent::Fleet(fleet)) {
        initial.push(Ok(Event::default().event("message").data(json_str)));
    }
    if let Some(snap) = state.ring.latest("local") {
        if let Ok(json_str) = serde_json::to_string(&StreamEvent::Snapshot(snap)) {
            initial.push(Ok(Event::default().event("message").data(json_str)));
        }
    }

    let live = BroadcastStream::new(rx).filter_map(|msg| async move {
        match msg {
            Ok(ev) => serde_json::to_string(&ev)
                .ok()
                .map(|s| Ok(Event::default().event("message").data(s))),
            // Lagged slow client: skip stale frames automatically so Hub never OOMs.
            Err(_) => None,
        }
    });

    // Axum drains active responses before dropping the event sender on shutdown.
    let stream = futures_util::stream::iter(initial)
        .chain(live)
        .take_until(state.shutdown.clone().cancelled_owned());
    Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("ping"),
    )
}

async fn container_action(
    State(state): State<Arc<AppState>>,
    Path((id, action)): Path<(String, String)>,
) -> Response {
    match state.collector.docker().action(&id, &action).await {
        Ok(()) => Json(json!({ "ok": true, "id": id, "action": action })).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err.to_string() })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct LogParams {
    #[serde(default = "default_tail")]
    tail: usize,
}
fn default_tail() -> usize {
    200
}

async fn container_logs(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(q): Query<LogParams>,
) -> Response {
    match state
        .collector
        .docker()
        .tail_logs(&id, q.tail.min(2000))
        .await
    {
        Ok(lines) => Json(json!({ "id": id, "lines": lines })).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn container_logs_stream(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(q): Query<LogParams>,
) -> Response {
    host_container_logs_stream(State(state), Path(("local".to_string(), id)), Query(q)).await
}

fn resolve_ssh_host(state: &AppState, host_id: &str) -> Result<HostRecord, Response> {
    let list = state.list_hosts().unwrap_or_default();
    let Some(rec) = list.into_iter().find(|h| h.id == host_id) else {
        return Err((
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("Host '{host_id}' not found") })),
        )
            .into_response());
    };
    if rec.mode != HostMode::Ssh || rec.address.as_deref().unwrap_or("").is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Remote action requires an SSH-managed host" })),
        )
            .into_response());
    }
    Ok(rec)
}

// CUDA needs a context. Keep it out of background polling and never mix a
// manual reading with historical samples or NVML alert thresholds.
async fn host_gpu_memory(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    let host = match resolve_ssh_host(&state, &id) {
        Ok(host) => host,
        Err(resp) => return resp,
    };
    let Some(fallback) = state.ring.latest(&id).and_then(|s| s.gpu_fallback) else {
        return StatusCode::CONFLICT.into_response();
    };
    if fallback.kind == lumen_core::GpuFallbackKind::MatchedNvml
        || !fallback.devices.iter().any(|d| d.uuid.is_some())
    {
        return StatusCode::CONFLICT.into_response();
    }
    static QUERY: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let Ok(_permit) = QUERY.try_acquire() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let query = crate::ssh_poller::remote_cuda_memory(&host);
    let Some(result) = state.shutdown.run_until_cancelled(query).await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let Ok(mut readings) = result else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    readings.retain(|uuid, mem| {
        mem.total_bytes > 0
            && mem.free_bytes <= mem.total_bytes
            && fallback
                .devices
                .iter()
                .any(|d| d.uuid.as_ref() == Some(uuid))
    });
    Json(json!({ "at_ms": Utc::now().timestamp_millis(), "readings": readings })).into_response()
}

async fn host_container_action(
    State(state): State<Arc<AppState>>,
    Path((host_id, id, action)): Path<(String, String, String)>,
) -> Response {
    if host_id == "local" {
        return container_action(State(state), Path((id, action))).await;
    }
    let rec = match resolve_ssh_host(&state, &host_id) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    let addr = rec.address.as_deref().unwrap_or("");
    let action_request =
        crate::ssh_poller::remote_docker_action(addr, rec.ssh_key_path.as_deref(), &id, &action);
    let Some(result) = state.shutdown.run_until_cancelled(action_request).await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    match result {
        Ok(()) => Json(json!({ "ok": true, "host_id": host_id, "id": id, "action": action }))
            .into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn host_container_logs(
    State(state): State<Arc<AppState>>,
    Path((host_id, id)): Path<(String, String)>,
    Query(q): Query<LogParams>,
) -> Response {
    if host_id == "local" {
        return container_logs(State(state), Path(id), Query(q)).await;
    }
    let rec = match resolve_ssh_host(&state, &host_id) {
        Ok(r) => r,
        Err(resp) => return resp,
    };
    let addr = rec.address.as_deref().unwrap_or("");
    let logs = crate::ssh_poller::remote_docker_logs_tail(
        addr,
        rec.ssh_key_path.as_deref(),
        &id,
        q.tail.min(2000),
    );
    let Some(result) = state.shutdown.run_until_cancelled(logs).await else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    match result {
        Ok(lines) => Json(json!({ "host_id": host_id, "id": id, "lines": lines })).into_response(),
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

async fn host_container_logs_stream(
    State(state): State<Arc<AppState>>,
    Path((host_id, id)): Path<(String, String)>,
    Query(q): Query<LogParams>,
) -> Response {
    let tail = q.tail.min(500);
    if state.shutdown.is_cancelled() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let logs = if host_id == "local" {
        state.collector.docker().follow_logs(&id, tail)
    } else {
        let rec = match resolve_ssh_host(&state, &host_id) {
            Ok(r) => r,
            Err(resp) => return resp,
        };
        crate::ssh_poller::remote_docker_logs_stream(
            rec.address.as_deref().unwrap_or(""),
            rec.ssh_key_path.as_deref(),
            &id,
            tail,
        )
    };
    match logs {
        Ok(stream) => {
            let sse = stream
                .take_until(state.shutdown.clone().cancelled_owned())
                .map(|line| Ok::<_, Infallible>(Event::default().data(line)));
            Sse::new(sse)
                .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
                .into_response()
        }
        Err(err) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": err.to_string() })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct DiskScanQuery {
    path: String,
    #[serde(default)]
    refresh: Option<String>,
    #[serde(default)]
    stream: bool,
}

impl DiskScanQuery {
    fn is_refresh(&self) -> bool {
        matches!(
            self.refresh
                .as_deref()
                .map(|s| s.trim().to_ascii_lowercase())
                .as_deref(),
            Some("1" | "true" | "yes")
        )
    }
}

async fn host_disk_scan(
    State(state): State<Arc<AppState>>,
    Path(host_id): Path<String>,
    Query(q): Query<DiskScanQuery>,
) -> Response {
    let remote = if host_id == "local" {
        None
    } else {
        match resolve_ssh_host(&state, &host_id) {
            Ok(rec) => Some(rec),
            Err(resp) => return resp,
        }
    };
    let stream = q.stream;
    let shutdown = state.shutdown.clone();
    let scan = run_disk_scan(state, host_id, remote, q);

    if stream {
        // Keep the scan owned by the response so disconnecting drops the SSH child.
        let events = futures_util::stream::once(async move {
            match scan.await {
                Ok(result) => Event::default().json_data(result),
                Err(err) => Event::default().json_data(json!({ "error": err.to_string() })),
            }
        })
        .take_until(shutdown.cancelled_owned());
        let keep_alive = KeepAlive::new()
            .interval(Duration::from_secs(10))
            .event(Event::default().event("scanning").data("running"));
        return (
            [("x-accel-buffering", "no")],
            Sse::new(events).keep_alive(keep_alive),
        )
            .into_response();
    }

    // Keep the original one-shot JSON contract for existing API clients.
    tokio::select! {
        biased;
        _ = shutdown.cancelled() => StatusCode::SERVICE_UNAVAILABLE.into_response(),
        result = scan => match result {
            Ok(result) => Json(result).into_response(),
            Err(err) => (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": err.to_string() })),
            ).into_response(),
        },
    }
}

async fn run_disk_scan(
    state: Arc<AppState>,
    host_id: String,
    remote: Option<HostRecord>,
    q: DiskScanQuery,
) -> anyhow::Result<DiskScanResult> {
    let key = (host_id.clone(), q.path.clone());
    if !q.is_refresh() {
        if let Some(mut cached) = state
            .disk_scan_cache
            .read()
            .expect("scan cache read")
            .get(&key)
            .cloned()
        {
            cached.cached = true;
            return Ok(cached);
        }
    }

    let result = if let Some(rec) = remote {
        let addr = rec.address.as_deref().unwrap_or("");
        crate::ssh_poller::remote_disk_scan(&host_id, addr, rec.ssh_key_path.as_deref(), &q.path)
            .await?
    } else {
        tokio::task::spawn_blocking(move || {
            lumen_collector::disk_scan::scan_local_dir(&host_id, &q.path)
        })
        .await??
    };

    state
        .disk_scan_cache
        .write()
        .expect("scan cache write")
        .insert(key, result.clone());
    Ok(result)
}

// ── Hosts Registry ───────────────────────────────────────────────────────────

async fn list_hosts(State(state): State<Arc<AppState>>) -> Response {
    match state.list_hosts() {
        Ok(hosts) => {
            let synced: Vec<_> = hosts.iter().filter(|h| state.synced(&h.id)).map(|h| &h.id).collect();
            Json(json!({
                "hosts": hosts, "ssh_auto_sync": state.ssh_sync.is_some(), "synced_ids": synced
            })).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct CreateHostReq {
    id: Option<String>,
    name: String,
    mode: HostMode,
    address: Option<String>,
    ssh_key_path: Option<String>,
    os_family: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
}

async fn create_host(
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateHostReq>,
) -> Response {
    if req.mode == HostMode::Ssh {
        let Some(addr) = req
            .address
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "SSH mode requires an address (e.g. root@192.168.1.1)" })),
            )
                .into_response();
        };
        if let Err(err) = crate::ssh_poller::parse_ssh_target(addr) {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": err.to_string() })),
            )
                .into_response();
        }
    }

    let id = req
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| slugify(&req.name));
    if state.synced(&id) {
        return managed_alias_error();
    }
    if id == "local" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "'local' is reserved for this hub" })),
        )
            .into_response();
    }
    let rec = HostRecord {
        id,
        name: req.name.trim().to_string(),
        mode: req.mode,
        address: req
            .address
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        ssh_key_path: req
            .ssh_key_path
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        os_family: req.os_family.filter(|s| !s.is_empty() && s != "auto"),
        tags: req.tags,
        created_at: Utc::now().timestamp(),
    };
    if let Err(e) = state.storage.upsert_host(&rec) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    state.ring.ensure_host(&rec);
    let _ = state.events.send(StreamEvent::Fleet(
        state.ring.fleet_summaries(Utc::now().timestamp_millis()),
    ));
    (StatusCode::CREATED, Json(rec)).into_response()
}

#[derive(Deserialize)]
struct TestHostReq {
    address: String,
    ssh_key_path: Option<String>,
}

async fn test_host(State(state): State<Arc<AppState>>, Json(req): Json<TestHostReq>) -> Response {
    let probe = crate::ssh_poller::test_ssh_connection(&req.address, req.ssh_key_path.as_deref());
    match state.shutdown.run_until_cancelled(probe).await {
        Some(result) => Json(result).into_response(),
        None => StatusCode::SERVICE_UNAVAILABLE.into_response(),
    }
}

async fn discover_ssh_config(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let existing = state.list_hosts().unwrap_or_default();
    let discovery = crate::ssh_config::discover_ssh_config(&existing);
    Json(discovery)
}

#[derive(Deserialize, Default)]
struct ImportSshConfigReq {
    #[serde(default)]
    aliases: Option<Vec<String>>,
}

async fn import_ssh_config(
    State(state): State<Arc<AppState>>,
    body: Option<Json<ImportSshConfigReq>>,
) -> impl IntoResponse {
    if state.ssh_sync.is_some() {
        return managed_alias_error();
    }
    let requested: Option<std::collections::HashSet<String>> = body
        .and_then(|Json(req)| req.aliases)
        .filter(|v| !v.is_empty())
        .map(|v| v.into_iter().collect());

    let existing = state.storage.list_hosts().unwrap_or_default();
    let discovery = crate::ssh_config::discover_ssh_config(&existing);

    let candidates: Vec<_> = discovery
        .entries
        .into_iter()
        .filter(|c| match &requested {
            Some(set) => set.contains(&c.alias),
            None => c.skip_reason.is_none(),
        })
        .collect();

    let sem = Arc::new(tokio::sync::Semaphore::new(6));
    let mut handles = Vec::with_capacity(candidates.len());

    for cand in candidates {
        let state = state.clone();
        let sem = sem.clone();
        handles.push(tokio::spawn(async move {
            if cand.already_added {
                return SshImportOutcome {
                    alias: cand.alias,
                    status: "exists".into(),
                    host_id: None,
                    os_family: None,
                    detail: None,
                    reason: Some("Already managed".into()),
                };
            }
            if let Some(reason) = cand.skip_reason {
                return SshImportOutcome {
                    alias: cand.alias,
                    status: "skipped".into(),
                    host_id: None,
                    os_family: None,
                    detail: None,
                    reason: Some(reason),
                };
            }

            let _permit = sem.acquire_owned().await.ok();
            // Probe using the SSH alias itself so OpenSSH honors IdentityFile, Port, ProxyJump, etc.
            let probe = crate::ssh_poller::test_ssh_connection_timeout(&cand.alias, None, 7);
            let Some(probe) = state.shutdown.run_until_cancelled(probe).await else {
                return SshImportOutcome {
                    alias: cand.alias,
                    status: "skipped".into(),
                    host_id: None,
                    os_family: None,
                    detail: None,
                    reason: Some("Hub shutting down".into()),
                };
            };
            if !probe.ok {
                return SshImportOutcome {
                    alias: cand.alias,
                    status: "skipped".into(),
                    host_id: None,
                    os_family: None,
                    detail: None,
                    reason: probe.error.or_else(|| Some("Unreachable".into())),
                };
            }

            let id = slugify(&cand.alias);
            if id == "local" {
                return SshImportOutcome {
                    alias: cand.alias,
                    status: "skipped".into(),
                    host_id: None,
                    os_family: None,
                    detail: None,
                    reason: Some("'local' is reserved".into()),
                };
            }

            let rec = HostRecord {
                id: id.clone(),
                name: cand.alias.clone(),
                mode: HostMode::Ssh,
                address: Some(cand.alias.clone()),
                ssh_key_path: None,
                os_family: probe.os_family.clone(),
                tags: Vec::new(),
                created_at: Utc::now().timestamp(),
            };
            if let Err(e) = state.storage.upsert_host(&rec) {
                return SshImportOutcome {
                    alias: cand.alias,
                    status: "skipped".into(),
                    host_id: None,
                    os_family: None,
                    detail: None,
                    reason: Some(e.to_string()),
                };
            }
            state.ring.ensure_host(&rec);
            SshImportOutcome {
                alias: cand.alias,
                status: "imported".into(),
                host_id: Some(id),
                os_family: probe.os_family,
                detail: probe.detail,
                reason: None,
            }
        }));
    }

    let mut items = Vec::with_capacity(handles.len());
    let mut imported = 0_u32;
    let mut skipped = 0_u32;
    let mut already_exists = 0_u32;

    for h in handles {
        if let Ok(outcome) = h.await {
            match outcome.status.as_str() {
                "imported" => imported += 1,
                "exists" => already_exists += 1,
                _ => skipped += 1,
            }
            items.push(outcome);
        }
    }

    if imported > 0 {
        let _ = state.events.send(StreamEvent::Fleet(
            state.ring.fleet_summaries(Utc::now().timestamp_millis()),
        ));
    }

    Json(SshConfigImportResult {
        imported,
        skipped,
        already_exists,
        items,
    }).into_response()
}

fn managed_alias_error() -> Response {
    (StatusCode::CONFLICT, Json(json!({
        "error": "Automatic SSH sync is enabled. Edit the service account's SSH config."
    }))).into_response()
}

async fn delete_host(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Response {
    if state.synced(&id) {
        return managed_alias_error();
    }
    if id == "local" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Cannot delete local hub" })),
        )
            .into_response();
    }
    if state.storage.delete_host(&id).is_err() {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    state.ring.remove_host(&id);
    let _ = state.alerts.clear(None, Some(&id));
    let _ = state.events.send(StreamEvent::Fleet(
        state.ring.fleet_summaries(Utc::now().timestamp_millis()),
    ));
    Json(json!({ "ok": true })).into_response()
}

// ── AI Servers ───────────────────────────────────────────────────────────────

async fn list_ai_servers(State(state): State<Arc<AppState>>) -> Response {
    match state.storage.list_ai_servers() {
        Ok(servers) => Json(json!({ "servers": servers })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct CreateAiReq {
    name: String,
    provider: String,
    url: String,
    #[serde(default = "default_local")]
    host_id: String,
}
fn default_local() -> String {
    "local".into()
}

async fn create_ai_server(
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateAiReq>,
) -> Response {
    let cfg = AiServerConfig {
        id: uuid::Uuid::new_v4().to_string(),
        name: req.name,
        provider: req.provider,
        url: req.url,
        host_id: req.host_id,
    };
    if let Err(e) = state.storage.upsert_ai_server(&cfg) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    (StatusCode::CREATED, Json(cfg)).into_response()
}

async fn delete_ai_server(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Response {
    let _ = state.storage.delete_ai_server(&id);
    Json(json!({ "ok": true })).into_response()
}

// ── Alerts ───────────────────────────────────────────────────────────────────

async fn retire_missing_gpu(State(state): State<Arc<AppState>>, Path(id): Path<i64>) -> Response {
    match state.alerts.retire_missing_gpu(id) {
        Ok(()) => Json(json!({"ok":true})).into_response(),
        Err(_) => (StatusCode::CONFLICT, Json(json!({"error":"missing"}))).into_response(),
    }
}

async fn get_alerts(State(state): State<Arc<AppState>>) -> Response {
    let (Ok(rules), Ok(events), Ok(active), Ok(profiles)) = (
        state.storage.list_alert_rules(),
        state.storage.list_alert_events(false),
        state.storage.list_alert_events(true),
        crate::profiles::list(&state.storage),
    ) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let rules: Vec<_> = rules
        .into_iter()
        .map(|rule| {
            let mut value = json!(rule);
            value["has_webhook"] = json!(rule.webhook_url.is_some());
            value
        })
        .collect();
    Json(
        json!({ "rules": rules, "events": events, "active": active, "profiles":profiles,
        "journal":state.alerts.journal_status() }),
    )
    .into_response()
}

#[derive(Deserialize)]
struct MonitorProfileReq {
    host_id: String,
    section: String,
    custom: bool,
}

async fn set_monitor_profile(
    State(state): State<Arc<AppState>>,
    Json(req): Json<MonitorProfileReq>,
) -> Response {
    if !matches!(req.section.as_str(), "rules" | "notifications")
        || req.host_id == "*"
        || (req.host_id != "local"
            && !state
                .ring
                .fleet_summaries(Utc::now().timestamp_millis())
                .iter()
                .any(|h| h.id == req.host_id))
    {
        return (StatusCode::BAD_REQUEST, Json(json!({"error":"invalid"}))).into_response();
    }
    if state
        .alerts
        .switch_profile(&req.host_id, &req.section, req.custom)
        .is_err()
    {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    Json(json!({"ok":true})).into_response()
}

#[derive(Deserialize)]
struct CreateAlertRuleReq {
    id: Option<String>,
    severity: Option<String>,
    #[serde(default)]
    clear_webhook: bool,
    name: String,
    #[serde(default = "default_star")]
    host_id: String,
    metric: String,
    threshold: f32,
    #[serde(default = "default_dur")]
    duration_s: u32,
    webhook_url: Option<String>,
    #[serde(default = "default_true")]
    enabled: bool,
}
fn default_star() -> String {
    "*".into()
}
fn default_dur() -> u32 {
    30
}
fn default_true() -> bool {
    true
}

async fn create_alert_rule(
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateAlertRuleReq>,
) -> Response {
    let previous = req.id.as_ref().and_then(|id| {
        state
            .storage
            .list_alert_rules()
            .ok()?
            .into_iter()
            .find(|r| &r.id == id)
    });
    let severity = req.severity.unwrap_or_else(|| "crit".into());
    if req.name.trim().is_empty()
        || req.name.len() > 160
        || req.name.contains(['\n', '\r'])
        || req.host_id.is_empty()
        || !matches!(severity.as_str(), "warn" | "crit")
        || !crate::alerts::PRESETS.iter().any(|p| p.0 == req.metric)
        || req.duration_s > 604800
        || !(0.0..=match req.metric.as_str() {
            "gpu_temp_c" => 150.,
            "disk_latency" => 60_000.,
            _ => 100.,
        })
            .contains(&req.threshold)
        || (crate::alerts::instantaneous(&req.metric) && req.duration_s != 0)
        || (crate::alerts::binary(&req.metric) && req.threshold != 1.)
        || req
            .webhook_url
            .as_deref()
            .is_some_and(|u| !u.is_empty() && !notifications::valid_url(u, false))
        || (req.id.is_some() && previous.is_none())
        || previous.as_ref().is_some_and(|r| {
            r.host_id != req.host_id || (r.id.starts_with("builtin-") && r.metric != req.metric)
        })
    {
        return (StatusCode::BAD_REQUEST, Json(json!({"error":"invalid"}))).into_response();
    }
    let rule = AlertRule {
        id: req.id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        name: req.name.trim().into(),
        severity,
        host_id: req.host_id,
        metric: req.metric,
        threshold: req.threshold,
        duration_s: req.duration_s,
        webhook_url: if req.clear_webhook {
            None
        } else {
            req.webhook_url
                .filter(|s| !s.trim().is_empty())
                .or_else(|| previous.as_ref()?.webhook_url.clone())
        },
        enabled: req.enabled,
    };
    if rule.host_id != "*"
        && previous.is_none()
        && state
            .alerts
            .switch_profile(&rule.host_id, "rules", true)
            .is_err()
    {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    if let Err(e) = state.storage.upsert_alert_rule(&rule) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    if previous.is_some_and(|old| {
        old.enabled != rule.enabled
            || old.metric != rule.metric
            || old.threshold != rule.threshold
            || old.duration_s != rule.duration_s
            || old.severity != rule.severity
    }) && state.alerts.clear(Some(&rule.id), None).is_err()
    {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    (StatusCode::CREATED, Json(rule)).into_response()
}

async fn delete_alert_rule(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Response {
    if id.starts_with("builtin-") {
        return (StatusCode::BAD_REQUEST, Json(json!({"error":"builtin"}))).into_response();
    }
    if state.storage.delete_alert_rule(&id).is_err() || state.alerts.clear(Some(&id), None).is_err()
    {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    Json(json!({ "ok": true })).into_response()
}

// ── Agent Push Ingestion ─────────────────────────────────────────────────────

async fn agent_ingest(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<AgentIngestPayload>,
) -> Response {
    if state.auth.is_some() && state.agent_token.is_none() {
        return StatusCode::FORBIDDEN.into_response();
    }
    if let Some(expected) = &state.agent_token {
        let auth = headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "));
        if auth != Some(expected.as_str()) {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "Invalid agent bearer token" })),
            )
                .into_response();
        }
    }

    let mut snap = payload.snapshot;
    let host_id = snap.host_id.clone();
    if state.synced(&host_id) {
        return managed_alias_error();
    }

    // Auto-register agent host on first push so onboarding is literally one command
    let rec = HostRecord {
        id: host_id.clone(),
        name: snap.hostname.clone(),
        mode: HostMode::Agent,
        address: None,
        ssh_key_path: None,
        os_family: Some(snap.os_family.clone()),
        tags: Vec::new(),
        created_at: Utc::now().timestamp(),
    };
    let _ = state.storage.upsert_host(&rec);
    state.ring.ensure_host(&rec);

    let pending = PendingSample {
        temperatures: state.ring.record_temperatures(&mut snap),
        host_id: host_id.clone(),
        point: snap.to_metric_point(),
        disk_points: snap.to_disk_io_points(),
        gpu_points: snap.to_gpu_points(),
        gpu_proc_points: snap.to_gpu_proc_points(),
    };
    let _ = state.write_tx.try_send(pending);

    let rules = state.storage.rules_for(&snap.host_id).unwrap_or_default();
    for ev in state.alerts.evaluate(&snap, &rules) {
        let _ = state.events.send(StreamEvent::Alert(ev));
    }

    state.ring.push_snapshot(snap.clone(), HostMode::Agent);
    let _ = state.events.send(StreamEvent::Snapshot(snap));
    let _ = state.events.send(StreamEvent::Fleet(
        state.ring.fleet_summaries(Utc::now().timestamp_millis()),
    ));

    Json(json!({ "ok": true, "host_id": host_id })).into_response()
}

// ── Embedded Svelte SPA Static Server ────────────────────────────────────────

async fn serve_spa(uri: Uri) -> Response {
    let raw = uri.path().trim_start_matches('/');
    let path = if raw.is_empty() { "index.html" } else { raw };

    if let Some(file) = WebAssets::get(path) {
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        let cache = if path.starts_with("assets/") {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        return (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, mime.as_ref().to_string()),
                (header::CACHE_CONTROL, cache.to_string()),
            ],
            file.data,
        )
            .into_response();
    }

    // SPA fallback to index.html for client-side routes
    match WebAssets::get("index.html") {
        Some(file) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            file.data,
        )
            .into_response(),
        None => (
            StatusCode::SERVICE_UNAVAILABLE,
            "Lumen frontend bundle not built yet (run `npm run build` in `web/`).",
        )
            .into_response(),
    }
}

fn slugify(s: &str) -> String {
    let slug: String = s
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() {
        uuid::Uuid::new_v4().to_string()
    } else {
        trimmed
    }
}
