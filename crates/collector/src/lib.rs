//! Cross-platform, low-overhead local telemetry collector for Lumen Hub & Agent.

pub mod ai;
pub mod disk_io;
pub mod disk_scan;
pub mod docker;
pub mod gpu;
mod hardware;
pub use hardware::LINUX_HARDWARE;
pub mod system;
pub mod temperatures;

use lumen_core::{AiServerConfig, HostSnapshot};
use std::sync::Mutex;

pub struct LocalCollector {
    host_id: String,
    sys: Mutex<system::SystemCollector>,
    gpu: Mutex<gpu::GpuCollector>,
    hardware: Mutex<hardware::Scanner>,
    docker: docker::DockerCollector,
    ai: ai::AiProbePool,
}

impl LocalCollector {
    pub fn new(host_id: impl Into<String>, host_root: Option<String>) -> Self {
        Self {
            host_id: host_id.into(),
            sys: Mutex::new(system::SystemCollector::new(host_root)),
            gpu: Mutex::new(gpu::GpuCollector::new()),
            hardware: Mutex::default(),
            docker: docker::DockerCollector::new(),
            ai: ai::AiProbePool::new(),
        }
    }

    pub fn docker(&self) -> &docker::DockerCollector {
        &self.docker
    }

    pub async fn collect(&self, ai_configs: &[AiServerConfig]) -> HostSnapshot {
        let hardware = self.hardware.lock().expect("hardware scanner poisoned").poll();
        let sys_part = {
            let mut s = self.sys.lock().expect("sys collector poisoned");
            s.collect()
        };

        let (mut gpus, gpu_fallback) = {
            let mut g = self.gpu.lock().expect("gpu collector poisoned");
            (g.collect(&sys_part.pid_info), g.fallback())
        };

        #[cfg(target_os = "linux")]
        let (docker, ai_servers, temperatures) = tokio::join!(
            self.docker.collect(), self.ai.probe_all(ai_configs), temperatures::local()
        );
        #[cfg(not(target_os = "linux"))]
        let (docker, ai_servers) = tokio::join!(self.docker.collect(), self.ai.probe_all(ai_configs));
        #[cfg(not(target_os = "linux"))]
        let temperatures = Vec::new();

        // Resolve 12-char container IDs on GPU processes to human-readable container names
        if !docker.items.is_empty() && !gpus.is_empty() {
            let cid_to_name: std::collections::HashMap<&str, &str> = docker
                .items
                .iter()
                .map(|c| (c.short_id.as_str(), c.name.as_str()))
                .collect();
            for g in &mut gpus {
                for p in &mut g.processes {
                    if let Some(cid) = p.container.as_deref() {
                        if let Some(&cname) = cid_to_name.get(cid) {
                            p.container = Some(cname.to_string());
                        }
                    }
                }
            }
        }

        let mut snapshot = HostSnapshot {
            host_id: self.host_id.clone(),
            hostname: sys_part.hostname,
            os_name: sys_part.os_name,
            os_family: sys_part.os_family,
            arch: sys_part.arch,
            kernel: sys_part.kernel,
            machine_model: sys_part.machine_model,
            uptime_s: sys_part.uptime_s,
            boot_id: linux_boot_id(),
            root_read_only: linux_root_read_only(),
            at_ms: chrono::Utc::now().timestamp_millis(),
            collection_issues: vec![],
            temperatures,
            cpu: sys_part.cpu,
            memory: sys_part.memory,
            processes: sys_part.processes,
            disks: sys_part.disks,
            physical_disks: sys_part.physical_disks,
            disk_io: sys_part.disk_io,
            network: sys_part.network,
            gpus,
            gpu_fallback: None,
            hardware,
            docker,
            ai_servers,
        };
        if !snapshot.temperatures.is_empty() {
            snapshot.cpu.temp_c = temperatures::cpu_max(&snapshot.temperatures);
        }
        if let Some(fallback) = gpu_fallback {
            snapshot.set_gpu_fallback(fallback);
        }
        snapshot
    }
}

fn linux_boot_id() -> Option<String> {
    #[cfg(target_os = "linux")]
    return std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .ok()
        .map(|v| v.trim().to_owned());
    #[cfg(not(target_os = "linux"))]
    None
}

fn linux_root_read_only() -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        let mounts = std::fs::read_to_string("/proc/self/mountinfo").ok()?;
        return mounts.lines().find_map(|line| {
            let mut fields = line.split_whitespace();
            if fields.nth(4)? != "/" {
                return None;
            }
            match fields.next()?.split(',').next()? {
                "ro" => Some(true),
                "rw" => Some(false),
                _ => None,
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    None
}
