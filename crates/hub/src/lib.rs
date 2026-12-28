//! Lumen Hub library — embeddable homelab & GPU telemetry server with embedded Svelte 5 UI
//! and optional in-process read-only MCP endpoint.
//!
//! Used both by the standalone CLI/Docker binary (`lumen-hub`) and by the native Windows
//! Tauri desktop application (`lumen-desktop`).

pub mod alerts;
pub mod api;
mod auth;
mod diagnostics;
mod hardware;
pub mod mcp;
pub mod notifications;
mod profiles;
pub mod ring;
pub mod ssh_config;
pub mod ssh_poller;
mod ssh_sync;
pub mod storage;
mod updates;

use alerts::AlertEngine;
use chrono::Utc;
use lumen_collector::LocalCollector;
use lumen_core::{HostMode, StreamEvent};
use ring::RingStore;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use storage::{PendingSample, Storage};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DesktopTheme {
    System,
    Light,
    Dark,
}

/// Optional bridge to the native window owned by `lumen-desktop`.
pub trait DesktopWindowHandler: Send + Sync {
    fn get_zoom(&self) -> f64;
    fn set_zoom(&self, factor: f64) -> Result<f64, String>;
    fn get_theme(&self) -> Option<DesktopTheme>;
    fn set_theme(&self, theme: DesktopTheme) -> Result<(), String>;
}

pub struct AppState {
    pub(crate) local_sample_secs: u64,
    pub(crate) ssh_sync: Option<ssh_sync::SshSync>,
    pub(crate) auth: Option<auth::DashboardAuth>,
    pub ring: RingStore,
    pub storage: Arc<Storage>,
    pub collector: Arc<LocalCollector>,
    pub alerts: AlertEngine,
    pub events: broadcast::Sender<StreamEvent>,
    pub shutdown: CancellationToken,
    pub write_tx: mpsc::Sender<PendingSample>,
    pub agent_token: Option<String>,
    pub disk_scan_cache:
        std::sync::RwLock<std::collections::HashMap<(String, String), lumen_core::DiskScanResult>>,
    pub desktop_window: Option<Arc<dyn DesktopWindowHandler>>,
}

#[derive(Clone)]
pub struct HubConfig {
    pub auth_required: bool,
    /// IPv4 address to bind HTTP server on (`[0,0,0,0]` for server, `[127,0,0,1]` for desktop).
    pub bind_ip: [u8; 4],
    /// Preferred HTTP port (e.g. `9800` for server, `19900` for desktop).
    pub port: u16,
    /// When true and `port` is already in use, probe `port+1..=port+20` and finally `:0`.
    pub fallback_ports: bool,
    /// Optional MCP HTTP port (`0` disables MCP listener).
    pub mcp_port: u16,
    pub sample_secs: u64,
    /// Maximum time between metric commits. A full batch is committed sooner.
    pub flush_secs: u64,
    pub ssh_interval_secs: u64,
    pub retention_days: i64,
    pub data_dir: PathBuf,
    pub host_root: Option<String>,
    pub agent_token: Option<String>,
    pub desktop_window: Option<Arc<dyn DesktopWindowHandler>>,
}

impl Default for HubConfig {
    fn default() -> Self {
        Self {
            auth_required: false,
            bind_ip: [0, 0, 0, 0],
            port: 9800,
            fallback_ports: false,
            mcp_port: 9810,
            sample_secs: 2,
            flush_secs: 5,
            ssh_interval_secs: 8,
            retention_days: 90,
            data_dir: PathBuf::from("./data"),
            host_root: None,
            agent_token: None,
            desktop_window: None,
        }
    }
}

/// Running embedded hub handle. Call [`EmbeddedHub::shutdown`] before process exit so all
/// buffered SQLite samples flush cleanly to disk.
pub struct EmbeddedHub {
    pub addr: SocketAddr,
    pub data_dir: PathBuf,
    pub cancel: CancellationToken,
    join: JoinHandle<()>,
}

impl EmbeddedHub {
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.addr.port())
    }

    pub async fn shutdown(self) {
        self.cancel.cancel();
        let _ = self.join.await;
    }
}

async fn bind_http_listener(cfg: &HubConfig) -> anyhow::Result<TcpListener> {
    let primary = SocketAddr::from((cfg.bind_ip, cfg.port));
    match TcpListener::bind(primary).await {
        Ok(l) => Ok(l),
        Err(err) if cfg.fallback_ports && cfg.port > 0 => {
            warn!(port = cfg.port, %err, "Preferred desktop port busy, trying fallback port");
            for offset in 1..=20_u16 {
                if let Some(p) = cfg.port.checked_add(offset) {
                    if let Ok(l) = TcpListener::bind(SocketAddr::from((cfg.bind_ip, p))).await {
                        return Ok(l);
                    }
                }
            }
            Ok(TcpListener::bind(SocketAddr::from((cfg.bind_ip, 0))).await?)
        }
        Err(err) => Err(err.into()),
    }
}

/// Start Lumen Hub (collectors, SSH poller, batched SQLite writer, optional MCP, Axum HTTP)
/// in background Tokio tasks and return once the HTTP listener is bound and ready.
pub async fn start_hub(cfg: HubConfig) -> anyhow::Result<EmbeddedHub> {
    let sample_secs = cfg.sample_secs.max(1);
    let flush_secs = cfg.flush_secs.clamp(1, 300);
    let ssh_secs = cfg.ssh_interval_secs.max(3);
    let retention_days = cfg.retention_days;

    anyhow::ensure!(!cfg.auth_required || cfg.mcp_port == 0, "Set LUMEN_MCP_PORT=0 when dashboard authentication is enabled");
    let storage = Arc::new(Storage::open(&cfg.data_dir)?);
    let auth = cfg.auth_required.then(|| {
        auth::DashboardAuth::open(&storage, &cfg.data_dir, cfg.bind_ip[0] == 127)
    }).transpose()?;
    let ring = RingStore::new();
    let manual = storage.list_hosts().unwrap_or_default();
    for host in &manual {
        ring.ensure_host(host);
    }
    // Queued deliveries can run before the first SSH poll after a restart.
    let ssh_sync = ssh_sync::enabled().then(ssh_sync::SshSync::default);
    if let Some(sync) = &ssh_sync {
        let (_, synced) = sync.refresh(&manual);
        for host in synced {
            ring.ensure_host(&host);
        }
    }

    let collector = Arc::new(LocalCollector::new("local", cfg.host_root.clone()));
    let (events_tx, _) = broadcast::channel::<StreamEvent>(256);
    let (write_tx, write_rx) = mpsc::channel::<PendingSample>(2048);
    let cancel = CancellationToken::new();

    let state = Arc::new(AppState {
        local_sample_secs: sample_secs,
        ssh_sync,
        auth,
        ring,
        storage: storage.clone(),
        collector,
        alerts: AlertEngine::new(storage.clone())?,
        events: events_tx,
        shutdown: cancel.clone(),
        write_tx,
        agent_token: cfg.agent_token.clone(),
        disk_scan_cache: std::sync::RwLock::new(std::collections::HashMap::new()),
        desktop_window: cfg.desktop_window.clone(),
    });

    // 1) One transaction per weekly shard, bounded by time and sample count.
    let writer_handle = {
        let storage = storage.clone();
        let cancel = cancel.clone();
        tokio::spawn(run_batched_writer(storage, write_rx, cancel, Duration::from_secs(flush_secs)))
    };

    // 2) Local telemetry collector loop
    let collector_handle = {
        let state = state.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            run_local_collector(state, Duration::from_secs(sample_secs), cancel).await
        })
    };

    // 2b) Remote SSH / OpenWrt poller loop
    let ssh_handle = {
        let state = state.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            ssh_poller::run_ssh_poller(state, Duration::from_secs(ssh_secs), cancel).await
        })
    };

    let alert_handle = tokio::spawn(alerts::monitor(state.clone()));
    let deliveries = tokio::spawn(notifications::run(state.clone()));

    // 3) Periodic weekly-shard retention pruner
    let prune_handle = {
        let storage = storage.clone();
        let cancel = cancel.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(6 * 3600));
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => break,
                    _ = interval.tick() => {
                        let s = storage.clone();
                        let _ = tokio::task::spawn_blocking(move || s.prune_old_shards(retention_days)).await;
                    }
                }
            }
        })
    };

    // 4) Optional in-process MCP HTTP listener
    let mcp_handle = if cfg.mcp_port > 0 {
        let mcp_app = mcp::router(state.clone());
        let addr = SocketAddr::from((cfg.bind_ip, cfg.mcp_port));
        let listener = TcpListener::bind(addr).await?;
        info!(%addr, "Lumen MCP (read-only) listening on /mcp");
        let cancel = cancel.clone();
        Some(tokio::spawn(async move {
            let _ = axum::serve(listener, mcp_app)
                .with_graceful_shutdown(cancel.cancelled_owned())
                .await;
        }))
    } else {
        None
    };

    // 5) Main Web + REST + SSE server
    let listener = bind_http_listener(&cfg).await?;
    let bound_addr = listener.local_addr()?;
    let local_only = cfg.desktop_window.is_none() && cfg.bind_ip[0] == 127;
    let app = api::router(state.clone(), local_only);

    info!(
        version = lumen_core::VERSION,
        url = %format!("http://127.0.0.1:{}", bound_addr.port()),
        data_dir = %cfg.data_dir.display(),
        sample_secs,
        flush_secs,
        "Lumen Hub started"
    );

    let srv_cancel = cancel.clone();
    let join = tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, app)
            .with_graceful_shutdown(srv_cancel.cancelled_owned())
            .await
        {
            error!(%err, "HTTP server exited with error");
        }

        let _ = collector_handle.await;
        let _ = ssh_handle.await;
        let _ = prune_handle.await;
        let _ = alert_handle.await;
        let _ = deliveries.await;
        if let Some(h) = mcp_handle {
            let _ = h.await;
        }
        // Drop state so write_tx closes and writer drains every buffered metric to disk.
        drop(state);
        let _ = writer_handle.await;
        info!("Lumen Hub stopped cleanly");
    });

    Ok(EmbeddedHub {
        addr: bound_addr,
        data_dir: cfg.data_dir,
        cancel,
        join,
    })
}

async fn run_local_collector(state: Arc<AppState>, period: Duration, cancel: CancellationToken) {
    let mut ticker = tokio::time::interval(period);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break,
            _ = ticker.tick() => {
                let ai_cfgs = state.storage.list_ai_servers().unwrap_or_default();
                let collection = state.collector.collect(&ai_cfgs);
                let Some(mut snap) = cancel.run_until_cancelled(collection).await else {
                    break;
                };

                let pending = PendingSample {
                    temperatures: state.ring.record_temperatures(&mut snap),
                    host_id: snap.host_id.clone(),
                    point: snap.to_metric_point(),
                    disk_points: snap.to_disk_io_points(),
                    gpu_points: snap.to_gpu_points(),
                    gpu_proc_points: snap.to_gpu_proc_points(),
                };
                if state.write_tx.try_send(pending).is_err() {
                    warn!("Metric write queue full — dropping one disk write (live memory unaffected)");
                }

                let rules = state.storage.rules_for(&snap.host_id).unwrap_or_default();
                for ev in state.alerts.evaluate(&snap, &rules) {
                    let _ = state.events.send(StreamEvent::Alert(ev));
                }

                state.ring.push_snapshot(snap.clone(), HostMode::Local);
                let _ = state.events.send(StreamEvent::Snapshot(snap));
                let _ = state.events.send(StreamEvent::Fleet(
                    state.ring.fleet_summaries(Utc::now().timestamp_millis()),
                ));
            }
        }
    }
}

async fn run_batched_writer(
    storage: Arc<Storage>,
    mut rx: mpsc::Receiver<PendingSample>,
    cancel: CancellationToken,
    period: Duration,
) {
    let mut buffer = Vec::with_capacity(64);
    let mut flush_tick = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
    flush_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            maybe = rx.recv() => {
                match maybe {
                    Some(sample) => {
                        buffer.push(sample);
                        if buffer.len() >= 128 {
                            flush_now(&storage, &mut buffer).await;
                        }
                    }
                    None => break,
                }
            }
            _ = flush_tick.tick() => {
                if !buffer.is_empty() {
                    flush_now(&storage, &mut buffer).await;
                }
            }
            _ = cancel.cancelled() => {
                while let Ok(sample) = rx.try_recv() {
                    buffer.push(sample);
                }
                if !buffer.is_empty() {
                    flush_now(&storage, &mut buffer).await;
                }
                break;
            }
        }
    }
    if !buffer.is_empty() {
        flush_now(&storage, &mut buffer).await;
    }
}

async fn flush_now(storage: &Arc<Storage>, buffer: &mut Vec<PendingSample>) {
    let batch = std::mem::take(buffer);
    let s = storage.clone();
    let res = tokio::task::spawn_blocking(move || s.flush_batch(&batch)).await;
    if let Ok(Err(e)) = res {
        error!(%e, "Failed to flush metrics batch");
    }
}
