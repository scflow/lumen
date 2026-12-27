//! Cross-platform hardware profile, per-core CPU, memory composition, htop processes,
//! physical disks, network interfaces, and disk I/O collector.

use crate::disk_io::DiskIoCollector;
use lumen_core::{
    is_virtual_mount, CpuSnapshot, DiskIoDevice, DiskIoSnapshot, MemorySnapshot, MountUsage,
    NetIface, NetworkSnapshot, PhysicalDisk, ProcessItem,
};
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::time::Instant;
use sysinfo::{
    Components, DiskKind, Disks, Networks, ProcessRefreshKind, ProcessesToUpdate, System, Users,
};

pub struct SystemPart {
    pub hostname: String,
    pub os_name: String,
    pub os_family: String,
    pub arch: String,
    pub kernel: Option<String>,
    pub machine_model: Option<String>,
    pub uptime_s: u64,
    pub cpu: CpuSnapshot,
    pub memory: MemorySnapshot,
    pub processes: Vec<ProcessItem>,
    pub disks: Vec<MountUsage>,
    pub physical_disks: Vec<PhysicalDisk>,
    pub disk_io: DiskIoSnapshot,
    pub network: NetworkSnapshot,
    pub pid_info: HashMap<u32, (String, Option<u64>)>,
}

pub struct SystemCollector {
    sys: System,
    users: Users,
    disks: Disks,
    networks: Networks,
    components: Components,
    disk_io: DiskIoCollector,
    last_net_at: Instant,
    last_proc_io_at: Instant,
    proc_io_warmed: bool,
    cpu_model: String,
    kernel: Option<String>,
    machine_model: Option<String>,
}

impl SystemCollector {
    pub fn new(host_root: Option<String>) -> Self {
        let mut sys = System::new_all();
        sys.refresh_cpu_usage();
        let cpu_model = sys
            .cpus()
            .first()
            .map(|c| c.brand().trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Unknown CPU".to_string());

        let kernel = System::kernel_version();
        let machine_model = read_machine_model();
        let users = Users::new_with_refreshed_list();
        let disks = Disks::new_with_refreshed_list();
        let networks = Networks::new_with_refreshed_list();
        let components = Components::new_with_refreshed_list();
        let disk_io = DiskIoCollector::new(host_root.as_deref());
        let now = Instant::now();

        Self {
            sys,
            users,
            disks,
            networks,
            components,
            disk_io,
            last_net_at: now,
            last_proc_io_at: now,
            proc_io_warmed: false,
            cpu_model,
            kernel,
            machine_model,
        }
    }

    pub fn collect(&mut self) -> SystemPart {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_disk_usage()
                .with_user(sysinfo::UpdateKind::OnlyIfNotSet),
        );
        self.disks.refresh(true);
        self.networks.refresh(true);
        self.components.refresh(true);

        let now = Instant::now();

        let hostname = System::host_name().unwrap_or_else(|| "localhost".to_string());
        let os_name = System::long_os_version()
            .or_else(System::name)
            .unwrap_or_else(|| std::env::consts::OS.to_string());
        let os_family = detect_os_family();
        let arch = System::cpu_arch();
        let uptime_s = System::uptime();

        // CPU (global + per-core for htop view)
        let usage_pct = (self.sys.global_cpu_usage() * 10.0).round() / 10.0;
        let cores = self.sys.cpus().len() as u32;
        let physical_cores = self.sys.physical_core_count().map(|n| n as u32);
        let freq_mhz = self
            .sys
            .cpus()
            .first()
            .map(|c| c.frequency() as u32)
            .filter(|&f| f > 0);
        let per_core: Vec<f32> = self
            .sys
            .cpus()
            .iter()
            .map(|c| (c.cpu_usage() * 10.0).round() / 10.0)
            .collect();
        let load = System::load_average();
        let has_load = cfg!(unix);
        let temp_c = self.read_cpu_temp();

        let cpu = CpuSnapshot {
            usage_pct,
            cores,
            physical_cores,
            model: self.cpu_model.clone(),
            freq_mhz,
            per_core,
            load1: has_load.then_some(((load.one * 100.0).round() / 100.0) as f32),
            load5: has_load.then_some(((load.five * 100.0).round() / 100.0) as f32),
            load15: has_load.then_some(((load.fifteen * 100.0).round() / 100.0) as f32),
            temp_c,
        };

        // Memory
        let total_bytes = self.sys.total_memory();
        let available_bytes = self.sys.available_memory();
        let used_bytes = total_bytes.saturating_sub(available_bytes);
        let free_bytes = self.sys.free_memory();
        let cached_bytes = available_bytes.saturating_sub(free_bytes);
        let used_pct = if total_bytes > 0 {
            (((used_bytes as f64 / total_bytes as f64) * 1000.0).round() / 10.0) as f32
        } else {
            0.0
        };
        let memory = MemorySnapshot {
            total_bytes,
            used_bytes,
            available_bytes,
            cached_bytes,
            buffers_bytes: 0,
            used_pct,
            swap_total_bytes: self.sys.total_swap(),
            swap_used_bytes: self.sys.used_swap(),
        };

        // Disks + Physical Disk grouping
        let mut seen_mounts = HashSet::new();
        let mut disks = Vec::new();
        let mut phys_map: HashMap<String, PhysicalDisk> = HashMap::new();

        for d in &self.disks {
            let total = d.total_space();
            if total == 0 {
                continue;
            }
            let mount = d.mount_point().to_string_lossy().to_string();
            if !seen_mounts.insert(mount.clone()) {
                continue;
            }
            let device = d.name().to_string_lossy().to_string();
            let fs_type = d.file_system().to_string_lossy().to_string();
            let avail = d.available_space();
            let used = total.saturating_sub(avail);
            let pct = (((used as f64 / total as f64) * 1000.0).round() / 10.0) as f32;
            let is_virt = is_virtual_mount(&mount, &device, &fs_type);
            let parent_name = derive_parent_disk(&device, &mount);

            let mu = MountUsage {
                mount: mount.clone(),
                device: device.clone(),
                fs_type: fs_type.clone(),
                total_bytes: total,
                used_bytes: used,
                used_pct: pct,
                is_virtual: is_virt,
                parent_disk: (!is_virt).then(|| parent_name.clone()),
            };
            disks.push(mu.clone());

            if !is_virt {
                let rotational = match d.kind() {
                    DiskKind::SSD => Some(false),
                    DiskKind::HDD => Some(true),
                    _ => None,
                };
                let entry = phys_map.entry(parent_name.clone()).or_insert_with(|| PhysicalDisk {
                    name: parent_name.clone(),
                    model: (!device.is_empty()).then(|| device.clone()),
                    transport: if parent_name.starts_with("nvme") {
                        Some("nvme".into())
                    } else if rotational == Some(false) {
                        Some("ssd".into())
                    } else if rotational == Some(true) {
                        Some("hdd".into())
                    } else {
                        None
                    },
                    rotational,
                    size_bytes: 0,
                    temp_c: None,
                    serial: None,
                    mounts: Vec::new(),
                });
                entry.size_bytes = entry.size_bytes.saturating_add(total);
                entry.mounts.push(mu);
            }
        }
        disks.sort_by(|a, b| a.is_virtual.cmp(&b.is_virtual).then_with(|| a.mount.cmp(&b.mount)));
        let mut physical_disks: Vec<PhysicalDisk> = phys_map.into_values().collect();
        physical_disks.sort_by(|a, b| a.name.cmp(&b.name));

        // Disk I/O + Process dt
        let proc_dt = now
            .saturating_duration_since(self.last_proc_io_at)
            .as_secs_f64();
        let disk_io = if self.disk_io.linux_available() {
            self.last_proc_io_at = now;
            self.disk_io.collect_linux()
        } else {
            self.collect_fallback_disk_io(now)
        };

        // Top htop-style processes
        let core_div = (cores.max(1)) as f32;
        let user_lookup: HashMap<_, _> = self
            .users
            .list()
            .iter()
            .map(|u| (u.id(), u.name().to_string()))
            .collect();
        let mut processes: Vec<ProcessItem> = self
            .sys
            .processes()
            .iter()
            .map(|(pid, p)| {
                let rss = p.memory();
                let cpu_norm = ((p.cpu_usage() / core_div) * 10.0).round() / 10.0;
                let mem_pct = if total_bytes > 0 {
                    (((rss as f64 / total_bytes as f64) * 1000.0).round() / 10.0) as f32
                } else {
                    0.0
                };
                let user = p
                    .user_id()
                    .and_then(|uid| user_lookup.get(uid).cloned())
                    .unwrap_or_else(|| "system".into());
                let du = p.disk_usage();
                let (rb, wb) = if proc_dt > 0.1 {
                    (
                        Some((du.read_bytes as f64 / proc_dt) as u64),
                        Some((du.written_bytes as f64 / proc_dt) as u64),
                    )
                } else {
                    (None, None)
                };
                let cmd_str = p
                    .cmd()
                    .iter()
                    .map(|s| s.to_string_lossy())
                    .collect::<Vec<_>>()
                    .join(" ");
                let name = p.name().to_string_lossy().to_string();
                ProcessItem {
                    pid: pid.as_u32(),
                    // Protected Windows processes may report an unknown start time (0).
                    elapsed_s: (p.start_time() != 0).then(|| p.run_time()),
                    user,
                    cmd: if cmd_str.is_empty() {
                        name.clone()
                    } else {
                        cmd_str.chars().take(160).collect()
                    },
                    name,
                    cpu_pct: cpu_norm.clamp(0.0, 100.0),
                    mem_pct,
                    rss_bytes: rss,
                    state: format!("{:?}", p.status()),
                    disk_read_b_s: rb,
                    disk_write_b_s: wb,
                }
            })
            .collect();
        // GPU workloads can fall outside the top 40, especially when idle.
        let pid_info = processes
            .iter()
            .map(|p| (p.pid, (p.name.clone(), p.elapsed_s)))
            .collect();
        // Keep top 40 covering both CPU hogs and memory/IO hogs
        processes.sort_by(|a, b| {
            let score_a = a.cpu_pct * 3.0 + a.mem_pct * 2.0;
            let score_b = b.cpu_pct * 3.0 + b.mem_pct * 2.0;
            score_b
                .partial_cmp(&score_a)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        processes.truncate(40);

        // Network interfaces with IPv4/IPv6/MAC/MTU
        let net_dt = now
            .saturating_duration_since(self.last_net_at)
            .as_secs_f64()
            .max(0.1);
        self.last_net_at = now;
        let mut ifaces = Vec::new();
        let mut rx_total = 0.0_f64;
        let mut tx_total = 0.0_f64;
        let mut primary_ip = None;

        for (name, data) in &self.networks {
            let lower = name.to_ascii_lowercase();
            if lower == "lo" || lower.starts_with("loopback") {
                continue;
            }
            let rx_mb = data.received() as f64 / 1_048_576.0 / net_dt;
            let tx_mb = data.transmitted() as f64 / 1_048_576.0 / net_dt;
            let is_virt_iface = lower.starts_with("veth")
                || lower.starts_with("docker")
                || lower.starts_with("br-")
                || lower.contains("vethernet");
            if !is_virt_iface {
                rx_total += rx_mb;
                tx_total += tx_mb;
            }

            let mut ipv4 = Vec::new();
            let mut ipv6 = Vec::new();
            for net in data.ip_networks() {
                match net.addr {
                    IpAddr::V4(v4) => {
                        let s = v4.to_string();
                        if !v4.is_loopback() && !v4.is_link_local() && primary_ip.is_none() && !is_virt_iface {
                            primary_ip = Some(s.clone());
                        }
                        ipv4.push(format!("{s}/{}", net.prefix));
                    }
                    IpAddr::V6(v6) => {
                        if !v6.is_loopback() {
                            ipv6.push(format!("{v6}/{}", net.prefix));
                        }
                    }
                }
            }

            let kind = classify_iface_kind(&lower);
            let mac = {
                let m = data.mac_address().to_string();
                (!m.is_empty() && m != "00:00:00:00:00:00").then_some(m)
            };
            let state = if !ipv4.is_empty() || data.total_received() > 0 || data.total_transmitted() > 0 {
                "up".to_string()
            } else {
                "down".to_string()
            };

            ifaces.push(NetIface {
                name: name.clone(),
                kind,
                state,
                ipv4,
                ipv6,
                mac,
                mtu: (data.mtu() > 0).then(|| data.mtu() as u32),
                speed_mbps: None,
                rx_mb_s: round3(rx_mb),
                tx_mb_s: round3(tx_mb),
                total_rx_bytes: data.total_received(),
                total_tx_bytes: data.total_transmitted(),
            });
        }
        ifaces.sort_by(|a, b| {
            let a_up = a.state == "up" && !a.ipv4.is_empty();
            let b_up = b.state == "up" && !b.ipv4.is_empty();
            b_up.cmp(&a_up).then_with(|| {
                (b.rx_mb_s + b.tx_mb_s)
                    .partial_cmp(&(a.rx_mb_s + a.tx_mb_s))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        });
        let primary_iface = ifaces.first().map(|i| i.name.clone());
        if primary_ip.is_none() {
            primary_ip = ifaces
                .iter()
                .find_map(|i| i.ipv4.first().map(|s| s.split('/').next().unwrap_or(s).to_string()));
        }

        let network = NetworkSnapshot {
            rx_mb_s: round3(rx_total),
            tx_mb_s: round3(tx_total),
            primary_iface,
            primary_ip,
            gateway: None,
            dns: Vec::new(),
            ifaces,
            listening_ports: Vec::new(),
        };

        SystemPart {
            hostname,
            os_name,
            os_family,
            arch,
            kernel: self.kernel.clone(),
            machine_model: self.machine_model.clone(),
            uptime_s,
            cpu,
            memory,
            processes,
            disks,
            physical_disks,
            disk_io,
            network,
            pid_info,
        }
    }

    fn collect_fallback_disk_io(&mut self, now: Instant) -> DiskIoSnapshot {
        let dt = now
            .saturating_duration_since(self.last_proc_io_at)
            .as_secs_f64();
        self.last_proc_io_at = now;
        if !self.proc_io_warmed || dt <= 0.05 {
            self.proc_io_warmed = true;
            return DiskIoSnapshot {
                available: false,
                warming_up: true,
                ..Default::default()
            };
        }
        let mut read_b = 0_u64;
        let mut write_b = 0_u64;
        for p in self.sys.processes().values() {
            let du = p.disk_usage();
            read_b = read_b.saturating_add(du.read_bytes);
            write_b = write_b.saturating_add(du.written_bytes);
        }
        let read_mb = round3(read_b as f64 / 1_048_576.0 / dt);
        let write_mb = round3(write_b as f64 / 1_048_576.0 / dt);
        DiskIoSnapshot {
            available: true,
            warming_up: false,
            sample_interval_s: Some(((dt * 100.0).round() / 100.0) as f32),
            total_read_mb_s: read_mb,
            total_write_mb_s: write_mb,
            total_read_iops: 0.0,
            total_write_iops: 0.0,
            devices: vec![DiskIoDevice {
                device: "host-io".to_string(),
                physical: true,
                read_mb_s: read_mb,
                write_mb_s: write_mb,
                read_iops: None,
                write_iops: None,
                util_pct: None,
                read_lat_ms: None,
                write_lat_ms: None,
            }],
        }
    }

    fn read_cpu_temp(&self) -> Option<f32> {
        for comp in &self.components {
            let Some(t) = comp.temperature() else { continue };
            if t <= 0.0 || t >= 150.0 {
                continue;
            }
            let lbl = comp.label().to_ascii_lowercase();
            if lbl.contains("tctl")
                || lbl.contains("tdie")
                || lbl.contains("package")
                || lbl.contains("cpu")
                || lbl.contains("core 0")
            {
                return Some((t * 10.0).round() / 10.0);
            }
        }
        #[cfg(target_os = "linux")]
        if let Some(temp) = linux_cpu_thermal_zone() {
            return Some(temp);
        }
        None
    }
}

#[cfg(target_os = "linux")]
fn linux_cpu_thermal_zone() -> Option<f32> {
    let zone = std::path::Path::new("/sys/class/thermal/thermal_zone0");
    let kind = std::fs::read_to_string(zone.join("type")).ok()?;
    if !matches!(kind.trim(), "cpu-thermal" | "cpu_thermal" | "soc-thermal") {
        return None;
    }
    let raw = std::fs::read_to_string(zone.join("temp")).ok()?;
    let temp = raw.trim().parse::<f32>().ok()? / 1000.0;
    (temp > 0.0 && temp < 150.0).then_some(temp)
}

fn derive_parent_disk(device: &str, mount: &str) -> String {
    let trimmed = device.trim_start_matches("/dev/");
    if trimmed.is_empty() {
        return mount.to_string();
    }
    if let Some((disk, partition)) = trimmed.rsplit_once('p') {
        if (disk.starts_with("nvme") || disk.starts_with("mmcblk"))
            && !partition.is_empty()
            && partition.bytes().all(|b| b.is_ascii_digit())
        {
            return disk.to_string();
        }
    }
    if (trimmed.starts_with("sd") || trimmed.starts_with("vd") || trimmed.starts_with("hd"))
        && trimmed.chars().last().map(|c| c.is_ascii_digit()).unwrap_or(false)
    {
        return trimmed.trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
    }
    trimmed.to_string()
}

#[test]
fn groups_emmc_mounts_on_the_same_device() {
    assert_eq!(derive_parent_disk("/dev/mmcblk2p1", "/boot"), "mmcblk2");
    assert_eq!(derive_parent_disk("/dev/mmcblk2p2", "/"), "mmcblk2");
    assert_eq!(derive_parent_disk("nvme0n1p3", "/"), "nvme0n1");
    assert_eq!(derive_parent_disk("sda1", "/"), "sda");
}

fn classify_iface_kind(lower: &str) -> String {
    if lower.contains("wi-fi") || lower.contains("wlan") || lower.starts_with("wl") {
        "wifi".into()
    } else if lower.contains("tailscale") || lower.contains("easytier") || lower.starts_with("wg") || lower.starts_with("tun") {
        "vpn".into()
    } else if lower.starts_with("docker") || lower.starts_with("br-") || lower.starts_with("veth") || lower.contains("vethernet") {
        "virtual".into()
    } else if lower.starts_with("eth") || lower.starts_with("en") || lower.contains("ethernet") || lower.contains("以太网") {
        "ethernet".into()
    } else {
        "other".into()
    }
}

fn read_machine_model() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        for p in [
            "/sys/devices/virtual/dmi/id/product_name",
            "/sys/devices/virtual/dmi/id/board_name",
            "/proc/device-tree/model",
        ] {
            if let Ok(s) = std::fs::read_to_string(p) {
                let clean = s.trim().trim_matches('\0').to_string();
                if !clean.is_empty() && !clean.eq_ignore_ascii_case("To be filled by O.E.M.") {
                    return Some(clean);
                }
            }
        }
    }
    None
}

fn detect_os_family() -> String {
    if cfg!(target_os = "windows") {
        return "windows".to_string();
    }
    if cfg!(target_os = "macos") {
        return "macos".to_string();
    }
    if let Ok(os_release) = std::fs::read_to_string("/etc/os-release") {
        let lower = os_release.to_ascii_lowercase();
        if lower.contains("openwrt") || lower.contains("immortalwrt") {
            return "openwrt".to_string();
        }
    }
    "linux".to_string()
}

fn round3(v: f64) -> f32 {
    ((v * 1000.0).round() / 1000.0) as f32
}
