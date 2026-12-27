//! Lock-friendly in-memory Ring Buffer for hot telemetry reads (zero disk I/O for live UI & SSE).

use lumen_core::{
    CollectionIssue, DiskIoPoint, GpuPoint, GpuProcPoint, HostMode, HostRecord, HostSnapshot,
    HostSummary, MetricPoint,
};
use std::collections::{HashMap, VecDeque};
use std::sync::RwLock;
use crate::storage::temperatures::Point as TemperaturePoint;

const MAX_RING_POINTS: usize = 900; // 30 minutes at 2s cadence
const MAX_SUB_POINTS: usize = 3600; // per-device / per-gpu ring capacity
const ONLINE_WINDOW_MS: i64 = 30_000;

struct HostRing {
    mode: HostMode,
    display_name: String,
    latest: Option<HostSnapshot>,
    // A successful SSH check proves reachability, but isn't a new metric sample.
    ssh_contact_only: Option<(i64, CollectionIssue)>,
    points: VecDeque<MetricPoint>,
    disk_points: VecDeque<DiskIoPoint>,
    gpu_points: VecDeque<GpuPoint>,
    gpu_proc_points: VecDeque<GpuProcPoint>,
    temperatures: VecDeque<TemperaturePoint>,
}

impl HostRing {
    fn new(name: String, mode: HostMode) -> Self {
        Self {
            mode,
            display_name: name,
            latest: None,
            ssh_contact_only: None,
            points: VecDeque::with_capacity(MAX_RING_POINTS),
            disk_points: VecDeque::with_capacity(MAX_SUB_POINTS),
            gpu_points: VecDeque::with_capacity(MAX_SUB_POINTS),
            gpu_proc_points: VecDeque::with_capacity(MAX_SUB_POINTS),
            temperatures: VecDeque::new(),
        }
    }
}

pub struct RingStore {
    hosts: RwLock<HashMap<String, HostRing>>,
}

impl RingStore {
    pub fn new() -> Self {
        let mut map = HashMap::new();
        map.insert(
            "local".to_string(),
            HostRing::new("Local".to_string(), HostMode::Local),
        );
        Self {
            hosts: RwLock::new(map),
        }
    }

    pub fn ensure_host(&self, rec: &HostRecord) {
        let mut map = self.hosts.write().expect("ring write lock");
        map.entry(rec.id.clone())
            .and_modify(|h| {
                h.display_name = rec.name.clone();
                h.mode = rec.mode;
            })
            .or_insert_with(|| HostRing::new(rec.name.clone(), rec.mode));
    }

    pub fn remove_host(&self, id: &str) {
        if id == "local" {
            return;
        }
        let mut map = self.hosts.write().expect("ring write lock");
        map.remove(id);
    }

    pub(crate) fn record_temperatures(&self, snap: &mut HostSnapshot) -> Vec<TemperaturePoint> {
        let mut map = self.hosts.write().expect("ring write lock");
        let ring = map.get_mut(&snap.host_id);
        let previous = ring.as_ref().filter(|r| r.ssh_contact_only.is_none())
            .and_then(|r| r.latest.as_ref());
        let points = crate::storage::temperatures::sample(snap, previous);
        if let Some(ring) = ring {
            ring.temperatures.extend(points.iter().cloned());
            while ring.temperatures.len() > MAX_SUB_POINTS {
                ring.temperatures.pop_front();
            }
        }
        points
    }

    pub(crate) fn temperatures(&self, id: &str) -> Vec<TemperaturePoint> {
        self.hosts.read().expect("ring read lock").get(id)
            .map(|r| r.temperatures.iter().cloned().collect()).unwrap_or_default()
    }

    pub fn push_snapshot(&self, snap: HostSnapshot, mode: HostMode) {
        let pt = snap.to_metric_point();
        let disk_pts = snap.to_disk_io_points();
        let gpu_pts = snap.to_gpu_points();
        let gpu_proc_pts = snap.to_gpu_proc_points();

        let mut map = self.hosts.write().expect("ring write lock");
        let entry = map
            .entry(snap.host_id.clone())
            .or_insert_with(|| HostRing::new(snap.hostname.clone(), mode));

        if entry.points.len() >= MAX_RING_POINTS {
            entry.points.pop_front();
        }
        entry.points.push_back(pt);

        for dp in disk_pts {
            if entry.disk_points.len() >= MAX_SUB_POINTS {
                entry.disk_points.pop_front();
            }
            entry.disk_points.push_back(dp);
        }
        for gp in gpu_pts {
            if entry.gpu_points.len() >= MAX_SUB_POINTS {
                entry.gpu_points.pop_front();
            }
            entry.gpu_points.push_back(gp);
        }
        for gpp in gpu_proc_pts {
            if entry.gpu_proc_points.len() >= MAX_SUB_POINTS {
                entry.gpu_proc_points.pop_front();
            }
            entry.gpu_proc_points.push_back(gpp);
        }

        entry.ssh_contact_only = None;
        entry.latest = Some(snap);
    }

    pub fn record_ssh_contact(&self, host_id: &str, now_ms: i64, issue: CollectionIssue) {
        let mut map = self.hosts.write().expect("ring write lock");
        if let Some(ring) = map.get_mut(host_id).filter(|h| h.mode == HostMode::Ssh) {
            ring.ssh_contact_only = Some((now_ms, issue));
        }
    }

    pub fn latest(&self, host_id: &str) -> Option<HostSnapshot> {
        let map = self.hosts.read().expect("ring read lock");
        map.get(host_id).and_then(|h| h.latest.clone())
    }

    pub fn fleet_summaries(&self, now_ms: i64) -> Vec<HostSummary> {
        let map = self.hosts.read().expect("ring read lock");
        let mut out = Vec::with_capacity(map.len());
        for (id, ring) in map.iter() {
            if let (Some(snap), None) = (&ring.latest, ring.ssh_contact_only) {
                let online =
                    ring.mode == HostMode::Local || (now_ms - snap.at_ms) <= ONLINE_WINDOW_MS;
                out.push(snap.to_summary(&ring.display_name, ring.mode, online));
            } else {
                let last_seen_ms = ring.ssh_contact_only.map_or(0, |(at, _)| at);
                out.push(HostSummary {
                    id: id.clone(),
                    name: ring.display_name.clone(),
                    mode: ring.mode,
                    online: last_seen_ms > 0 && now_ms - last_seen_ms <= ONLINE_WINDOW_MS,
                    os_family: ring
                        .latest
                        .as_ref()
                        .map_or_else(|| "unknown".into(), |s| s.os_family.clone()),
                    os_name: ring
                        .latest
                        .as_ref()
                        .map_or_else(|| "Waiting for first sample".into(), |s| s.os_name.clone()),
                    last_seen_ms,
                    collection_issues: ring
                        .ssh_contact_only
                        .map(|(_, issue)| issue)
                        .into_iter()
                        .collect(),
                    cpu_pct: None,
                    mem_pct: None,
                    gpu_count: 0,
                    gpu_fallback_kind: None,
                    gpu_util_max: None,
                    vram_used_mb: None,
                    vram_total_mb: None,
                    disk_read_mb_s: None,
                    disk_write_mb_s: None,
                    containers_running: 0,
                    containers_total: 0,
                    capabilities: Default::default(),
                });
            }
        }
        out.sort_by(|a, b| {
            let a_loc = a.id == "local";
            let b_loc = b.id == "local";
            b_loc.cmp(&a_loc).then_with(|| a.name.cmp(&b.name))
        });
        out
    }

    pub fn hot_points_since(
        &self,
        host_id: &str,
        since_ts: i64,
    ) -> (
        Vec<MetricPoint>,
        Vec<DiskIoPoint>,
        Vec<GpuPoint>,
        Vec<GpuProcPoint>,
    ) {
        let map = self.hosts.read().expect("ring read lock");
        let Some(ring) = map.get(host_id) else {
            return (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        };
        let pts = ring
            .points
            .iter()
            .filter(|p| p.ts >= since_ts)
            .cloned()
            .collect();
        let dpts = ring
            .disk_points
            .iter()
            .filter(|p| p.ts >= since_ts)
            .cloned()
            .collect();
        let gpts = ring
            .gpu_points
            .iter()
            .filter(|p| p.ts >= since_ts)
            .cloned()
            .collect();
        let gppts = ring
            .gpu_proc_points
            .iter()
            .filter(|p| p.ts >= since_ts)
            .cloned()
            .collect();
        (pts, dpts, gpts, gppts)
    }
}
