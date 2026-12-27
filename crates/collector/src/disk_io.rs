//! Per-device Linux `/proc/diskstats` collector with physical-disk filtering,
//! IOPS, utilization, avg op latency, and reboot/counter-wrap protection.

use lumen_core::{DiskIoDevice, DiskIoSnapshot};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Instant;

const SECTOR_BYTES: f64 = 512.0;

#[derive(Debug, Clone, Copy)]
struct RawCounters {
    s_read: u64,
    s_write: u64,
    reads: u64,
    writes: u64,
    ms_read: u64,
    ms_write: u64,
    ms_io: u64,
    at: Instant,
}

pub struct DiskIoCollector {
    diskstats_path: String,
    prev: HashMap<String, RawCounters>,
}

impl DiskIoCollector {
    pub fn new(host_root: Option<&str>) -> Self {
        let path = match host_root {
            Some(root) if !root.is_empty() && Path::new(&format!("{root}/proc/diskstats")).exists() => {
                format!("{root}/proc/diskstats")
            }
            _ => "/proc/diskstats".to_string(),
        };
        Self {
            diskstats_path: path,
            prev: HashMap::new(),
        }
    }

    pub fn linux_available(&self) -> bool {
        Path::new(&self.diskstats_path).exists()
    }

    pub fn collect_linux(&mut self) -> DiskIoSnapshot {
        let Ok(content) = std::fs::read_to_string(&self.diskstats_path) else {
            return DiskIoSnapshot::default();
        };
        self.collect_from_str(&content, Instant::now())
    }

    pub fn collect_from_str(&mut self, content: &str, now: Instant) -> DiskIoSnapshot {
        let mut seen = HashSet::new();
        let mut devices = Vec::new();
        let mut max_dt: f64 = 0.0;

        for line in content.lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 14 {
                continue;
            }
            let dev = parts[2];
            if dev.starts_with("loop") || dev.starts_with("ram") || dev.starts_with("sr")
                || (dev.starts_with("mmcblk") && (dev.contains("boot") || dev.ends_with("rpmb")))
            {
                continue;
            }
            let Ok(reads) = parts[3].parse::<u64>() else { continue };
            let Ok(s_read) = parts[5].parse::<u64>() else { continue };
            let Ok(ms_read) = parts[6].parse::<u64>() else { continue };
            let Ok(writes) = parts[7].parse::<u64>() else { continue };
            let Ok(s_write) = parts[9].parse::<u64>() else { continue };
            let Ok(ms_write) = parts[10].parse::<u64>() else { continue };
            let Ok(ms_io) = parts[12].parse::<u64>() else { continue };

            seen.insert(dev.to_string());
            let cur = RawCounters {
                s_read,
                s_write,
                reads,
                writes,
                ms_read,
                ms_write,
                ms_io,
                at: now,
            };

            if let Some(old) = self.prev.insert(dev.to_string(), cur) {
                let dt = now.saturating_duration_since(old.at).as_secs_f64();
                if dt <= 0.0
                    || s_read < old.s_read
                    || s_write < old.s_write
                    || reads < old.reads
                    || writes < old.writes
                    || ms_read < old.ms_read
                    || ms_write < old.ms_write
                    || ms_io < old.ms_io
                {
                    continue;
                }
                max_dt = max_dt.max(dt);
                let d_sread = (s_read - old.s_read) as f64;
                let d_swrite = (s_write - old.s_write) as f64;
                let d_reads = reads - old.reads;
                let d_writes = writes - old.writes;
                let d_msread = (ms_read - old.ms_read) as f64;
                let d_mswrite = (ms_write - old.ms_write) as f64;
                let d_msio = (ms_io - old.ms_io) as f64;

                let read_mb_s = round3(d_sread * SECTOR_BYTES / 1_048_576.0 / dt);
                let write_mb_s = round3(d_swrite * SECTOR_BYTES / 1_048_576.0 / dt);
                let read_iops = round1(d_reads as f64 / dt);
                let write_iops = round1(d_writes as f64 / dt);
                let util_pct = round1((d_msio / (dt * 10.0)).clamp(0.0, 100.0));
                let read_lat_ms = (d_reads > 0).then(|| round2(d_msread / d_reads as f64));
                let write_lat_ms = (d_writes > 0).then(|| round2(d_mswrite / d_writes as f64));

                devices.push(DiskIoDevice {
                    device: dev.to_string(),
                    physical: is_physical_disk(dev),
                    read_mb_s,
                    write_mb_s,
                    read_iops: Some(read_iops),
                    write_iops: Some(write_iops),
                    util_pct: Some(util_pct),
                    read_lat_ms,
                    write_lat_ms,
                });
            }
        }

        self.prev.retain(|k, _| seen.contains(k));
        devices.sort_by(|a, b| {
            (b.read_mb_s + b.write_mb_s)
                .partial_cmp(&(a.read_mb_s + a.write_mb_s))
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let total_read_mb_s = round3(
            devices
                .iter()
                .filter(|d| d.physical)
                .map(|d| d.read_mb_s as f64)
                .sum(),
        );
        let total_write_mb_s = round3(
            devices
                .iter()
                .filter(|d| d.physical)
                .map(|d| d.write_mb_s as f64)
                .sum(),
        );
        let total_read_iops = round1(
            devices
                .iter()
                .filter(|d| d.physical)
                .filter_map(|d| d.read_iops)
                .map(|v| v as f64)
                .sum(),
        );
        let total_write_iops = round1(
            devices
                .iter()
                .filter(|d| d.physical)
                .filter_map(|d| d.write_iops)
                .map(|v| v as f64)
                .sum(),
        );

        let available = !devices.is_empty();
        DiskIoSnapshot {
            available,
            warming_up: !seen.is_empty() && !available,
            sample_interval_s: (max_dt > 0.0).then(|| round2(max_dt)),
            total_read_mb_s,
            total_write_mb_s,
            total_read_iops,
            total_write_iops,
            devices,
        }
    }
}

pub fn is_physical_disk(dev: &str) -> bool {
    if dev.starts_with("dm-") || dev.starts_with("md") || dev.starts_with("zram") {
        return false;
    }
    if let Some(rest) = dev.strip_prefix("nvme") {
        return !rest.contains('p');
    }
    if let Some(rest) = dev.strip_prefix("mmcblk") {
        return !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    }
    if dev.starts_with("sd")
        || dev.starts_with("vd")
        || dev.starts_with("hd")
        || dev.starts_with("xvd")
    {
        return dev
            .chars()
            .last()
            .map(|c| c.is_ascii_alphabetic())
            .unwrap_or(false);
    }
    true
}

fn round1(v: f64) -> f32 {
    ((v * 10.0).round() / 10.0) as f32
}
fn round2(v: f64) -> f32 {
    ((v * 100.0).round() / 100.0) as f32
}
fn round3(v: f64) -> f32 {
    ((v * 1000.0).round() / 1000.0) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn computes_rates_iops_and_excludes_partitions_from_totals() {
        let mut c = DiskIoCollector::new(None);
        let t0 = Instant::now();
        let s0 = "   8       0 sda 0 0 0 0 0 0 0 0 0 0 0\n   8       1 sda1 0 0 0 0 0 0 0 0 0 0 0\n";
        let first = c.collect_from_str(s0, t0);
        assert!(first.warming_up);
        assert!(!first.available);

        let s1 = "   8       0 sda 10 0 2048 20 5 0 1024 15 0 250 35\n   8       1 sda1 10 0 2048 20 5 0 1024 15 0 250 35\n";
        let second = c.collect_from_str(s1, t0 + Duration::from_secs(1));
        assert!(second.available);
        assert_eq!(second.total_read_mb_s, 1.0);
        assert_eq!(second.total_write_mb_s, 0.5);
        assert_eq!(second.total_read_iops, 10.0);
        assert_eq!(second.total_write_iops, 5.0);
        let sda = second.devices.iter().find(|d| d.device == "sda").unwrap();
        assert!(sda.physical);
        assert_eq!(sda.util_pct, Some(25.0));
        assert_eq!(sda.read_lat_ms, Some(2.0));
        assert_eq!(sda.write_lat_ms, Some(3.0));
    }

    #[test]
    fn physical_disk_matcher() {
        assert!(is_physical_disk("sda"));
        assert!(!is_physical_disk("sda1"));
        assert!(is_physical_disk("nvme0n1"));
        assert!(!is_physical_disk("nvme0n1p2"));
        assert!(is_physical_disk("mmcblk2"));
        assert!(!is_physical_disk("mmcblk2p2"));
        assert!(!is_physical_disk("mmcblk2boot0"));
        assert!(!is_physical_disk("mmcblk2boot1"));
        assert!(!is_physical_disk("dm-0"));
        assert!(!is_physical_disk("md0"));
    }
}
