//! Direct NVIDIA NVML GPU telemetry collector (<1ms per poll, zero subprocess forks)
//! with PCIe, clocks, encoder/decoder utilization, throttle reasons, and process attribution.

use lumen_core::{GpuDevice, GpuProcess};
use nvml_wrapper::bitmasks::device::ThrottleReasons;
use nvml_wrapper::enum_wrappers::device::{Clock, PerformanceState, TemperatureSensor};
use nvml_wrapper::enums::device::UsedGpuMemory;
use nvml_wrapper::Nvml;
use std::collections::HashMap;
use tracing::{debug, info};

pub struct GpuCollector {
    nvml: Option<Nvml>,
    driver_version: Option<String>,
    init_attempted: bool,
}

impl GpuCollector {
    pub fn new() -> Self {
        Self {
            nvml: None,
            driver_version: None,
            init_attempted: false,
        }
    }

    fn ensure_init(&mut self) {
        if self.init_attempted {
            return;
        }
        self.init_attempted = true;
        match Nvml::init() {
            Ok(nvml) => {
                let count = nvml.device_count().unwrap_or(0);
                self.driver_version = nvml.sys_driver_version().ok();
                info!(gpus = count, driver = ?self.driver_version, "NVML initialized (direct C API)");
                self.nvml = Some(nvml);
            }
            Err(err) => {
                debug!(%err, "NVML unavailable on this host; GPU metrics disabled");
            }
        }
    }

    pub fn collect(&mut self, pid_info: &HashMap<u32, (String, Option<u64>)>) -> Vec<GpuDevice> {
        self.ensure_init();
        let Some(nvml) = &self.nvml else {
            return Vec::new();
        };

        let count = match nvml.device_count() {
            Ok(n) => n,
            Err(_) => return Vec::new(),
        };

        let mut out = Vec::with_capacity(count as usize);
        for idx in 0..count {
            let Ok(dev) = nvml.device_by_index(idx) else {
                continue;
            };
            let name = dev.name().unwrap_or_else(|_| format!("NVIDIA GPU {idx}"));
            let uuid = dev.uuid().unwrap_or_default();
            let pci_bus_id = dev.pci_info().ok().map(|p| p.bus_id);
            let pcie_gen = dev.current_pcie_link_gen().ok();
            let pcie_width = dev.current_pcie_link_width().ok();
            let util = dev.utilization_rates().ok();
            let enc_util = dev.encoder_utilization().ok().map(|u| u.utilization as f32);
            let dec_util = dev.decoder_utilization().ok().map(|u| u.utilization as f32);
            let mem = dev.memory_info().ok();
            let temp_c = dev.temperature(TemperatureSensor::Gpu).ok().map(|t| t as f32);
            let power_w = dev
                .power_usage()
                .ok()
                .map(|mw| ((mw as f64 / 100.0).round() / 10.0) as f32);
            let power_limit_w = dev
                .enforced_power_limit()
                .or_else(|_| dev.power_management_limit())
                .ok()
                .map(|mw| ((mw as f64 / 100.0).round() / 10.0) as f32);
            let fan_pct = dev.fan_speed(0).ok();
            let clock_mhz = dev.clock_info(Clock::Graphics).ok();
            let max_clock_mhz = dev.max_clock_info(Clock::Graphics).ok();
            let mem_clock_mhz = dev.clock_info(Clock::Memory).ok();
            let pstate = dev.performance_state().ok().map(format_pstate);
            let throttle_reasons = dev
                .current_throttle_reasons()
                .ok()
                .map(decode_throttle)
                .unwrap_or_default();

            let mut proc_map: HashMap<u32, (f32, &'static str)> = HashMap::new();
            for p in dev.running_compute_processes().unwrap_or_default() {
                let mb = match p.used_gpu_memory {
                    UsedGpuMemory::Used(bytes) => (bytes as f64 / 1_048_576.0) as f32,
                    UsedGpuMemory::Unavailable => 0.0,
                };
                proc_map.insert(p.pid, (mb, "compute"));
            }
            for p in dev.running_graphics_processes().unwrap_or_default() {
                let mb = match p.used_gpu_memory {
                    UsedGpuMemory::Used(bytes) => (bytes as f64 / 1_048_576.0) as f32,
                    UsedGpuMemory::Unavailable => 0.0,
                };
                if mb > 0.0 {
                    proc_map
                        .entry(p.pid)
                        .and_modify(|e| e.0 = e.0.max(mb))
                        .or_insert((mb, "graphics"));
                }
            }

            let mut processes: Vec<GpuProcess> = proc_map
                .into_iter()
                .filter_map(|(pid, (mb, kind))| {
                    let (name, elapsed_s) = pid_info
                        .get(&pid)
                        .cloned()
                        .unwrap_or_else(|| (format!("pid-{pid}"), None));
                    // On Windows WDDM, filter zero-MB OS shell/UI noise while keeping real workloads.
                    if mb <= 0.0 && is_windows_shell_noise(&name) {
                        return None;
                    }
                    Some(GpuProcess {
                        pid,
                        elapsed_s,
                        name,
                        container: detect_pid_container(pid),
                        kind: Some(kind.to_string()),
                        used_vram_mb: (mb * 10.0).round() / 10.0,
                    })
                })
                .collect();
            processes.sort_by(|a, b| {
                b.used_vram_mb
                    .partial_cmp(&a.used_vram_mb)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });

            out.push(GpuDevice {
                index: idx,
                name,
                uuid,
                driver_version: self.driver_version.clone(),
                pci_bus_id,
                pcie_gen,
                pcie_width,
                util_pct: util.as_ref().map(|u| u.gpu as f32),
                mem_util_pct: util.as_ref().map(|u| u.memory as f32),
                encoder_util_pct: enc_util,
                decoder_util_pct: dec_util,
                vram_used_mb: mem
                    .as_ref()
                    .map(|m| ((m.used as f64 / 1_048_576.0) * 10.0).round() / 10.0)
                    .unwrap_or(0.0) as f32,
                vram_total_mb: mem
                    .as_ref()
                    .map(|m| ((m.total as f64 / 1_048_576.0) * 10.0).round() / 10.0)
                    .unwrap_or(0.0) as f32,
                temp_c,
                power_w,
                power_limit_w,
                fan_pct,
                clock_mhz,
                max_clock_mhz,
                mem_clock_mhz,
                pstate,
                throttle_reasons,
                processes,
            });
        }

        out
    }
}

fn is_windows_shell_noise(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "system"
            | "dwm.exe"
            | "explorer.exe"
            | "msedgewebview2.exe"
            | "tabtip.exe"
            | "textinputhost.exe"
            | "startmenuexperiencehost.exe"
            | "shellhost.exe"
            | "shellexperiencehost.exe"
            | "lockapp.exe"
            | "searchhost.exe"
            | "systemsettings.exe"
            | "applicationframehost.exe"
            | "phoneexperiencehost.exe"
            | "crossdeviceresume.exe"
            | "copilotapp.exe"
            | "copilotapphost.exe"
    )
}

fn detect_pid_container(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(cg) = std::fs::read_to_string(format!("/proc/{pid}/cgroup")) {
            for line in cg.lines() {
                if let Some(pos) = line.find("docker-") {
                    let rest = &line[pos + 7..];
                    let id = rest.split('.').next().unwrap_or("");
                    if id.len() >= 12 {
                        return Some(id[..12].to_string());
                    }
                }
                if let Some(pos) = line.find("/docker/") {
                    let rest = &line[pos + 8..];
                    let id = rest.split('/').next().unwrap_or("");
                    if id.len() >= 12 {
                        return Some(id[..12].to_string());
                    }
                }
            }
        }
    }
    let _ = pid;
    None
}

fn format_pstate(p: PerformanceState) -> String {
    let n = match p {
        PerformanceState::Zero => 0,
        PerformanceState::One => 1,
        PerformanceState::Two => 2,
        PerformanceState::Three => 3,
        PerformanceState::Four => 4,
        PerformanceState::Five => 5,
        PerformanceState::Six => 6,
        PerformanceState::Seven => 7,
        PerformanceState::Eight => 8,
        PerformanceState::Nine => 9,
        PerformanceState::Ten => 10,
        PerformanceState::Eleven => 11,
        PerformanceState::Twelve => 12,
        PerformanceState::Thirteen => 13,
        PerformanceState::Fourteen => 14,
        PerformanceState::Fifteen => 15,
        PerformanceState::Unknown => return "P?".into(),
    };
    format!("P{n}")
}

fn decode_throttle(mask: ThrottleReasons) -> Vec<String> {
    let mut out = Vec::new();
    if mask.contains(ThrottleReasons::SW_THERMAL_SLOWDOWN) {
        out.push("sw_thermal".into());
    }
    if mask.contains(ThrottleReasons::HW_THERMAL_SLOWDOWN) {
        out.push("hw_thermal".into());
    }
    if mask.contains(ThrottleReasons::HW_POWER_BRAKE_SLOWDOWN) {
        out.push("hw_power_brake".into());
    }
    if mask.contains(ThrottleReasons::SW_POWER_CAP) {
        out.push("power_cap".into());
    }
    if mask.contains(ThrottleReasons::HW_SLOWDOWN) {
        out.push("hw_slowdown".into());
    }
    out
}
