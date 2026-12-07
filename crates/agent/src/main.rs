//! Ultra-light single-binary telemetry agent for remote Linux, Windows, and OpenWrt hosts.
//!
//! Pushes typed snapshots to `POST {LUMEN_HUB_URL}/api/v1/ingest` with Bearer auth
//! and exponential backoff when the Hub is temporarily unreachable.

use lumen_collector::LocalCollector;
use lumen_core::AgentIngestPayload;
use std::time::Duration;
use tracing::{info, warn};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "lumen_agent=info,lumen_collector=info".into()),
        )
        .init();

    let hub_url = std::env::var("LUMEN_HUB_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:9800".to_string())
        .trim_end_matches('/')
        .to_string();
    let host_id = std::env::var("LUMEN_HOST_ID").unwrap_or_else(|_| {
        sysinfo_hostname()
    });
    let token = std::env::var("LUMEN_AGENT_TOKEN")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let interval_s: u64 = std::env::var("LUMEN_INTERVAL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3)
        .max(1);

    let collector = LocalCollector::new(host_id.clone(), std::env::var("HOST_ROOT").ok());
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()?;
    let ingest_url = format!("{hub_url}/api/v1/ingest");

    info!(
        version = lumen_core::VERSION,
        %host_id,
        %ingest_url,
        interval_s,
        "Lumen Agent started"
    );

    let mut failures: u32 = 0;
    loop {
        let snap = collector.collect(&[]).await;
        let payload = AgentIngestPayload {
            agent_version: lumen_core::VERSION.to_string(),
            snapshot: snap,
        };

        let mut req = http.post(&ingest_url).json(&payload);
        if let Some(tok) = &token {
            req = req.bearer_auth(tok);
        }

        match req.send().await {
            Ok(resp) if resp.status().is_success() => {
                if failures > 0 {
                    info!("Reconnected to Lumen Hub");
                    failures = 0;
                }
            }
            Ok(resp) => {
                failures = failures.saturating_add(1);
                warn!(status = %resp.status(), failures, "Hub rejected telemetry ingest");
            }
            Err(err) => {
                failures = failures.saturating_add(1);
                warn!(%err, failures, "Failed to reach Lumen Hub");
            }
        }

        let sleep_s = if failures == 0 {
            interval_s
        } else {
            (interval_s * (1_u64 << failures.min(4))).min(60)
        };

        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                info!("Lumen Agent exiting");
                break;
            }
            _ = tokio::time::sleep(Duration::from_secs(sleep_s)) => {}
        }
    }

    Ok(())
}

fn sysinfo_hostname() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_else(|_| "remote-node".to_string())
        .to_ascii_lowercase()
}
