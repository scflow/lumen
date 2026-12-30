export type TabId =
  | 'overview'
  | 'compute'
  | 'storage'
  | 'diskio'
  | 'network'
  | 'gpu'
  | 'temperature'
  | 'hardware'
  | 'containers'
  | 'hosts'
  | 'settings';
export type TimeRange = '15m' | '1h' | '6h' | '24h' | '7d';
export type ThemeMode = 'system' | 'dark' | 'light';

export interface CollectionIssue {
  source: 'system' | 'partial' | 'temperature' | 'processes' | 'mounts' | 'disks' | 'disk_io' | 'network' | 'ports' | 'docker' | 'gpu';
  kind: 'timeout' | 'failed';
}

export interface GpuFallback {
  kind: 'driver_mismatch' | 'nvml_unavailable' | 'matched_nvml';
  source?: 'system' | 'private' | 'temporary';
  kernel_version: string | null;
  library_version: string | null;
  devices: {
    name: string;
    pci_bus_id: string;
    uuid: string | null;
    minor: number | null;
  }[];
}

export interface TemperatureSensor {
  id: string;
  source: string;
  celsius: number;
  critical_c?: number;
  throttle_count?: number;
}

export interface HostSnapshot {
  host_id: string;
  hostname: string;
  os_name: string;
  os_family: string;
  arch: string;
  kernel: string | null;
  machine_model: string | null;
  uptime_s: number;
  at_ms: number;
  collection_issues?: CollectionIssue[];
  gpu_fallback?: GpuFallback;
  temperatures?: TemperatureSensor[];
  cpu: {
    usage_pct: number;
    cores: number;
    physical_cores: number | null;
    model: string;
    freq_mhz: number | null;
    per_core: number[];
    load1: number | null;
    load5: number | null;
    load15: number | null;
    temp_c: number | null;
  };
  memory: {
    total_bytes: number;
    used_bytes: number;
    available_bytes: number;
    cached_bytes: number;
    buffers_bytes: number;
    used_pct: number;
    swap_total_bytes: number;
    swap_used_bytes: number;
  };
  processes: ProcessItem[];
  disks: MountUsage[];
  physical_disks: PhysicalDisk[];
  disk_io: DiskIoSnapshot;
  network: NetworkSnapshot;
  gpus: GpuDevice[];
  platform_gpus?: PlatformGpu[];
  docker: DockerSnapshot;
  ai_servers: AiServerStatus[];
}

export interface ProcessItem {
  pid: number;
  elapsed_s?: number | null;
  user: string;
  name: string;
  cmd: string;
  cpu_pct: number;
  mem_pct: number;
  rss_bytes: number;
  state: string;
  disk_read_b_s: number | null;
  disk_write_b_s: number | null;
}

export interface MountUsage {
  mount: string;
  device: string;
  fs_type: string;
  total_bytes: number;
  used_bytes: number;
  used_pct: number;
  is_virtual: boolean;
  parent_disk: string | null;
}

export interface PhysicalDisk {
  name: string;
  model: string | null;
  transport: string | null;
  rotational: boolean | null;
  size_bytes: number;
  temp_c: number | null;
  serial: string | null;
  mounts: MountUsage[];
}

export interface DiskScanEntry {
  path: string;
  name: string;
  size_bytes: number;
  pct_of_parent: number;
  is_dir: boolean;
}

export interface DiskScanResult {
  host_id: string;
  path: string;
  total_bytes: number;
  scanned_at_ms: number;
  cached: boolean;
  entries: DiskScanEntry[];
}

export interface DiskIoSnapshot {
  available: boolean;
  warming_up: boolean;
  sample_interval_s: number | null;
  total_read_mb_s: number;
  total_write_mb_s: number;
  total_read_iops: number;
  total_write_iops: number;
  devices: DiskIoDevice[];
}

export interface DiskIoDevice {
  device: string;
  physical: boolean;
  read_mb_s: number;
  write_mb_s: number;
  read_iops: number | null;
  write_iops: number | null;
  util_pct: number | null;
  read_lat_ms: number | null;
  write_lat_ms: number | null;
}

export interface NetworkSnapshot {
  rx_mb_s: number;
  tx_mb_s: number;
  primary_iface: string | null;
  primary_ip: string | null;
  gateway: string | null;
  dns: string[];
  ifaces: NetIface[];
  listening_ports: ListeningPort[];
}

export interface NetIface {
  name: string;
  kind: string;
  state: string;
  ipv4: string[];
  ipv6: string[];
  mac: string | null;
  mtu: number | null;
  speed_mbps: number | null;
  rx_mb_s: number;
  tx_mb_s: number;
  total_rx_bytes: number;
  total_tx_bytes: number;
}

export interface ListeningPort {
  proto: string;
  address: string;
  port: number;
  process: string | null;
  pid: number | null;
}

export interface PlatformGpu {
  id: string;
  name: string;
  bus?: 'platform' | 'pci';
  vendor?: string;
  driver: string | null;
  runtime_status: string | null;
  active_ms: number | null;
  suspended_ms: number | null;
  current_hz: number | null;
  min_hz: number | null;
  max_hz: number | null;
  frequencies_hz: number[];
  governor: string | null;
  util_pct?: number;
  vram_used_bytes?: number;
  vram_total_bytes?: number;
}

export interface GpuDevice {
  index: number;
  name: string;
  uuid: string;
  driver_version: string | null;
  pci_bus_id: string | null;
  pcie_gen: number | null;
  pcie_width: number | null;
  util_pct: number | null;
  mem_util_pct: number | null;
  encoder_util_pct: number | null;
  decoder_util_pct: number | null;
  vram_used_mb: number;
  vram_total_mb: number;
  temp_c: number | null;
  power_w: number | null;
  power_limit_w: number | null;
  fan_pct: number | null;
  clock_mhz: number | null;
  max_clock_mhz: number | null;
  mem_clock_mhz: number | null;
  pstate: string | null;
  throttle_reasons: string[];
  processes: GpuProcess[];
}

export interface GpuProcess {
  pid: number;
  elapsed_s?: number | null;
  name: string;
  container: string | null;
  kind: string | null;
  used_vram_mb: number;
}

export interface DockerSnapshot {
  available: boolean;
  server_version: string | null;
  running: number;
  stopped: number;
  unhealthy: number;
  items: ContainerItem[];
}

export interface ContainerItem {
  id: string;
  short_id: string;
  name: string;
  image: string;
  state: string;
  status: string;
  health: string | null;
  created: number;
  started_at: string | null;
  finished_at: string | null;
  exit_code: number | null;
  restart_count: number | null;
  restart_policy: string | null;
  cpu_pct: number | null;
  mem_used_bytes: number | null;
  mem_limit_bytes: number | null;
  ip_address: string | null;
  ports: string[];
}

export interface AiServerConfig {
  id: string;
  name: string;
  provider: string;
  url: string;
  host_id: string;
}

export interface AiServerStatus {
  id: string;
  name: string;
  provider: string;
  url: string;
  online: boolean;
  latency_ms: number | null;
  error: string | null;
  loaded_models: {
    name: string;
    size_mb: number | null;
    vram_mb: number | null;
    context_len: number | null;
    parameter_size: string | null;
  }[];
}

export interface HostRecord {
  id: string;
  name: string;
  mode: 'local' | 'agent' | 'ssh';
  address: string | null;
  ssh_key_path: string | null;
  os_family: string | null;
  tags: string[];
  created_at: number;
}

export interface HostTestResult {
  ok: boolean;
  latency_ms: number;
  os_name: string | null;
  os_family: string | null;
  hostname: string | null;
  has_docker: boolean;
  has_gpu: boolean;
  detail: string | null;
  error: string | null;
}

export interface SshConfigCandidate {
  alias: string;
  hostname: string | null;
  user: string | null;
  port: number | null;
  identity_file: string | null;
  proxy_jump: string | null;
  already_added: boolean;
  skip_reason: string | null;
}

export interface SshConfigDiscovery {
  config_path: string | null;
  entries: SshConfigCandidate[];
}

export interface SshImportOutcome {
  alias: string;
  status: 'imported' | 'skipped' | 'exists';
  host_id: string | null;
  os_family: string | null;
  detail: string | null;
  reason: string | null;
}

export interface SshConfigImportResult {
  imported: number;
  skipped: number;
  already_exists: number;
  items: SshImportOutcome[];
}

export interface HostSummary {
  id: string;
  name: string;
  mode: 'local' | 'agent' | 'ssh';
  online: boolean;
  os_family: string;
  os_name: string;
  last_seen_ms: number;
  collection_issues?: CollectionIssue[];
  cpu_pct: number | null;
  mem_pct: number | null;
  gpu_count: number;
  gpu_fallback_kind?: GpuFallback['kind'];
  gpu_util_max: number | null;
  vram_used_mb: number | null;
  vram_total_mb: number | null;
  disk_read_mb_s: number | null;
  disk_write_mb_s: number | null;
  containers_running: number;
  containers_total: number;
  capabilities: {
    gpu: boolean;
    docker: boolean;
    disk_io: boolean;
    ai: boolean;
  };
}

export interface HistoryResponse {
  host_id: string;
  range: string;
  bucket_sec: number;
  timestamps: number[];
  cpu: (number | null)[];
  mem_pct: (number | null)[];
  gpu_util: (number | null)[];
  vram_used_gb: (number | null)[];
  gpu_power: (number | null)[];
  gpu_temp: (number | null)[];
  disk_read: (number | null)[];
  disk_write: (number | null)[];
  net_rx: (number | null)[];
  net_tx: (number | null)[];
  disk_devices: Record<
    string,
    {
      read_mb_s: (number | null)[];
      write_mb_s: (number | null)[];
      util_pct: (number | null)[];
    }
  >;
  gpu_series: Record<
    string,
    {
      util_pct: (number | null)[];
      vram_used_gb: (number | null)[];
      temp_c: (number | null)[];
      power_w: (number | null)[];
      fan_pct?: (number | null)[];
      clock_mhz?: (number | null)[];
      throttled?: boolean[];
    }
  >;
  gpu_services?: Record<string, (number | null)[]>;
}

export interface AlertRule {
  id: string;
  name: string;
  host_id: string;
  metric: string;
  threshold: number;
  duration_s: number;
  severity: 'warn' | 'crit';
  has_webhook?: boolean;
  enabled: boolean;
}

export interface AlertEvent {
  id: number;
  one_shot?: boolean;
  rule_id: string;
  rule_name: string;
  subject: string;
  started_at: number;
  host_id: string;
  severity: 'warn' | 'crit' | 'resolved';
  value: number;
  threshold: number;
  message: string;
  ts: number;
}
