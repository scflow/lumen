//! Lumen Hub CLI / Docker server entrypoint.

use anyhow::Context;
use lumen_hub::{HubConfig, start_hub};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use tracing::info;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "lumen_hub=info,lumen_collector=info".into()),
        )
        .init();

    let auth_required = match std::env::var("LUMEN_AUTH_REQUIRED").as_deref() {
        Ok("1" | "true") => true,
        Ok("0" | "false") | Err(std::env::VarError::NotPresent) => false,
        _ => anyhow::bail!("Invalid LUMEN_AUTH_REQUIRED, use 0 or 1"),
    };
    let cfg = HubConfig {
        auth_required,
        bind_ip: match std::env::var("LUMEN_BIND_IP") {
            Ok(ip) => ip.parse::<Ipv4Addr>().context("Invalid LUMEN_BIND_IP")?.octets(),
            Err(std::env::VarError::NotPresent) => Ipv4Addr::UNSPECIFIED.octets(),
            Err(err) => return Err(err.into()),
        },
        port: env_parse("LUMEN_PORT", 9800),
        fallback_ports: false,
        mcp_port: env_parse("LUMEN_MCP_PORT", if auth_required { 0 } else { 9810 }),
        sample_secs: env_parse("LUMEN_SAMPLE_SECS", 2).max(1),
        flush_secs: env_parse("LUMEN_FLUSH_SECS", 5),
        ssh_interval_secs: env_parse("LUMEN_SSH_INTERVAL_SECS", 8).max(3),
        retention_days: env_parse("LUMEN_RETENTION_DAYS", 90),
        data_dir: PathBuf::from(std::env::var("LUMEN_DATA_DIR").unwrap_or_else(|_| "./data".into())),
        host_root: std::env::var("HOST_ROOT").ok(),
        agent_token: std::env::var("LUMEN_AGENT_TOKEN")
            .ok()
            .filter(|s| !s.trim().is_empty()),
        desktop_window: None,
    };

    let hub = start_hub(cfg).await?;
    shutdown_signal().await;
    info!("Shutdown signal received — flushing metrics and stopping cleanly");
    hub.shutdown().await;
    Ok(())
}

fn env_parse<T: std::str::FromStr>(key: &str, default: T) -> T {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
