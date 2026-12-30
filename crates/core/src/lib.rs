//! Shared telemetry, fleet, history, alert, storage-scan, and agent ingestion models for Lumen.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Structured diagnostics only. Remote command output never goes to the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionSource {
    System,
    Partial,
    Temperature,
    Processes,
    Mounts,
    Disks,
    DiskIo,
    Network,
    Ports,
    Docker,
    Gpu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "source", rename_all = "snake_case")]
pub enum CollectionIssue {
    Timeout(CollectionSource),
    Failed(CollectionSource),
}

/// Full point-in-time telemetry snapshot for a single host (local hub or remote).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostSnapshot {
    pub host_id: String,
    pub hostname: String,
    pub os_name: String,
    pub os_family: String,
    pub arch: String,
    #[serde(default)]
    pub kernel: Option<String>,
    #[serde(default)]
    pub machine_model: Option<String>,
    pub uptime_s: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_read_only: Option<bool>,
    pub at_ms: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collection_issues: Vec<CollectionIssue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub temperatures: Vec<TemperatureSensor>,
    pub cpu: CpuSnapshot,
    pub memory: MemorySnapshot,
    #[serde(default)]
    pub processes: Vec<ProcessItem>,
    pub disks: Vec<MountUsage>,
    #[serde(default)]
    pub physical_disks: Vec<PhysicalDisk>,
    pub disk_io: DiskIoSnapshot,
    pub network: NetworkSnapshot,
    pub gpus: Vec<GpuDevice>,
    /// Linux sysfs or Windows adapter inventory, separate from indexed NVML time series.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub platform_gpus: Vec<PlatformGpu>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_fallback: Option<GpuFallback>,
    /// Only attached on a hardware scan. Older agents omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware: Option<HardwareScan>,
    pub docker: DockerSnapshot,
    pub ai_servers: Vec<AiServerStatus>,
}

/// Sensor IDs are scoped to a host and independent of hwmon enumeration.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TemperatureSensor {
    pub id: String,
    pub source: String,
    pub celsius: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub critical_c: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub throttle_count: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CpuSnapshot {
    pub usage_pct: f32,
    pub cores: u32,
    #[serde(default)]
    pub physical_cores: Option<u32>,
    pub model: String,
    #[serde(default)]
    pub freq_mhz: Option<u32>,
    #[serde(default)]
    pub per_core: Vec<f32>,
    pub load1: Option<f32>,
    pub load5: Option<f32>,
    pub load15: Option<f32>,
    pub temp_c: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MemorySnapshot {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    #[serde(default)]
    pub cached_bytes: u64,
    #[serde(default)]
    pub buffers_bytes: u64,
    pub used_pct: f32,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
}

/// htop-style process entry (sorted/searchable by CPU, memory, or disk I/O).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessItem {
    pub pid: u32,
    /// Wall time since process start, when reported by the host.
    #[serde(default)]
    pub elapsed_s: Option<u64>,
    pub user: String,
    pub name: String,
    #[serde(default)]
    pub cmd: String,
    pub cpu_pct: f32,
    pub mem_pct: f32,
    pub rss_bytes: u64,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub disk_read_b_s: Option<u64>,
    #[serde(default)]
    pub disk_write_b_s: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MountUsage {
    pub mount: String,
    pub device: String,
    pub fs_type: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub used_pct: f32,
    /// True for virtual/system filesystems (`/run`, `/dev/shm`, `efivars`, `tmpfs`, etc.).
    #[serde(default)]
    pub is_virtual: bool,
    /// Backing physical disk name if known (e.g. `nvme0n1`, `sda`, `md0`).
    #[serde(default)]
    pub parent_disk: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhysicalDisk {
    pub name: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub transport: Option<String>, // "nvme" | "sata" | "usb" | "raid" | "virtio"
    #[serde(default)]
    pub rotational: Option<bool>, // Some(false)=SSD, Some(true)=HDD
    pub size_bytes: u64,
    #[serde(default)]
    pub temp_c: Option<f32>,
    #[serde(default)]
    pub serial: Option<String>,
    #[serde(default)]
    pub mounts: Vec<MountUsage>,
}

/// On-demand cached directory usage breakdown (never polled automatically).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskScanEntry {
    pub path: String,
    pub name: String,
    pub size_bytes: u64,
    pub pct_of_parent: f32,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskScanResult {
    pub host_id: String,
    pub path: String,
    pub total_bytes: u64,
    pub scanned_at_ms: i64,
    pub cached: bool,
    pub entries: Vec<DiskScanEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DiskIoSnapshot {
    pub available: bool,
    pub warming_up: bool,
    pub sample_interval_s: Option<f32>,
    pub total_read_mb_s: f32,
    pub total_write_mb_s: f32,
    #[serde(default)]
    pub total_read_iops: f32,
    #[serde(default)]
    pub total_write_iops: f32,
    pub devices: Vec<DiskIoDevice>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskIoDevice {
    pub device: String,
    pub physical: bool,
    pub read_mb_s: f32,
    pub write_mb_s: f32,
    #[serde(default)]
    pub read_iops: Option<f32>,
    #[serde(default)]
    pub write_iops: Option<f32>,
    pub util_pct: Option<f32>,
    pub read_lat_ms: Option<f32>,
    pub write_lat_ms: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NetworkSnapshot {
    pub rx_mb_s: f32,
    pub tx_mb_s: f32,
    pub primary_iface: Option<String>,
    #[serde(default)]
    pub primary_ip: Option<String>,
    #[serde(default)]
    pub gateway: Option<String>,
    #[serde(default)]
    pub dns: Vec<String>,
    pub ifaces: Vec<NetIface>,
    #[serde(default)]
    pub listening_ports: Vec<ListeningPort>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetIface {
    pub name: String,
    #[serde(default)]
    pub kind: String, // "ethernet" | "wifi" | "virtual" | "vpn" | "other"
    #[serde(default)]
    pub state: String, // "up" | "down" | "unknown"
    #[serde(default)]
    pub ipv4: Vec<String>,
    #[serde(default)]
    pub ipv6: Vec<String>,
    #[serde(default)]
    pub mac: Option<String>,
    #[serde(default)]
    pub mtu: Option<u32>,
    #[serde(default)]
    pub speed_mbps: Option<u32>,
    pub rx_mb_s: f32,
    pub tx_mb_s: f32,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListeningPort {
    pub proto: String,
    pub address: String,
    pub port: u16,
    #[serde(default)]
    pub process: Option<String>,
    #[serde(default)]
    pub pid: Option<u32>,
}

pub const HARDWARE_INTERVAL_SECS: u64 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HardwareKind {
    Gpu,
    Network,
    Disk,
    Controller,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HardwareDevice {
    pub id: String,
    pub name: String,
    pub fields: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HardwareScan {
    pub system: BTreeMap<String, String>,
    /// Absent groups were unreadable. Only a complete group can confirm a removal.
    #[serde(deserialize_with = "inventory_groups")]
    pub groups: BTreeMap<HardwareKind, Vec<HardwareDevice>>,
}

/// Windows root-enumerated and software display outputs can appear and
/// disappear with remote sessions. Only apply this to display devices.
pub fn is_virtual_display(id: &str) -> bool {
    id.split_once('\\').is_some_and(|(bus, _)| {
        bus.eq_ignore_ascii_case("ROOT") || bus.eq_ignore_ascii_case("SWD")
    })
}

// The local CIM probe and older agents both enter through HardwareScan.
// Keep a successfully read but empty group distinct from a failed scan.
fn inventory_groups<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<HardwareKind, Vec<HardwareDevice>>, D::Error> {
    let mut groups = BTreeMap::<HardwareKind, Vec<HardwareDevice>>::deserialize(deserializer)?;
    if let Some(gpus) = groups.get_mut(&HardwareKind::Gpu) {
        gpus.retain(|gpu| !is_virtual_display(&gpu.id));
    }
    Ok(groups)
}

/// Earlier agents supplied only Arm platform devices.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuBus {
    #[default]
    Platform,
    Pci,
}

fn legacy_gpu_vendor() -> String {
    "Arm".into()
}

/// Runtime PM includes idle time. Only a driver load counter supplies utilization.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlatformGpu {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub bus: GpuBus,
    #[serde(default = "legacy_gpu_vendor")]
    pub vendor: String,
    pub driver: Option<String>,
    pub runtime_status: Option<String>,
    pub active_ms: Option<u64>,
    pub suspended_ms: Option<u64>,
    pub current_hz: Option<u64>,
    pub min_hz: Option<u64>,
    pub max_hz: Option<u64>,
    pub frequencies_hz: Vec<u64>,
    pub governor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub util_pct: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vram_used_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vram_total_bytes: Option<u64>,
}

/// Kernel inventory is separate from telemetry. A device minor is not an NVML
/// index, and discovering a device says nothing about its workload or health.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuIdentity {
    pub name: String,
    pub pci_bus_id: String,
    pub uuid: Option<String>,
    pub minor: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuFallbackKind {
    DriverMismatch,
    NvmlUnavailable,
    MatchedNvml,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NvmlSource {
    System,
    Private,
    Temporary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuFallback {
    pub kind: GpuFallbackKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<NvmlSource>,
    pub kernel_version: Option<String>,
    pub library_version: Option<String>,
    pub devices: Vec<GpuIdentity>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuDevice {
    pub index: u32,
    pub name: String,
    pub uuid: String,
    #[serde(default)]
    pub driver_version: Option<String>,
    #[serde(default)]
    pub pci_bus_id: Option<String>,
    #[serde(default)]
    pub pcie_gen: Option<u32>,
    #[serde(default)]
    pub pcie_width: Option<u32>,
    pub util_pct: Option<f32>,
    pub mem_util_pct: Option<f32>,
    #[serde(default)]
    pub encoder_util_pct: Option<f32>,
    #[serde(default)]
    pub decoder_util_pct: Option<f32>,
    pub vram_used_mb: f32,
    pub vram_total_mb: f32,
    pub temp_c: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_temp_c: Option<f32>,
    pub power_w: Option<f32>,
    pub power_limit_w: Option<f32>,
    pub fan_pct: Option<u32>,
    pub clock_mhz: Option<u32>,
    #[serde(default)]
    pub max_clock_mhz: Option<u32>,
    #[serde(default)]
    pub mem_clock_mhz: Option<u32>,
    pub pstate: Option<String>,
    pub throttle_reasons: Vec<String>,
    pub processes: Vec<GpuProcess>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuProcess {
    pub pid: u32,
    /// Wall time since process start, including time before GPU use.
    #[serde(default)]
    pub elapsed_s: Option<u64>,
    pub name: String,
    #[serde(default)]
    pub container: Option<String>,
    #[serde(default)]
    pub kind: Option<String>, // "compute" | "graphics"
    pub used_vram_mb: f32,
}

impl GpuProcess {
    /// Human-friendly workload label: container name if containerized, else `host:<binary>`.
    pub fn service_label(&self) -> String {
        if let Some(c) = &self.container {
            let trimmed = c.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        let first_tok = self.name.split_whitespace().next().unwrap_or(&self.name);
        let base = first_tok
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(first_tok)
            .trim();
        let clean = if base.is_empty() {
            format!("pid-{}", self.pid)
        } else {
            base.to_string()
        };
        format!("host:{clean}")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DockerSnapshot {
    pub available: bool,
    pub server_version: Option<String>,
    pub running: u32,
    pub stopped: u32,
    pub unhealthy: u32,
    pub items: Vec<ContainerItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContainerItem {
    pub id: String,
    pub short_id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub health: Option<String>,
    pub created: i64,
    #[serde(default)]
    pub started_at: Option<String>,
    #[serde(default)]
    pub finished_at: Option<String>,
    #[serde(default)]
    pub exit_code: Option<i64>,
    #[serde(default)]
    pub restart_count: Option<u32>,
    #[serde(default)]
    pub restart_policy: Option<String>,
    #[serde(default)]
    pub cpu_pct: Option<f32>,
    #[serde(default)]
    pub mem_used_bytes: Option<u64>,
    #[serde(default)]
    pub mem_limit_bytes: Option<u64>,
    #[serde(default)]
    pub ip_address: Option<String>,
    pub ports: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiServerConfig {
    pub id: String,
    pub name: String,
    pub provider: String, // "ollama" | "openai"
    pub url: String,
    pub host_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiServerStatus {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub url: String,
    pub online: bool,
    pub latency_ms: Option<u32>,
    pub error: Option<String>,
    pub loaded_models: Vec<LoadedModel>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoadedModel {
    pub name: String,
    pub size_mb: Option<f32>,
    pub vram_mb: Option<f32>,
    pub context_len: Option<u64>,
    pub parameter_size: Option<String>,
}

/// Compact time-series sample stored in Ring Buffer & weekly SQLite shards.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricPoint {
    pub ts: i64,
    pub cpu_pct: f32,
    pub mem_pct: f32,
    pub mem_used_gb: f32,
    pub load1: Option<f32>,
    pub gpu_util_max: Option<f32>,
    pub vram_used_mb: Option<f32>,
    pub vram_total_mb: Option<f32>,
    pub gpu_temp_max: Option<f32>,
    pub gpu_power_w: Option<f32>,
    pub disk_read_mb_s: f32,
    pub disk_write_mb_s: f32,
    pub net_rx_mb_s: f32,
    pub net_tx_mb_s: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskIoPoint {
    pub ts: i64,
    pub device: String,
    pub read_mb_s: f32,
    pub write_mb_s: f32,
    pub util_pct: Option<f32>,
    pub read_lat_ms: Option<f32>,
    pub write_lat_ms: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuPoint {
    pub ts: i64,
    pub gpu_index: u32,
    pub util_pct: Option<f32>,
    pub vram_used_mb: f32,
    pub temp_c: Option<f32>,
    pub power_w: Option<f32>,
    #[serde(default)]
    pub fan_pct: Option<u32>,
    #[serde(default)]
    pub clock_mhz: Option<u32>,
    #[serde(default)]
    pub throttled: bool,
    #[serde(default)]
    pub thermal: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuProcPoint {
    pub ts: i64,
    pub service: String,
    pub vram_used_mb: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HostMode {
    Local,
    Agent,
    Ssh,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostRecord {
    pub id: String,
    pub name: String,
    pub mode: HostMode,
    pub address: Option<String>,
    #[serde(default)]
    pub ssh_key_path: Option<String>,
    pub os_family: Option<String>,
    pub tags: Vec<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostTestResult {
    pub ok: bool,
    pub latency_ms: u32,
    pub os_name: Option<String>,
    pub os_family: Option<String>,
    pub hostname: Option<String>,
    pub has_docker: bool,
    pub has_gpu: bool,
    pub detail: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SshConfigCandidate {
    pub alias: String,
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_file: Option<String>,
    pub proxy_jump: Option<String>,
    pub already_added: bool,
    pub skip_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SshConfigDiscovery {
    pub config_path: Option<String>,
    pub entries: Vec<SshConfigCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SshImportOutcome {
    pub alias: String,
    pub status: String, // "imported" | "skipped" | "exists"
    pub host_id: Option<String>,
    pub os_family: Option<String>,
    pub detail: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SshConfigImportResult {
    pub imported: u32,
    pub skipped: u32,
    pub already_exists: u32,
    pub items: Vec<SshImportOutcome>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HostCapabilities {
    pub gpu: bool,
    pub docker: bool,
    pub disk_io: bool,
    pub ai: bool,
}

/// Summary card for the Fleet Pill Bar and Sidebar switcher.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostSummary {
    pub id: String,
    pub name: String,
    pub mode: HostMode,
    pub online: bool,
    pub os_family: String,
    pub os_name: String,
    pub last_seen_ms: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collection_issues: Vec<CollectionIssue>,
    pub cpu_pct: Option<f32>,
    pub mem_pct: Option<f32>,
    pub gpu_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_fallback_kind: Option<GpuFallbackKind>,
    pub gpu_util_max: Option<f32>,
    pub vram_used_mb: Option<f32>,
    pub vram_total_mb: Option<f32>,
    pub disk_read_mb_s: Option<f32>,
    pub disk_write_mb_s: Option<f32>,
    pub containers_running: u32,
    pub containers_total: u32,
    pub capabilities: HostCapabilities,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FleetResponse {
    pub version: String,
    pub hosts: Vec<HostSummary>,
}

/// Columnar time-series payload aligned directly for uPlot `[x, y1, y2, ...]`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HistoryResponse {
    pub host_id: String,
    pub range: String,
    pub bucket_sec: i64,
    pub timestamps: Vec<i64>,
    pub cpu: Vec<Option<f32>>,
    pub mem_pct: Vec<Option<f32>>,
    pub gpu_util: Vec<Option<f32>>,
    pub vram_used_gb: Vec<Option<f32>>,
    pub gpu_power: Vec<Option<f32>>,
    pub gpu_temp: Vec<Option<f32>>,
    pub disk_read: Vec<Option<f32>>,
    pub disk_write: Vec<Option<f32>>,
    pub net_rx: Vec<Option<f32>>,
    pub net_tx: Vec<Option<f32>>,
    pub disk_devices: BTreeMap<String, DiskSeries>,
    pub gpu_series: BTreeMap<u32, GpuSeries>,
    #[serde(default)]
    pub gpu_services: BTreeMap<String, Vec<Option<f32>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DiskSeries {
    pub read_mb_s: Vec<Option<f32>>,
    pub write_mb_s: Vec<Option<f32>>,
    pub util_pct: Vec<Option<f32>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GpuSeries {
    pub util_pct: Vec<Option<f32>>,
    pub vram_used_gb: Vec<Option<f32>>,
    pub temp_c: Vec<Option<f32>>,
    pub power_w: Vec<Option<f32>>,
    #[serde(default)]
    pub fan_pct: Vec<Option<f32>>,
    #[serde(default)]
    pub clock_mhz: Vec<Option<f32>>,
    #[serde(default)]
    pub throttled: Vec<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertRule {
    pub id: String,
    pub name: String,
    pub host_id: String, // "*" for all hosts
    pub metric: String,
    pub threshold: f32,
    pub duration_s: u32,
    pub severity: String,
    #[serde(skip_serializing)]
    pub webhook_url: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertEvent {
    pub id: i64,
    /// An observation such as a boot or an OOM, with no pending resolution.
    #[serde(default)]
    pub one_shot: bool,
    pub rule_id: String,
    pub rule_name: String,
    pub subject: String,
    pub started_at: i64,
    pub host_id: String,
    pub severity: String,
    pub value: f32,
    pub threshold: f32,
    pub message: String,
    pub ts: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentIngestPayload {
    pub agent_version: String,
    pub snapshot: HostSnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum StreamEvent {
    Snapshot(HostSnapshot),
    Fleet(Vec<HostSummary>),
    Alert(AlertEvent),
}

impl HostSnapshot {
    pub fn set_gpu_fallback(&mut self, fallback: GpuFallback) {
        if fallback.kind != GpuFallbackKind::MatchedNvml
            && !self.collection_issues.iter().any(|issue| {
                matches!(
                    issue,
                    CollectionIssue::Timeout(CollectionSource::Gpu)
                        | CollectionIssue::Failed(CollectionSource::Gpu)
                )
            })
        {
            self.collection_issues
                .push(CollectionIssue::Failed(CollectionSource::Gpu));
        }
        self.gpu_fallback = Some(fallback);
    }

    pub fn to_metric_point(&self) -> MetricPoint {
        let gpu_util_max = self.gpus.iter().filter_map(|g| g.util_pct).reduce(f32::max);
        let gpu_temp_max = self.gpus.iter().filter_map(|g| g.temp_c).reduce(f32::max);
        let (vram_used_mb, vram_total_mb) = if self.gpus.is_empty() {
            (None, None)
        } else {
            (
                Some(self.gpus.iter().map(|g| g.vram_used_mb).sum()),
                Some(self.gpus.iter().map(|g| g.vram_total_mb).sum()),
            )
        };
        let gpu_power_w = {
            let powers: Vec<f32> = self.gpus.iter().filter_map(|g| g.power_w).collect();
            if powers.is_empty() {
                None
            } else {
                Some(powers.into_iter().sum())
            }
        };

        MetricPoint {
            ts: self.at_ms / 1000,
            cpu_pct: self.cpu.usage_pct,
            mem_pct: self.memory.used_pct,
            mem_used_gb: (self.memory.used_bytes as f64 / 1_073_741_824.0) as f32,
            load1: self.cpu.load1,
            gpu_util_max,
            vram_used_mb,
            vram_total_mb,
            gpu_temp_max,
            gpu_power_w,
            disk_read_mb_s: self.disk_io.total_read_mb_s,
            disk_write_mb_s: self.disk_io.total_write_mb_s,
            net_rx_mb_s: self.network.rx_mb_s,
            net_tx_mb_s: self.network.tx_mb_s,
        }
    }

    pub fn to_disk_io_points(&self) -> Vec<DiskIoPoint> {
        if !self.disk_io.available {
            return Vec::new();
        }
        let ts = self.at_ms / 1000;
        self.disk_io
            .devices
            .iter()
            .map(|d| DiskIoPoint {
                ts,
                device: d.device.clone(),
                read_mb_s: d.read_mb_s,
                write_mb_s: d.write_mb_s,
                util_pct: d.util_pct,
                read_lat_ms: d.read_lat_ms,
                write_lat_ms: d.write_lat_ms,
            })
            .collect()
    }

    pub fn to_gpu_points(&self) -> Vec<GpuPoint> {
        let ts = self.at_ms / 1000;
        self.gpus
            .iter()
            .map(|g| GpuPoint {
                ts,
                gpu_index: g.index,
                util_pct: g.util_pct,
                vram_used_mb: g.vram_used_mb,
                temp_c: g.temp_c,
                power_w: g.power_w,
                fan_pct: g.fan_pct,
                clock_mhz: g.clock_mhz,
                throttled: !g.throttle_reasons.is_empty(),
                thermal: g.throttle_reasons.iter().any(|r| matches!(r.as_str(), "sw_thermal" | "hw_thermal")),
            })
            .collect()
    }

    /// Aggregate active VRAM (>0 MB) across all GPUs by container name or `host:<executable>`.
    pub fn to_gpu_proc_points(&self) -> Vec<GpuProcPoint> {
        let ts = self.at_ms / 1000;
        let mut by_service: BTreeMap<String, f32> = BTreeMap::new();
        for g in &self.gpus {
            for p in &g.processes {
                if p.used_vram_mb <= 0.0 {
                    continue;
                }
                let svc = p.service_label();
                *by_service.entry(svc).or_insert(0.0) += p.used_vram_mb;
            }
        }
        by_service
            .into_iter()
            .map(|(service, vram_used_mb)| GpuProcPoint {
                ts,
                service,
                vram_used_mb: (vram_used_mb * 10.0).round() / 10.0,
            })
            .collect()
    }

    pub fn to_summary(&self, name: &str, mode: HostMode, online: bool) -> HostSummary {
        let pt = self.to_metric_point();
        let gpu_count = (self.gpus.len()
            .max(self.gpu_fallback.as_ref().map_or(0, |f| f.devices.len()))
            + self.platform_gpus.len()) as u32;
        HostSummary {
            id: self.host_id.clone(),
            name: name.to_string(),
            mode,
            online,
            os_family: self.os_family.clone(),
            os_name: self.os_name.clone(),
            last_seen_ms: self.at_ms,
            collection_issues: self.collection_issues.clone(),
            cpu_pct: Some(self.cpu.usage_pct),
            mem_pct: Some(self.memory.used_pct),
            gpu_count,
            gpu_fallback_kind: self.gpu_fallback.as_ref().map(|f| f.kind),
            gpu_util_max: self
                .platform_gpus
                .iter()
                .filter_map(|g| g.util_pct)
                .chain(pt.gpu_util_max)
                .reduce(f32::max),
            vram_used_mb: pt.vram_used_mb,
            vram_total_mb: pt.vram_total_mb,
            disk_read_mb_s: self
                .disk_io
                .available
                .then_some(self.disk_io.total_read_mb_s),
            disk_write_mb_s: self
                .disk_io
                .available
                .then_some(self.disk_io.total_write_mb_s),
            containers_running: self.docker.running,
            containers_total: self.docker.running + self.docker.stopped,
            capabilities: HostCapabilities {
                gpu: gpu_count > 0,
                docker: self.docker.available,
                disk_io: self.disk_io.available || self.disk_io.warming_up,
                ai: !self.ai_servers.is_empty(),
            },
        }
    }
}

/// Shared virtual-mount classifier so local & remote probes agree on real vs pseudo mounts.
pub fn is_virtual_mount(mount: &str, device: &str, fs_type: &str) -> bool {
    let fs = fs_type.to_ascii_lowercase();
    if matches!(
        fs.as_str(),
        "tmpfs"
            | "devtmpfs"
            | "efivarfs"
            | "squashfs"
            | "overlay"
            | "proc"
            | "sysfs"
            | "cgroup"
            | "cgroup2"
            | "debugfs"
            | "tracefs"
            | "securityfs"
            | "pstore"
            | "mqueue"
            | "hugetlbfs"
            | "autofs"
            | "fusectl"
            | "configfs"
            | "nsfs"
            | "ramfs"
    ) {
        return true;
    }
    if mount == "/dev"
        || mount.starts_with("/dev/")
        || mount == "/run"
        || mount.starts_with("/run/")
        || mount == "/sys"
        || mount.starts_with("/sys/")
        || mount == "/proc"
        || mount.starts_with("/proc/")
        || mount.starts_with("/snap/")
        || mount.starts_with("/boot/efi")
        || mount.starts_with("/var/lib/docker/")
    {
        return true;
    }
    let dev = device.to_ascii_lowercase();
    matches!(
        dev.as_str(),
        "tmpfs" | "udev" | "devtmpfs" | "efivarfs" | "none" | "shm"
    ) || dev.starts_with("loop")
        || dev.starts_with("/dev/loop")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_mount_filter_keeps_real_disks_and_hides_pseudo_fs() {
        assert!(is_virtual_mount("/run", "tmpfs", "tmpfs"));
        assert!(is_virtual_mount("/dev/shm", "tmpfs", "tmpfs"));
        assert!(is_virtual_mount(
            "/sys/firmware/efi/efivars",
            "efivarfs",
            "efivarfs"
        ));
        assert!(is_virtual_mount("/run/user/1000", "tmpfs", "tmpfs"));
        assert!(!is_virtual_mount("/", "/dev/nvme0n1p2", "ext4"));
        assert!(!is_virtual_mount(
            "/home/zr/data8t_ssd",
            "/dev/sda1",
            "ext4"
        ));
        assert!(!is_virtual_mount(
            "/mnt/0E9FEC7E3734C499",
            "/dev/md0",
            "ntfs3"
        ));
    }

    #[test]
    fn snapshot_extracts_gpu_aggregates_and_summary() {
        let snap = HostSnapshot {
            host_id: "local".into(),
            hostname: "workstation".into(),
            os_name: "Linux".into(),
            os_family: "linux".into(),
            arch: "x86_64".into(),
            kernel: Some("6.8.0".into()),
            machine_model: None,
            uptime_s: 3600,
            boot_id: None,
            root_read_only: None,
            at_ms: 1_700_000_000_000,
            collection_issues: vec![],
            temperatures: vec![],
            gpu_fallback: None,
            platform_gpus: vec![],
            hardware: None,
            cpu: CpuSnapshot {
                usage_pct: 42.5,
                cores: 16,
                physical_cores: Some(8),
                model: "Ryzen".into(),
                freq_mhz: Some(4200),
                per_core: vec![40.0, 45.0],
                load1: Some(1.2),
                load5: Some(1.0),
                load15: Some(0.8),
                temp_c: Some(55.0),
            },
            memory: MemorySnapshot {
                total_bytes: 64 * 1024 * 1024 * 1024,
                used_bytes: 32 * 1024 * 1024 * 1024,
                available_bytes: 32 * 1024 * 1024 * 1024,
                cached_bytes: 0,
                buffers_bytes: 0,
                used_pct: 50.0,
                swap_total_bytes: 0,
                swap_used_bytes: 0,
            },
            processes: vec![],
            disks: vec![],
            physical_disks: vec![],
            disk_io: DiskIoSnapshot {
                available: true,
                warming_up: false,
                sample_interval_s: Some(2.0),
                total_read_mb_s: 12.5,
                total_write_mb_s: 4.2,
                total_read_iops: 100.0,
                total_write_iops: 50.0,
                devices: vec![],
            },
            network: NetworkSnapshot::default(),
            gpus: vec![
                GpuDevice {
                    index: 0,
                    name: "RTX 3090".into(),
                    uuid: "GPU-0".into(),
                    driver_version: Some("560.35".into()),
                    pci_bus_id: None,
                    pcie_gen: Some(4),
                    pcie_width: Some(16),
                    util_pct: Some(20.0),
                    mem_util_pct: Some(50.0),
                    encoder_util_pct: None,
                    decoder_util_pct: None,
                    vram_used_mb: 12000.0,
                    vram_total_mb: 24576.0,
                    temp_c: Some(61.0),
                    memory_temp_c: None,
                    power_w: Some(150.0),
                    power_limit_w: Some(350.0),
                    fan_pct: Some(40),
                    clock_mhz: Some(1700),
                    max_clock_mhz: Some(2100),
                    mem_clock_mhz: Some(9751),
                    pstate: Some("P2".into()),
                    throttle_reasons: vec![],
                    processes: vec![],
                },
                GpuDevice {
                    index: 1,
                    name: "RTX 3090".into(),
                    uuid: "GPU-1".into(),
                    driver_version: Some("560.35".into()),
                    pci_bus_id: None,
                    pcie_gen: Some(4),
                    pcie_width: Some(16),
                    util_pct: Some(80.0),
                    mem_util_pct: Some(75.0),
                    encoder_util_pct: None,
                    decoder_util_pct: None,
                    vram_used_mb: 18000.0,
                    vram_total_mb: 24576.0,
                    temp_c: Some(72.0),
                    memory_temp_c: None,
                    power_w: Some(280.0),
                    power_limit_w: Some(350.0),
                    fan_pct: Some(65),
                    clock_mhz: Some(1800),
                    max_clock_mhz: Some(2100),
                    mem_clock_mhz: Some(9751),
                    pstate: Some("P0".into()),
                    throttle_reasons: vec![],
                    processes: vec![],
                },
            ],
            docker: DockerSnapshot {
                available: true,
                server_version: Some("27.0".into()),
                running: 3,
                stopped: 1,
                unhealthy: 0,
                items: vec![],
            },
            ai_servers: vec![],
        };

        let pt = snap.to_metric_point();
        assert_eq!(pt.gpu_util_max, Some(80.0));
        assert_eq!(pt.gpu_temp_max, Some(72.0));
        assert_eq!(pt.gpu_power_w, Some(430.0));
        assert_eq!(pt.vram_used_mb, Some(30000.0));
        assert_eq!(pt.vram_total_mb, Some(49152.0));
    }
}
