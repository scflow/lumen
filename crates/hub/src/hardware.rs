//! Snapshot differences only. Poll time, failed reads and unconfirmed faults
//! live in memory. The baseline and its changes commit in a single transaction.
use crate::diagnostics::{Observation, failed};
use crate::storage::Storage;
use anyhow::Result;
use chrono::Utc;
use lumen_core::{
    CollectionSource, GpuFallbackKind, HardwareDevice, HardwareKind, HostSnapshot, is_virtual_display,
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

type Fields = BTreeMap<String, String>;

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
struct Baseline {
    since_ms: i64,
    changed_ms: i64,
    system: Fields,
    // Preserve the working configuration when the default NVML stops working.
    good_system: Option<Fields>,
    good_ms: Option<i64>,
    groups: BTreeMap<HardwareKind, BTreeMap<String, Device>>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Device {
    name: String,
    fields: Fields,
    issue: Option<Fault>,
    good: Option<Fields>,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Fault {
    Missing,
    Unbound,
    LinkDown,
    LinkSlower,
    DeviceError,
}

impl Fault {
    fn message(self) -> &'static str {
        match self {
            Self::Missing => "连续两次未在设备清单中找到，请核对设备连接或更换记录",
            Self::Unbound => "原有驱动不再绑定到设备，请检查内核模块",
            Self::LinkDown => "原有网络链路已断开，请检查端口和连接",
            Self::LinkSlower => "链路协商速率下降，请检查网线和交换机端口",
            Self::DeviceError => "设备报告异常状态，请检查驱动与系统日志",
        }
    }
}

#[derive(Default)]
struct Host {
    saved: Baseline,
    checked_ms: Option<i64>,
    scan_ms: Option<i64>,
    good_ms: Option<i64>,
    complete: Vec<HardwareKind>,
    pending: BTreeMap<(HardwareKind, String), Fault>,
}

#[derive(Default)]
pub(crate) struct Monitor(HashMap<String, Host>);

fn extend(fields: &mut Fields, values: &Fields) {
    for (k, v) in values {
        if !v.trim().is_empty() && k.len() <= 48 && v.len() <= 1024 {
            fields.insert(k.clone(), v.clone());
        }
    }
}

fn system(s: &HostSnapshot, previous: &Fields) -> Fields {
    let mut fields = previous.clone();
    if let Some(scan) = &s.hardware {
        extend(&mut fields, &scan.system);
    }
    let mut add = |k: &str, value: Option<&str>| {
        if let Some(v) = value.filter(|v| !v.is_empty()) {
            fields.insert(k.to_string(), v.to_string());
        }
    };
    add("kernel", s.kernel.as_deref());
    add("boot_id", s.boot_id.as_deref());
    add("arch", Some(&s.arch));
    if let Some(f) = &s.gpu_fallback {
        add("nvidia_driver", f.kernel_version.as_deref());
        add("default_nvml", f.library_version.as_deref());
        add(
            "telemetry",
            Some(match f.kind {
                GpuFallbackKind::MatchedNvml => "matched_nvml",
                GpuFallbackKind::DriverMismatch => "driver_mismatch",
                GpuFallbackKind::NvmlUnavailable => "nvml_unavailable",
            }),
        );
    } else if !failed(s, CollectionSource::Gpu) && !s.gpus.is_empty() {
        add("telemetry", Some("native"));
        let version = s.gpus[0].driver_version.as_deref();
        add("nvidia_driver", version);
        // Don't carry the version of a previously failed library into recovery.
        if previous.get("telemetry").is_some_and(|m| m != "native")
            && !s
                .hardware
                .as_ref()
                .is_some_and(|scan| scan.system.contains_key("default_nvml"))
        {
            fields.remove("default_nvml");
        }
    }
    if !failed(s, CollectionSource::Gpu) && s.gpus.iter().all(|g| !g.uuid.is_empty()) {
        let mut uuids: Vec<_> = s.gpus.iter().map(|g| g.uuid.as_str()).collect();
        uuids.sort_unstable();
        if uuids.is_empty() {
            fields.remove("gpu_uuids");
            if s.gpu_fallback.is_none() {
                fields.remove("telemetry");
                fields.remove("nvidia_driver");
            }
        } else {
            fields.insert("gpu_uuids".into(), uuids.join(", "));
        }
    }
    fields
}

fn problem(old: &Device, now: &Fields, kind: HardwareKind) -> Option<Fault> {
    let reference = old.good.as_ref().unwrap_or(&old.fields);
    let state = now.get("state").map(String::as_str);
    if matches!(
        state,
        Some("offline" | "dead" | "faulty" | "error" | "degraded")
    ) {
        return Some(Fault::DeviceError);
    }
    if now.get("driver").is_some_and(|d| d == "unbound")
        && reference.get("driver").is_some_and(|d| d != "unbound")
    {
        return Some(Fault::Unbound);
    }
    if kind == HardwareKind::Network && reference.get("state").is_some_and(|v| v == "up") {
        if state == Some("down") {
            return Some(Fault::LinkDown);
        }
        let speed = |m: &Fields| m.get("speed_mbps")?.parse::<u64>().ok();
        if let (Some(a), Some(b)) = (speed(reference), speed(now)) {
            if b > 0 && b < a {
                return Some(Fault::LinkSlower);
            }
        }
    }
    None
}

fn change(
    at_ms: i64,
    group: Option<HardwareKind>,
    name: &str,
    action: &str,
    old: &Fields,
    new: &Fields,
) -> Value {
    let before: Fields = old
        .iter()
        .filter(|(k, v)| new.get(*k) != Some(v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let after: Fields = new
        .iter()
        .filter(|(k, v)| old.get(*k) != Some(v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    json!({"at_ms":at_ms,"group":group,"name":name,"action":action,"before":before,"after":after})
}

impl Host {
    fn group(
        &mut self,
        kind: HardwareKind,
        input: &[HardwareDevice],
        next: &mut Baseline,
        log: &mut Vec<Value>,
        alerts: &mut Vec<Observation>,
        now: i64,
    ) {
        let mut ids = HashSet::new();
        if input.len() > 512
            || input.iter().any(|d| {
                d.id.is_empty()
                    || d.name.is_empty()
                    || d.name.len() > 512
                    || d.id.len() > 512
                    || d.fields.len() > 32
                    || !ids.insert(d.id.as_str())
            })
        {
            return;
        }
        self.complete.push(kind);
        let initial = !next.groups.contains_key(&kind);
        let devices = next.groups.entry(kind).or_default();
        for item in input {
            if !devices.contains_key(&item.id) {
                let mut fields = Fields::new();
                extend(&mut fields, &item.fields);
                let name = fields.get("model").unwrap_or(&item.name).clone();
                if !initial {
                    let mut entry =
                        change(now, Some(kind), &name, "added", &Fields::new(), &fields);
                    entry["device_id"] = json!(item.id);
                    log.push(entry);
                }
                devices.insert(
                    item.id.clone(),
                    Device {
                        name,
                        fields,
                        issue: None,
                        good: None,
                    },
                );
            }
        }
        let readings: HashMap<_, _> = input.iter().map(|d| (&d.id, d)).collect();
        for (id, row) in devices {
            let mut fields = row.fields.clone();
            let mut name = row.name.clone();
            let issue = if let Some(d) = readings.get(id) {
                extend(&mut fields, &d.fields);
                name = fields.get("model").unwrap_or(&d.name).clone();
                problem(row, &fields, kind)
            } else {
                Some(Fault::Missing)
            };
            let key = (kind, id.clone());
            // Only two distinct complete inventories can establish a fault.
            if issue != row.issue {
                if let Some(reason) = issue {
                    if self.pending.insert(key.clone(), reason) != Some(reason) {
                        continue;
                    }
                    // Existing NVIDIA UUID monitoring already covers missing cards.
                    if !(reason == Fault::Missing
                        && kind == HardwareKind::Gpu
                        && fields.contains_key("uuid"))
                    {
                        alerts.push(Observation {
                            metric: "hardware_fault",
                            subject: name.clone(),
                            message: reason.message().to_string(),
                            ts: now / 1000,
                        });
                    }
                }
            }
            self.pending.remove(&key);
            if row.issue == issue && fields == row.fields && name == row.name {
                continue;
            }
            let action = match (row.issue, issue) {
                (a, b) if a == b => "changed",
                (_, None) => "recovered",
                _ => "fault",
            };
            let mut entry = change(now, Some(kind), &name, action, &row.fields, &fields);
            if name != row.name && fields.get("model") == row.fields.get("model") {
                entry["before"]["name"] = json!(row.name);
                entry["after"]["name"] = json!(name);
            }
            entry["issue"] = json!(issue);
            entry["device_id"] = json!(id);
            log.push(entry);
            if issue.is_none() {
                row.good = None;
            } else if row.issue.is_none() {
                row.good = Some(row.fields.clone());
            }
            row.issue = issue;
            row.fields = fields;
            row.name = name;
        }
    }
}

impl Monitor {
    pub fn load(db: &Connection) -> Result<Self> {
        let mut hosts = HashMap::new();
        let mut stmt = db.prepare("SELECT host_id, data FROM hardware_state")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (id, data) = row?;
            let Ok(mut saved) = serde_json::from_str::<Baseline>(&data) else {
                tracing::warn!(host = %id, "Ignoring unreadable hardware baseline");
                continue;
            };
            // Drop previous versions' virtual outputs before comparing inventories.
            // Otherwise the second clean scan would report a missing GPU.
            if let Some(gpus) = saved.groups.get_mut(&HardwareKind::Gpu) {
                gpus.retain(|id, _| !is_virtual_display(id));
            }
            hosts.insert(
                id,
                Host {
                    saved,
                    ..Host::default()
                },
            );
        }
        Ok(Self(hosts))
    }

    pub fn forget(&mut self, host: &str) {
        self.0.remove(host);
    }

    pub fn observe(&mut self, storage: &Storage, s: &HostSnapshot) -> Result<Vec<Observation>> {
        let host = self.0.entry(s.host_id.clone()).or_default();
        let now = Utc::now().timestamp_millis();
        let fields = system(s, &host.saved.system);
        host.checked_ms = Some(now);
        let good = fields.get("telemetry").is_some_and(|mode| mode == "native")
            && !failed(s, CollectionSource::Gpu);
        if good {
            host.good_ms = Some(now);
        }
        if s.hardware.is_none() && fields == host.saved.system && host.saved.since_ms != 0 {
            return Ok(vec![]);
        }
        let mut next = host.saved.clone();
        let mut log = Vec::new();
        let mut alerts = Vec::new();
        if next.since_ms == 0 {
            next.since_ms = now;
        } else if next.system.iter().any(|(k, v)| fields.get(k) != Some(v))
            || (fields.contains_key("telemetry") && !next.system.contains_key("telemetry"))
        {
            // The first detailed scan can arrive after the live sample. Filling
            // in previously unknown library paths is part of the baseline.
            log.push(change(now, None, "", "changed", &next.system, &fields));
        }
        next.system = fields;
        if let Some(scan) = &s.hardware {
            host.scan_ms = Some(now);
            host.complete.clear();
            for (&kind, items) in &scan.groups {
                // PCI inventory does not include SoC GPUs. Use only stable fields:
                // clock and power state transitions must not write hardware history.
                if kind == HardwareKind::Gpu
                    && failed(s, CollectionSource::Temperature)
                    && host
                        .saved
                        .groups
                        .get(&kind)
                        .is_some_and(|group| group.keys().any(|id| id.starts_with("platform:")))
                {
                    continue;
                }
                let mut combined;
                // PCI devices already have a full inventory with model and firmware.
                let mut platform = s.platform_gpus.iter()
                    .filter(|g| g.bus == lumen_core::GpuBus::Platform)
                    .peekable();
                let devices = if kind == HardwareKind::Gpu && platform.peek().is_some() {
                    combined = items.clone();
                    combined.extend(platform.map(|g| HardwareDevice {
                        id: format!("platform:{}", g.id),
                        name: g.name.clone(),
                        fields: Fields::from([
                            ("node".into(), g.id.clone()),
                            ("vendor".into(), g.vendor.clone()),
                            (
                                "driver".into(),
                                g.driver.clone().unwrap_or_else(|| "unbound".into()),
                            ),
                        ]),
                    }));
                    &combined
                } else {
                    items
                };
                host.group(kind, devices, &mut next, &mut log, &mut alerts, now);
            }
            host.pending.retain(|(k, _), _| host.complete.contains(k));
        }
        // Compare before setting timestamps. Unchanged scans do no SQL at all.
        if next == host.saved {
            return Ok(vec![]);
        }
        next.changed_ms = now;
        if good {
            next.good_system = Some(next.system.clone());
        }
        next.good_ms = host.good_ms.or(next.good_ms);
        let mut db = storage.meta.lock().unwrap();
        let tx = db.transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO hardware_state(host_id,data) VALUES(?,?)",
            params![s.host_id, serde_json::to_string(&next)?],
        )?;
        for event in &log {
            tx.execute(
                "INSERT INTO hardware_changes(host_id,data) VALUES(?,?)",
                params![s.host_id, event.to_string()],
            )?;
        }
        if !log.is_empty() {
            tx.execute("DELETE FROM hardware_changes WHERE host_id=?1 AND id IN
                       (SELECT id FROM hardware_changes WHERE host_id=?1 ORDER BY id DESC LIMIT -1 OFFSET 200)",
                       [&s.host_id])?;
        }
        tx.commit()?;
        host.saved = next;
        Ok(alerts)
    }

    pub fn report(&self, storage: &Storage, id: &str) -> Result<Value> {
        let Some(h) = self.0.get(id) else {
            return Ok(Value::Null);
        };
        let db = storage.meta.lock().unwrap();
        let mut stmt = db.prepare(
            "SELECT data FROM hardware_changes WHERE host_id=? ORDER BY id DESC LIMIT 200",
        )?;
        let mut history = Vec::<Value>::new();
        for row in stmt.query_map([id], |r| r.get::<_, String>(0))? {
            if let Ok(change) = serde_json::from_str::<Value>(&row?) {
                if change["group"] == "gpu"
                    && change["device_id"].as_str().is_some_and(is_virtual_display)
                {
                    continue;
                }
                history.push(change);
            }
        }
        Ok(
            json!({"baseline":h.saved,"checked_ms":h.checked_ms, "scan_ms":h.scan_ms,
                  "good_ms":h.good_ms.or(h.saved.good_ms), "complete":h.complete, "history":history}),
        )
    }
}
