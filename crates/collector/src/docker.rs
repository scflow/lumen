//! Native async Docker Engine collector with lifecycle timestamps (started_at, finished_at,
//! exit_code, restart_policy), live CPU/RAM stats, lifecycle actions, and log streaming.

use anyhow::{anyhow, Result};
use bollard::container::{
    InspectContainerOptions, ListContainersOptions, LogsOptions, RestartContainerOptions,
    StartContainerOptions, StatsOptions, StopContainerOptions,
};
use bollard::Docker;
use futures_util::{Stream, StreamExt};
use lumen_core::{ContainerItem, DockerSnapshot};
use std::pin::Pin;
use tracing::debug;

pub struct DockerCollector {
    client: Option<Docker>,
}

impl DockerCollector {
    pub fn new() -> Self {
        let client = Docker::connect_with_local_defaults().ok();
        if client.is_none() {
            debug!("Docker Engine socket/pipe not found; container telemetry disabled");
        }
        Self { client }
    }

    pub async fn collect(&self) -> DockerSnapshot {
        let Some(docker) = &self.client else {
            return DockerSnapshot::default();
        };

        let server_version = docker.version().await.ok().and_then(|v| v.version);

        let Ok(list) = docker
            .list_containers(Some(ListContainersOptions::<String> {
                all: true,
                ..Default::default()
            }))
            .await
        else {
            return DockerSnapshot::default();
        };

        let mut running = 0_u32;
        let mut stopped = 0_u32;
        let mut unhealthy = 0_u32;

        let futs = list.into_iter().map(|c| {
            let docker = docker.clone();
            async move {
                let id = c.id.unwrap_or_default();
                let short_id: String = id.chars().take(12).collect();
                let name = c
                    .names
                    .as_ref()
                    .and_then(|n| n.first())
                    .map(|s| s.trim_start_matches('/').to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| short_id.clone());
                let image = c.image.unwrap_or_default();
                let state = c.state.unwrap_or_else(|| "unknown".to_string());
                let status = c.status.unwrap_or_default();
                let health = extract_health(&status);
                let is_running = state.eq_ignore_ascii_case("running");

                let mut ports = Vec::new();
                if let Some(ps) = c.ports {
                    for p in ps {
                        if let Some(pub_p) = p.public_port {
                            let ip = p.ip.unwrap_or_else(|| "0.0.0.0".to_string());
                            let typ = p.typ.map(|t| t.to_string()).unwrap_or_else(|| "tcp".into());
                            let formatted = format!("{ip}:{pub_p}->{}/{typ}", p.private_port);
                            if !ports.contains(&formatted) {
                                ports.push(formatted);
                            }
                        }
                    }
                }

                // Inspect container for exact started_at / finished_at / exit_code / restart_policy
                let mut started_at = None;
                let mut finished_at = None;
                let mut exit_code = None;
                let mut restart_count = None;
                let mut restart_policy = None;
                let mut ip_address = None;

                if let Ok(info) = docker
                    .inspect_container(&id, None::<InspectContainerOptions>)
                    .await
                {
                    restart_count = info.restart_count.map(|n| n.max(0) as u32);
                    if let Some(st) = info.state {
                        started_at = st
                            .started_at
                            .filter(|s| !s.is_empty() && !s.starts_with("0001-01-01"));
                        finished_at = st
                            .finished_at
                            .filter(|s| !s.is_empty() && !s.starts_with("0001-01-01"));
                        exit_code = st.exit_code;
                    }
                    if let Some(hc) = info.host_config {
                        restart_policy = hc
                            .restart_policy
                            .and_then(|rp| rp.name)
                            .map(|n| n.to_string());
                    }
                    if let Some(ns) = info.network_settings {
                        if let Some(nets) = ns.networks {
                            ip_address = nets
                                .values()
                                .find_map(|n| n.ip_address.clone().filter(|s| !s.is_empty()));
                        }
                    }
                }

                // Live one-shot memory/CPU stats for running containers
                let mut cpu_pct = None;
                let mut mem_used_bytes = None;
                let mut mem_limit_bytes = None;
                if is_running {
                    let mut st_stream = docker.stats(
                        &id,
                        Some(StatsOptions {
                            stream: false,
                            one_shot: true,
                        }),
                    );
                    if let Some(Ok(st)) = st_stream.next().await {
                        mem_used_bytes = st.memory_stats.usage;
                        mem_limit_bytes = st.memory_stats.limit;
                        let cpu_delta = st
                            .cpu_stats
                            .cpu_usage
                            .total_usage
                            .saturating_sub(st.precpu_stats.cpu_usage.total_usage)
                            as f64;
                        let sys_delta = st
                            .cpu_stats
                            .system_cpu_usage
                            .unwrap_or(0)
                            .saturating_sub(st.precpu_stats.system_cpu_usage.unwrap_or(0))
                            as f64;
                        let cpus = st.cpu_stats.online_cpus.unwrap_or(1).max(1) as f64;
                        if sys_delta > 0.0 {
                            let pct = (cpu_delta / sys_delta) * cpus * 100.0;
                            cpu_pct = Some(((pct * 10.0).round() / 10.0) as f32);
                        }
                    }
                }

                ContainerItem {
                    id,
                    short_id,
                    name,
                    image,
                    state,
                    status,
                    health,
                    created: c.created.unwrap_or(0),
                    started_at,
                    finished_at,
                    exit_code,
                    restart_count,
                    restart_policy,
                    cpu_pct,
                    mem_used_bytes,
                    mem_limit_bytes,
                    ip_address,
                    ports,
                }
            }
        });

        let mut items: Vec<ContainerItem> = futures_util::future::join_all(futs).await;
        for c in &items {
            if c.state.eq_ignore_ascii_case("running") {
                running += 1;
            } else {
                stopped += 1;
            }
            if matches!(c.health.as_deref(), Some("unhealthy")) {
                unhealthy += 1;
            }
        }

        items.sort_by(|a, b| {
            let a_run = a.state.eq_ignore_ascii_case("running");
            let b_run = b.state.eq_ignore_ascii_case("running");
            b_run.cmp(&a_run).then_with(|| a.name.cmp(&b.name))
        });

        DockerSnapshot {
            available: true,
            server_version,
            running,
            stopped,
            unhealthy,
            items,
        }
    }

    pub async fn action(&self, id: &str, action: &str) -> Result<()> {
        let docker = self
            .client
            .as_ref()
            .ok_or_else(|| anyhow!("Docker Engine unavailable"))?;
        match action {
            "start" => docker
                .start_container(id, None::<StartContainerOptions<String>>)
                .await?,
            "stop" => docker
                .stop_container(id, Some(StopContainerOptions { t: 10 }))
                .await?,
            "restart" => docker
                .restart_container(id, Some(RestartContainerOptions { t: 10 }))
                .await?,
            other => return Err(anyhow!("unsupported container action: {other}")),
        }
        Ok(())
    }

    pub async fn tail_logs(&self, id: &str, tail: usize) -> Result<Vec<String>> {
        let docker = self
            .client
            .as_ref()
            .ok_or_else(|| anyhow!("Docker Engine unavailable"))?;
        let mut stream = docker.logs(
            id,
            Some(LogsOptions::<String> {
                stdout: true,
                stderr: true,
                timestamps: true,
                tail: tail.to_string(),
                ..Default::default()
            }),
        );
        let mut lines = Vec::new();
        while let Some(chunk) = stream.next().await {
            if let Ok(output) = chunk {
                let text = output.to_string();
                for l in text.lines() {
                    lines.push(l.to_string());
                }
            }
        }
        Ok(lines)
    }

    pub fn follow_logs(
        &self,
        id: &str,
        tail: usize,
    ) -> Result<Pin<Box<dyn Stream<Item = String> + Send>>> {
        let docker = self
            .client
            .as_ref()
            .ok_or_else(|| anyhow!("Docker Engine unavailable"))?;
        let stream = docker
            .logs(
                id,
                Some(LogsOptions::<String> {
                    follow: true,
                    stdout: true,
                    stderr: true,
                    timestamps: true,
                    tail: tail.to_string(),
                    ..Default::default()
                }),
            )
            .filter_map(|item| async move { item.ok().map(|o| o.to_string()) });
        Ok(Box::pin(stream))
    }
}

fn extract_health(status: &str) -> Option<String> {
    let lower = status.to_ascii_lowercase();
    if lower.contains("(unhealthy)") {
        Some("unhealthy".into())
    } else if lower.contains("(healthy)") {
        Some("healthy".into())
    } else if lower.contains("starting") {
        Some("starting".into())
    } else {
        None
    }
}
