//! Metric thresholds consume samples. Reachability and probe faults use an independent clock.
use crate::diagnostics::{Changes, KernelBatch, Observation, Observations, failed};
use crate::{AppState, notifications, storage::Storage};
use chrono::Utc;
use lumen_core::{
    AlertEvent, AlertRule, CollectionIssue, CollectionSource, GpuFallbackKind, HostMode, HostSnapshot, HostSummary,
    StreamEvent,
};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tracing::warn;

// Stable IDs preserve user changes across upgrades. Capacity and workload policies
// are deliberately independent from reachability.
pub const PRESETS: &[(&str, &str, f32, u32, &str, bool)] = &[
    ("offline", "主机失联", 1., 60, "crit", true),
    ("first_online", "主机首次上线", 1., 0, "warn", false),
    ("reboot", "主机重启", 1., 0, "warn", true),
    ("collection", "采集异常", 1., 30, "warn", true),
    ("kernel_event", "Linux 内核异常", 1., 0, "crit", false),
    ("hardware_fault", "硬件状态异常", 1., 0, "warn", true),
    ("root_readonly", "根分区转为只读", 1., 0, "crit", true),
    ("gpu_missing", "GPU 不可见", 1., 30, "crit", true),
    ("gpu_driver", "GPU 驱动异常", 1., 0, "warn", true),
    ("docker_exit", "容器异常退出", 1., 0, "warn", true),
    ("docker_restarting", "容器持续重启", 1., 60, "warn", true),
    ("disk_latency", "磁盘读写延迟过高", 100., 60, "warn", false),
    ("mem_pct", "内存使用率过高", 90., 300, "warn", true),
    ("disk_pct", "磁盘空间不足", 90., 600, "warn", true),
    (
        "docker_unhealthy",
        "容器健康检查失败",
        1.,
        120,
        "warn",
        true,
    ),
    ("gpu_thermal", "GPU 持续热降频", 1., 60, "crit", true),
    ("cpu_pct", "CPU 持续高负载", 90., 900, "warn", false),
    ("gpu_temp_c", "GPU 温度过高", 85., 120, "crit", false),
    ("vram_pct", "显存使用率过高", 95., 300, "warn", false),
    ("gpu_util_pct", "GPU 持续高负载", 95., 900, "warn", false),
];

pub fn instantaneous(metric: &str) -> bool {
    matches!(
        metric,
        "reboot" | "first_online" | "docker_exit" | "kernel_event" | "hardware_fault"
    )
}

pub fn binary(metric: &str) -> bool {
    instantaneous(metric)
        || matches!(
            metric,
            "offline"
                | "collection"
                | "docker_unhealthy"
                | "gpu_thermal"
                | "gpu_missing"
                | "gpu_driver"
                | "root_readonly"
                | "docker_restarting"
        )
}
type Key = (String, String, String); // rule, host, resource
#[derive(Default)]
struct State {
    since: Option<Instant>,
    last: Option<Instant>,
    firing: Option<i64>,
    recovering: Option<i64>,
}
pub struct AlertEngine {
    states: Mutex<HashMap<Key, State>>,
    unseen_since: Mutex<HashMap<String, Instant>>,
    observations: Mutex<Observations>,
    storage: Arc<Storage>,
    pub http: reqwest::Client,
}
impl AlertEngine {
    pub fn new(storage: Arc<Storage>) -> anyhow::Result<Self> {
        let mut states = HashMap::new();
        for e in storage.list_alert_events(true)? {
            states.insert(
                (e.rule_id, e.host_id, e.subject),
                State {
                    firing: Some(e.started_at),
                    ..Default::default()
                },
            );
        }
        Ok(Self {
            states: Mutex::new(states),
            unseen_since: Mutex::new(HashMap::new()),
            observations: Mutex::new(Observations::load(&storage)?),
            storage,
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(8))
                .build()?,
        })
    }

    pub(crate) fn switch_profile(
        &self,
        host: &str,
        section: &str,
        custom: bool,
    ) -> anyhow::Result<()> {
        let mut obs = self.observations.lock().unwrap();
        let mut states = self.states.lock().unwrap();
        let mut db = self.storage.meta.lock().unwrap();
        let old = crate::profiles::owner(&db, host, section)?;
        if (old == host) == custom {
            return Ok(());
        }
        let tx = db.transaction()?;
        let mapping = crate::profiles::switch(&tx, host, section, custom)?;
        tx.commit()?;
        drop(db);
        if section == "rules" {
            let keys: Vec<_> = states
                .keys()
                .filter(|(_, h, _)| h == host)
                .cloned()
                .collect();
            for key in keys {
                let state = states.remove(&key).unwrap();
                if let Some(id) = mapping.get(&key.0) {
                    states.insert((id.clone(), key.1, key.2), state);
                }
            }
            obs.sync_kernel_scope(&self.storage, &self.storage.list_alert_rules()?);
        }
        Ok(())
    }

    pub fn clear(&self, rule: Option<&str>, host: Option<&str>) -> anyhow::Result<()> {
        if let Some(id) = host {
            self.unseen_since.lock().unwrap().remove(id);
            self.observations
                .lock()
                .unwrap()
                .forget(&self.storage, id)?;
        } else if rule.is_some() {
            let rules = self.storage.list_alert_rules()?;
            self.observations
                .lock()
                .unwrap()
                .sync_kernel_scope(&self.storage, &rules);
        }
        let mut map = self.states.lock().unwrap();
        let mut conn = self.storage.meta.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
          "DELETE FROM notification_queue WHERE event_id IN
            (SELECT id FROM alert_events WHERE (?1 IS NULL OR rule_id=?1) AND (?2 IS NULL OR host_id=?2))", rusqlite::params![rule,host])?;
        tx.execute(
          "UPDATE alert_events SET active=0 WHERE active=1 AND (?1 IS NULL OR rule_id=?1) AND (?2 IS NULL OR host_id=?2)",rusqlite::params![rule,host])?;
        tx.commit()?;
        map.retain(|(r, h, _), _| !(rule.is_none_or(|v| v == r) && host.is_none_or(|v| v == h)));
        Ok(())
    }

    pub fn evaluate(&self, snap: &HostSnapshot, rules: &[AlertRule]) -> Vec<AlertEvent> {
        let Some(changes) = self
            .observations
            .lock()
            .unwrap()
            .sample(&self.storage, snap)
        else {
            return vec![];
        };
        let mut events = self.check(&snap.host_id, rules, None, false, Some(snap), |r| {
            readings(snap, &changes, &r.metric)
        });
        events.extend(self.report(&snap.host_id, rules, changes.events));
        events
    }

    pub(crate) fn journal_status(&self) -> serde_json::Value {
        serde_json::json!(self.observations.lock().unwrap().journal)
    }

    pub(crate) fn hardware(&self, host: &str) -> anyhow::Result<serde_json::Value> {
        self.observations.lock().unwrap().hardware.report(&self.storage, host)
    }

    pub(crate) fn retire_missing_gpu(&self, id: i64) -> anyhow::Result<()> {
        let mut obs = self.observations.lock().unwrap();
        let mut states = self.states.lock().unwrap();
        let rules = self.storage.list_alert_rules()?;
        let gpu = |id: &str| {
            rules
                .iter()
                .any(|r| r.id == id && r.metric == "gpu_missing")
        };
        let event = self
            .storage
            .list_alert_events(true)?
            .into_iter()
            .find(|e| e.id == id && gpu(&e.rule_id))
            .ok_or_else(|| anyhow::anyhow!("Missing event"))?;
        obs.retire_gpu(&self.storage, &event.host_id, &event.subject)?;
        states.retain(|(r, h, device), _| {
            !(*h == event.host_id && *device == event.subject && gpu(r))
        });
        Ok(())
    }

    pub(crate) fn record_kernel(
        &self,
        host: &str,
        rules: &[AlertRule],
        batch: Option<KernelBatch>,
    ) -> Vec<AlertEvent> {
        if !rules.iter().any(|r| {
            r.enabled && r.metric == "kernel_event" && (r.host_id == "*" || r.host_id == host)
        }) {
            return vec![];
        }
        let events = self
            .observations
            .lock()
            .unwrap()
            .kernel(&self.storage, host, batch);
        self.report(host, rules, events)
    }

    fn report(
        &self,
        host: &str,
        rules: &[AlertRule],
        records: Vec<Observation>,
    ) -> Vec<AlertEvent> {
        let mut events = vec![];
        for obs in records {
            for r in rules.iter().filter(|r| {
                r.enabled && r.metric == obs.metric && (r.host_id == "*" || r.host_id == host)
            }) {
                let mut e = AlertEvent {
                    id: 0,
                    one_shot: true,
                    rule_id: r.id.clone(),
                    rule_name: r.name.clone(),
                    host_id: host.into(),
                    subject: obs.subject.clone(),
                    ts: obs.ts,
                    started_at: obs.ts,
                    value: 1.,
                    threshold: 1.,
                    severity: r.severity.clone(),
                    message: obs.message.clone(),
                };
                match self.storage.insert_alert_event(&e, r) {
                    Ok(id) => e.id = id,
                    Err(err) => {
                        warn!(%err,"Could not record host event");
                        continue;
                    }
                }
                notifications::dispatch_legacy(&self.storage, &self.http, r, &e);
                events.push(e);
            }
        }
        events
    }

    fn health(&self, h: &HostSummary, rules: &[AlertRule], now_ms: i64) -> Vec<AlertEvent> {
        if h.mode == HostMode::Local {
            return vec![];
        }
        let age = if h.last_seen_ms > 0 {
            self.unseen_since.lock().unwrap().remove(&h.id);
            (now_ms - h.last_seen_ms).max(0) as u64 / 1000
        } else {
            self.unseen_since
                .lock()
                .unwrap()
                .entry(h.id.clone())
                .or_insert_with(Instant::now)
                .elapsed()
                .as_secs()
        };
        let complete = h.online
            && !h.collection_issues.iter().any(|issue| {
                matches!(
                    issue,
                    CollectionIssue::Timeout(CollectionSource::System | CollectionSource::Partial)
                        | CollectionIssue::Failed(
                            CollectionSource::System | CollectionSource::Partial
                        )
                )
            });
        self.check(&h.id, rules, Some(h), complete, None, |r| {
            if r.metric == "offline" {
                // The configured duration is measured from the last contact, not from
                // the point when the dashboard first switches to offline.
                let label = if h.mode == HostMode::Ssh {
                    "SSH"
                } else {
                    "Agent"
                };
                if !h.online && age < r.duration_s as u64 {
                    return vec![];
                }
                return vec![(label.into(), if h.online { 0. } else { age.max(1) as f32 })];
            }
            if !h.online {
                return vec![];
            }
            h.collection_issues
                .iter()
                .map(|&issue| (source_name(issue).into(), 1.))
                .collect()
        })
    }

    fn check(
        &self,
        host: &str,
        rules: &[AlertRule],
        health: Option<&HostSummary>,
        complete: bool,
        snapshot: Option<&HostSnapshot>,
        readings: impl Fn(&AlertRule) -> Vec<(String, f32)>,
    ) -> Vec<AlertEvent> {
        let sample_id = snapshot.map_or_else(|| health.map_or(0, |h| h.last_seen_ms), |s| s.at_ms);
        let now = Instant::now();
        let ts = Utc::now().timestamp();
        let mut map = self.states.lock().unwrap();
        let mut events = vec![];
        for rule in rules.iter().filter(|r| {
            r.enabled
                && !instantaneous(&r.metric)
                && (r.host_id == "*" || r.host_id == host)
                && matches!(r.metric.as_str(), "offline" | "collection") == health.is_some()
        }) {
            let mut values = readings(rule);
            let subjects: HashSet<_> = values.iter().map(|(s, _)| s.clone()).collect();
            // A missing reading cannot clear an incident or count towards a threshold.
            for ((r, h, subject), state) in map.iter_mut() {
                if r != &rule.id || h != host || subjects.contains(subject) {
                    continue;
                }
                state.since = None;
                // Restored telemetry clears collection failures only. The separate
                // gpu_driver incident still requires two successful native samples.
                let recovered = rule.metric == "collection"
                    && complete
                    && (subject != "GPU" || health.is_some_and(|h| match h.gpu_fallback_kind {
                        None => true,
                        Some(GpuFallbackKind::MatchedNvml) => {
                            h.gpu_count > 0 && h.vram_total_mb.is_some_and(|mb| mb > 0.)
                        }
                        Some(_) => false,
                    }));
                if !recovered {
                    state.recovering = None;
                }
                if recovered && state.firing.is_some() {
                    values.push((subject.clone(), 0.));
                }
            }
            for (subject, value) in values {
                let key = (rule.id.clone(), host.into(), subject.clone());
                let st = map.entry(key).or_default();
                if st
                    .last
                    .is_some_and(|last| now.duration_since(last) > Duration::from_secs(30))
                {
                    st.since = None;
                    st.recovering = None;
                }
                st.last = Some(now);
                let breach = value >= rule.threshold;
                let started_at = if breach {
                    st.recovering = None;
                    let since = st.since.get_or_insert(now);
                    if st.firing.is_some()
                        || (rule.metric != "offline"
                            && now.duration_since(*since).as_secs() < rule.duration_s as u64)
                    {
                        continue;
                    }
                    if rule.metric == "offline" {
                        let age = health
                            .filter(|h| h.last_seen_ms > 0)
                            .map(|_| value as i64)
                            .unwrap_or(rule.duration_s as i64);
                        ts - age
                    } else {
                        ts - now.duration_since(*since).as_secs() as i64
                    }
                } else {
                    st.since = None;
                    let Some(start) = st.firing else { continue };
                    // The two-second health tick can see the same sample many times.
                    // Require two different successful observations, even after a restart.
                    if st.recovering.is_none_or(|last| sample_id <= last) {
                        st.recovering = Some(sample_id);
                        continue;
                    }
                    start
                };
                let unit = if rule.metric == "gpu_temp_c" {
                    " °C"
                } else if rule.metric == "disk_latency" {
                    " ms"
                } else {
                    "%"
                };
                let message = if binary(&rule.metric) {
                    match (rule.metric.as_str(), breach) {
                        ("offline", true) if sample_id == 0 => {
                            format!("{subject} 尚未建立联系，请检查连接配置")
                        }
                        ("offline", true) => format!("{subject} 已有 {} 秒未响应", value as i64),
                        ("offline", false) => format!("主机已重新上线，{subject} 连续两次响应正常"),
                        ("root_readonly", true) => {
                            "根分区已从可写变为只读，请检查文件系统及磁盘日志".into()
                        }
                        ("root_readonly", false) => "根分区已恢复可写挂载".into(),
                        ("gpu_missing", true) => {
                            "原有显卡未出现在设备清单中，请检查驱动和硬件".into()
                        }
                        ("gpu_missing", false) => "已重新识别原显卡".into(),
                        ("gpu_driver", true) => driver_warning(snapshot),
                        ("gpu_driver", false) => "默认 NVML 已连续两次正常读取 GPU，驱动告警解除".into(),
                        ("docker_restarting", false) => "容器已恢复运行".into(),
                        ("collection", true)
                            if subject == "GPU"
                                && health.is_some_and(|h| {
                                    h.gpu_fallback_kind
                                        == Some(lumen_core::GpuFallbackKind::DriverMismatch)
                                }) =>
                        {
                            "NVIDIA 内核驱动与 NVML 版本不匹配，GPU 实时指标不可用，主机在线".into()
                        }
                        ("collection", true) => {
                            let timeout = health.is_some_and(|h| {
                                h.collection_issues.iter().any(|&i| {
                                    source_name(i) == subject
                                        && matches!(i, CollectionIssue::Timeout(_))
                                })
                            });
                            let cause = if timeout { "超时" } else { "失败" };
                            format!("{subject} 采集{cause}，主机在线")
                        }
                        ("collection", false)
                            if subject == "GPU" && health.is_some_and(|h| {
                                h.gpu_fallback_kind == Some(GpuFallbackKind::MatchedNvml)
                            }) =>
                        {
                            "GPU 采集已通过兼容 NVML 恢复，默认 NVML 仍需检查".into()
                        }
                        ("collection", false) => format!("{subject} 采集已恢复"),
                        (_, true) => format!("{subject} · {}", rule.name),
                        (_, false) => format!("{subject} · 已恢复"),
                    }
                } else {
                    format!("{value:.1}{unit} · 阈值 {}{unit}", rule.threshold)
                };
                let mut event = AlertEvent {
                    id: 0,
                    one_shot: false,
                    rule_id: rule.id.clone(),
                    rule_name: if rule.metric == "offline" && !breach {
                        "主机重新上线".into()
                    } else {
                        rule.name.clone()
                    },
                    host_id: host.into(),
                    subject,
                    severity: if breach {
                        rule.severity.clone()
                    } else {
                        "resolved".into()
                    },
                    value: if rule.metric == "offline" {
                        breach as u8 as f32
                    } else {
                        value
                    },
                    threshold: rule.threshold,
                    message,
                    ts,
                    started_at,
                };
                match self.storage.insert_alert_event(&event, rule) {
                    Ok(id) => event.id = id,
                    Err(err) => {
                        warn!(%err,"Could not record alert");
                        continue;
                    }
                }
                st.firing = breach.then_some(started_at);
                notifications::dispatch_legacy(&self.storage, &self.http, rule, &event);
                events.push(event);
            }
        }
        map.retain(|_, s| s.firing.is_some() || s.since.is_some());
        events
    }
}

// Use the probe as the incident identity even if a timeout later becomes a failure.
fn source_name(issue: CollectionIssue) -> &'static str {
    let src = match issue {
        CollectionIssue::Timeout(s) | CollectionIssue::Failed(s) => s,
    };
    match src {
        CollectionSource::Gpu => "GPU",
        CollectionSource::Docker => "Docker",
        CollectionSource::DiskIo => "磁盘 I/O",
        CollectionSource::Mounts => "磁盘空间",
        CollectionSource::Disks => "物理磁盘",
        CollectionSource::Network => "网络",
        CollectionSource::Temperature => "温度",
        CollectionSource::Ports => "监听端口",
        CollectionSource::Processes => "进程",
        CollectionSource::System => "系统",
        CollectionSource::Partial => "部分指标",
    }
}

fn driver_warning(snapshot: Option<&HostSnapshot>) -> String {
    let Some((s, f)) = snapshot.and_then(|s| Some((s, s.gpu_fallback.as_ref()?))) else {
        return "默认 NVML 异常".into();
    };
    let versions = match (&f.kernel_version, &f.library_version) {
        (Some(k), Some(v)) if [k, v].iter().all(|n| n.len() <= 40 &&
            n.bytes().all(|b| b.is_ascii_digit() || b == b'.')) => format!("（内核 {k}，默认 NVML {v}）"),
        _ => String::new(),
    };
    match f.kind {
        GpuFallbackKind::MatchedNvml if !s.gpus.is_empty() =>
            format!("NVIDIA 驱动版本不匹配{versions}，正通过兼容 NVML 继续监控，仍需修复驱动"),
        GpuFallbackKind::MatchedNvml | GpuFallbackKind::DriverMismatch =>
            format!("NVIDIA 驱动版本不匹配{versions}，请检查内核驱动和默认 NVML"),
        GpuFallbackKind::NvmlUnavailable =>
            format!("默认 NVML 不可用{versions}，请检查驱动、库和设备访问权限"),
    }
}

fn readings(s: &HostSnapshot, changes: &Changes, metric: &str) -> Vec<(String, f32)> {
    match metric {
        "cpu_pct" => vec![(String::new(), s.cpu.usage_pct)],
        "mem_pct" => vec![(String::new(), s.memory.used_pct)],
        "root_readonly" => changes
            .readonly
            .map(|ro| vec![("/".into(), ro as u8 as f32)])
            .unwrap_or_default(),
        "gpu_missing" => changes.missing.clone(),
        // Use one stable incident across fallback modes. An incomplete sample or
        // an empty inventory cannot confirm that the native driver works again.
        "gpu_driver" if s.gpu_fallback.is_some() => vec![("NVML".into(), 1.)],
        "gpu_driver" if !failed(s, CollectionSource::Gpu) && !s.gpus.is_empty() =>
            vec![("NVML".into(), 0.)],
        "gpu_driver" => vec![],
        "disk_latency"
            if s.disk_io.available
                && !s.disk_io.warming_up
                && !failed(s, CollectionSource::DiskIo) =>
        {
            s.disk_io
                .devices
                .iter()
                .filter(|d| d.physical)
                .filter_map(|d| {
                    let latency = d
                        .read_lat_ms
                        .into_iter()
                        .chain(d.write_lat_ms)
                        .filter(|v| v.is_finite())
                        .reduce(f32::max)?;
                    Some((d.device.clone(), latency))
                })
                .collect()
        }
        "docker_restarting" | "docker_unhealthy"
            if !s.docker.available || failed(s, CollectionSource::Docker) =>
        {
            vec![]
        }
        "docker_restarting" => s
            .docker
            .items
            .iter()
            .filter_map(|c| match c.state.as_str() {
                "restarting" => Some((c.name.clone(), 1.)),
                "running" => Some((c.name.clone(), 0.)),
                _ => None,
            })
            .collect(),
        "disk_pct" if failed(s, CollectionSource::Mounts) => vec![],
        "gpu_temp_c" | "vram_pct" | "gpu_thermal" | "gpu_util_pct"
            if failed(s, CollectionSource::Gpu) =>
        {
            vec![]
        }
        "disk_pct" => s
            .disks
            .iter()
            .filter(|d| !d.is_virtual && d.total_bytes > 0)
            .map(|d| (d.mount.clone(), d.used_pct))
            .collect(),
        "docker_unhealthy" => s
            .docker
            .items
            .iter()
            .filter_map(|c| {
                c.health.as_deref().and_then(|status| match status {
                    "healthy" | "unhealthy" => {
                        Some((c.name.clone(), (status == "unhealthy") as u8 as f32))
                    }
                    _ => None,
                })
            })
            .collect(),
        _ => s
            .gpus
            .iter()
            .filter_map(|g| {
                let value = match metric {
                    "gpu_temp_c" => g.temp_c?,
                    "gpu_util_pct" => g.util_pct?,
                    "gpu_thermal" => {
                        g.throttle_reasons.iter().any(|r| r.contains("thermal")) as u8 as f32
                    }
                    "vram_pct" if g.vram_total_mb > 0. => g.vram_used_mb / g.vram_total_mb * 100.,
                    _ => return None,
                };
                Some((format!("GPU {}", g.index), value))
            })
            .collect(),
    }
}

pub async fn monitor(state: Arc<AppState>) {
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! { _=state.shutdown.cancelled()=>break, _=tick.tick()=>{} }
        let now = Utc::now().timestamp_millis();
        for h in state.ring.fleet_summaries(now) {
            let Ok(rules) = state.storage.rules_for(&h.id) else {
                continue;
            };
            for ev in state.alerts.health(&h, &rules, now) {
                let _ = state.events.send(StreamEvent::Alert(ev));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ring::RingStore;
    use lumen_core::HostRecord;

    #[test]
    fn kernel_records_are_bounded_deduplicated_and_redacted() -> anyhow::Result<()> {
        let path = std::env::temp_dir().join(format!("lumen-journal-{}", uuid::Uuid::new_v4()));
        let db = Arc::new(Storage::open(&path)?);
        let engine = AlertEngine::new(db.clone())?;
        let mut rules = db.list_alert_rules()?;
        rules
            .iter_mut()
            .find(|r| r.metric == "kernel_event")
            .unwrap()
            .enabled = true;
        let batch = |now: i64| {
            Some(serde_json::from_value(serde_json::json!({
            "now":now,"oldest":1,"full":false,
            "events":[[1,"oom"],[100000000,"io"],[1000000001,"nvme"],[1000000002,"nvme"],[1000000003,"SECRET"]]
        })).unwrap())
        };
        assert!(engine.record_kernel("node", &rules, batch(5)).is_empty());
        assert!(engine.record_kernel("node", &rules, None).is_empty());
        assert_eq!(engine.journal_status()["node"]["status"], "unavailable");
        let events = engine.record_kernel("node", &rules, batch(1000000020));
        assert_eq!(events.len(), 1);
        assert!(events[0].one_shot && events[0].message.contains("2 条"));
        assert!(!serde_json::to_string(&events)?.contains("SECRET"));
        assert!(db.list_alert_events(true)?.is_empty());
        drop(engine);
        let engine = AlertEngine::new(db.clone())?;
        assert!(
            engine
                .record_kernel("node", &rules, batch(1000000021))
                .is_empty()
        );
        assert_eq!(db.list_alert_events(false)?.len(), 1);
        drop(engine);
        drop(db);
        std::fs::remove_dir_all(path)?;
        Ok(())
    }

    #[test]
    fn health_separates_reachability_and_per_probe_recovery() -> anyhow::Result<()> {
        let path = std::env::temp_dir().join(format!("lumen-health-{}", uuid::Uuid::new_v4()));
        let storage = Arc::new(Storage::open(&path)?);
        let engine = AlertEngine::new(storage.clone())?;
        let mut rules = storage.list_alert_rules()?;
        rules
            .iter_mut()
            .find(|r| r.metric == "collection")
            .unwrap()
            .duration_s = 0;
        let ring = RingStore::new();
        ring.ensure_host(&HostRecord {
            id: "node".into(),
            name: "Node".into(),
            mode: HostMode::Ssh,
            address: None,
            ssh_key_path: None,
            os_family: None,
            tags: vec![],
            created_at: 0,
        });
        let mut host = ring
            .fleet_summaries(0)
            .into_iter()
            .find(|h| h.id == "node")
            .unwrap();
        assert!(engine.health(&host, &rules, 80_000).is_empty());
        host.last_seen_ms = 1_000;
        assert!(engine.health(&host, &rules, 60_000).is_empty());
        let down = engine.health(&host, &rules, 61_000);
        assert_eq!(down.len(), 1);
        assert_eq!(down[0].severity, "crit");
        host.last_seen_ms = 62_000;
        host.online = true;
        host.collection_issues = vec![CollectionIssue::Timeout(CollectionSource::Gpu)];
        let mut back = engine.health(&host, &rules, 62_000);
        assert_eq!(back.len(), 1);
        assert!(engine.health(&host, &rules, 62_500).is_empty());
        host.last_seen_ms = 63_000;
        back.extend(engine.health(&host, &rules, 63_000));
        assert_eq!(back.len(), 2);
        assert!(
            back.iter()
                .any(|e| e.severity == "resolved" && e.subject == "SSH")
        );
        assert!(
            back.iter()
                .any(|e| e.severity == "warn" && e.subject == "GPU")
        );
        host.collection_issues = vec![CollectionIssue::Failed(CollectionSource::Gpu)];
        assert!(engine.health(&host, &rules, 63_000).is_empty());
        host.collection_issues
            .push(CollectionIssue::Timeout(CollectionSource::Mounts));
        let disk = engine.health(&host, &rules, 64_000);
        assert_eq!(disk.len(), 1);
        assert_eq!(disk[0].subject, "磁盘空间");
        host.online = false;
        host.collection_issues.clear();
        assert!(engine.health(&host, &rules, 95_000).is_empty());
        assert_eq!(storage.list_alert_events(true)?.len(), 2);
        host.online = true;
        host.last_seen_ms = 96_000;
        assert!(engine.health(&host, &rules, 96_000).is_empty());
        host.last_seen_ms = 97_000;
        let recovered = engine.health(&host, &rules, 97_000);
        assert_eq!(recovered.len(), 2);
        assert!(recovered.iter().all(|e| e.severity == "resolved"));
        assert!(storage.list_alert_events(true)?.is_empty());
        host.gpu_fallback_kind = Some(lumen_core::GpuFallbackKind::DriverMismatch);
        host.collection_issues = vec![CollectionIssue::Failed(CollectionSource::Gpu)];
        let mismatch = engine.health(&host, &rules, 98_000);
        assert_eq!(mismatch.len(), 1);
        assert_eq!(mismatch[0].subject, "GPU");
        assert!(mismatch[0].message.contains("NVML"));
        host.gpu_fallback_kind = Some(GpuFallbackKind::MatchedNvml);
        host.collection_issues.clear();
        for ts in [99_000, 100_000] {
            host.last_seen_ms = ts;
            assert!(engine.health(&host, &rules, ts).is_empty());
        }
        assert_eq!(storage.list_alert_events(true)?.len(), 1);
        host.gpu_count = 4;
        host.vram_total_mb = Some(327680.);
        host.last_seen_ms = 101_000;
        assert!(engine.health(&host, &rules, 101_000).is_empty());
        assert!(engine.health(&host, &rules, 101_500).is_empty());
        host.last_seen_ms = 102_000;
        let restored = engine.health(&host, &rules, 102_000);
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].rule_id, "builtin-collection");
        assert_eq!(restored[0].severity, "resolved");
        assert!(restored[0].message.contains("兼容 NVML"));
        assert!(storage.list_alert_events(true)?.is_empty());
        drop(engine);
        drop(storage);
        std::fs::remove_dir_all(path)?;
        Ok(())
    }
}
