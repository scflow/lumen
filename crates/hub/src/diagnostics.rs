//! Learn from complete observations only. An empty or failed probe must not
//! silently replace a previously known set of devices.
use crate::storage::Storage;
use chrono::Utc;
use lumen_core::{AlertRule, CollectionIssue, CollectionSource, HostSnapshot};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Default, Serialize, Deserialize, PartialEq, Clone)]
#[serde(default)]
struct Baseline {
    seen: bool,
    boot: Option<uuid::Uuid>,
    writable: bool,
    gpus: BTreeSet<String>,
    running: BTreeSet<String>,
    kernel_cursor: i64,
}

#[derive(Default)]
pub(crate) struct Observations {
    pub(crate) hardware: crate::hardware::Monitor,
    hosts: HashMap<String, Baseline>,
    last_sample: HashMap<String, (i64, u64)>,
    pub(crate) journal: HashMap<String, JournalStatus>,
}

#[derive(Serialize, Clone)]
pub(crate) struct JournalStatus {
    checked: i64,
    status: &'static str,
    #[serde(skip)]
    last_success: Option<i64>,
}

#[derive(Deserialize)]
pub(crate) struct KernelBatch {
    now: i64,
    oldest: i64,
    full: bool,
    events: Vec<(i64, String)>,
}

pub(crate) struct Observation {
    pub metric: &'static str,
    pub subject: String,
    pub message: String,
    pub ts: i64,
}

#[derive(Default)]
pub(crate) struct Changes {
    pub events: Vec<Observation>,
    pub missing: Vec<(String, f32)>,
    pub readonly: Option<bool>,
}

fn kernel_reason(code: &str) -> Option<&'static str> {
    Some(match code {
        "nvme" => "NVMe 超时或控制器异常",
        "io" => "块设备 I/O 错误",
        "fs" => "文件系统报错",
        "oom" => "内核报告内存不足或 OOM 终止进程",
        "xid" => "NVIDIA 驱动 Xid 错误",
        "pcie" => "PCIe 不可纠正错误",
        "lockup" => "内核锁死、崩溃或任务长时间阻塞",
        "ecc" => "不可纠正的硬件或内存错误",
        _ => return None,
    })
}

pub(crate) fn failed(s: &HostSnapshot, src: CollectionSource) -> bool {
    s.collection_issues.iter().any(|v| match v {
        CollectionIssue::Timeout(k) | CollectionIssue::Failed(k) => {
            *k == src || matches!(k, CollectionSource::System | CollectionSource::Partial)
        }
    })
}

impl Observations {
    /// A newly enabled scope must not replay records collected while paused.
    pub fn sync_kernel_scope(&mut self, storage: &Storage, rules: &[AlertRule]) {
        let Ok(profiles) = crate::profiles::list(storage) else {
            return;
        };
        let monitored = |host: &str| {
            let owner = if profiles
                .iter()
                .any(|p| p.host_id == host && p.section == "rules" && p.custom)
            {
                host
            } else {
                "*"
            };
            rules
                .iter()
                .any(|r| r.enabled && r.metric == "kernel_event" && r.host_id == owner)
        };
        self.journal.retain(|host, _| monitored(host));
        let paused: Vec<_> = self
            .hosts
            .iter()
            .filter(|(host, b)| b.kernel_cursor != 0 && !monitored(host))
            .map(|(host, b)| (host.clone(), b.clone()))
            .collect();
        for (host, mut baseline) in paused {
            baseline.kernel_cursor = 0;
            self.save(storage, &host, baseline);
        }
    }

    pub(crate) fn retire_gpu(&mut self, db: &Storage, host: &str, id: &str) -> anyhow::Result<()> {
        let Some(mut data) = self.hosts.get(host).cloned() else {
            anyhow::bail!("Unknown host")
        };
        anyhow::ensure!(data.gpus.remove(id), "Unknown device");
        let mut conn = db.meta.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE host_baselines SET data=? WHERE host_id=?",
            params![serde_json::to_string(&data)?, host],
        )?;
        tx.execute("UPDATE alert_events SET active=0 WHERE host_id=? AND subject=? AND active=1 AND rule_id IN
            (SELECT id FROM alert_rules WHERE metric='gpu_missing')",params![host,id])?;
        tx.execute("DELETE FROM notification_queue WHERE event_id IN (SELECT id FROM alert_events
            WHERE host_id=? AND subject=? AND rule_id IN (SELECT id FROM alert_rules WHERE metric='gpu_missing'))",params![host,id])?;
        tx.commit()?;
        self.hosts.insert(host.into(), data);
        Ok(())
    }

    pub fn load(storage: &Storage) -> anyhow::Result<Self> {
        let db = storage.meta.lock().unwrap();
        let mut stmt = db.prepare("SELECT host_id,data FROM host_baselines")?;
        let mut hosts = HashMap::new();
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (id, value) = row?;
            hosts.insert(id, serde_json::from_str(&value).unwrap_or_default());
        }
        Ok(Self {
            hosts,
            hardware: crate::hardware::Monitor::load(&db)?,
            ..Default::default()
        })
    }

    pub fn forget(&mut self, storage: &Storage, host: &str) -> anyhow::Result<()> {
        let mut db = storage.meta.lock().unwrap();
        let tx = db.transaction()?;
        tx.execute("DELETE FROM host_baselines WHERE host_id=?", [host])?;
        tx.execute("DELETE FROM hardware_state WHERE host_id=?", [host])?;
        tx.execute("DELETE FROM hardware_changes WHERE host_id=?", [host])?;
        tx.commit()?;
        self.hardware.forget(host);
        self.hosts.remove(host);
        self.last_sample.remove(host);
        self.journal.remove(host);
        Ok(())
    }

    fn save(&mut self, storage: &Storage, host: &str, b: Baseline) {
        if self.hosts.get(host) == Some(&b) {
            return;
        }
        if let Err(err) = storage.meta.lock().unwrap().execute(
            "INSERT OR REPLACE INTO host_baselines(host_id,data) VALUES(?,?)",
            params![host, serde_json::to_string(&b).unwrap()],
        ) {
            tracing::warn!(%err,"Could not save host observations");
        }
        self.hosts.insert(host.into(), b);
    }

    pub fn sample(&mut self, storage: &Storage, s: &HostSnapshot) -> Option<Changes> {
        let host = &s.host_id;
        let mut baseline = self.hosts.get(host).cloned().unwrap_or_default();
        let mut out = Changes::default();
        let ts = Utc::now().timestamp();
        let old = self.last_sample.get(host).copied();
        if old.is_some_and(|(at, _)| at >= s.at_ms) {
            return None;
        }
        self.last_sample.insert(host.clone(), (s.at_ms, s.uptime_s));
        match self.hardware.observe(storage, s) {
            Ok(events) => out.events.extend(events),
            Err(err) => tracing::warn!(%err, "Could not save hardware changes"),
        }
        let boot = s
            .boot_id
            .as_deref()
            .and_then(|v| uuid::Uuid::parse_str(v).ok())
            .filter(|v| !v.is_nil());
        let changed = match (baseline.boot, boot) {
            (Some(previous), Some(current)) => previous != current,
            (None, None) => old.is_some_and(|(_, uptime)| {
                s.uptime_s > 0 && uptime > s.uptime_s.saturating_add(10)
            }),
            _ => false,
        };
        if !baseline.seen && host != "local" {
            out.events.push(Observation {
                metric: "first_online",
                subject: "".into(),
                message: "已收到第一份有效采样".into(),
                ts,
            });
        }
        if changed {
            let reason = if boot.is_some() {
                "系统启动标识已变化"
            } else {
                "运行时间回退，可能发生重启"
            };
            out.events.push(Observation {
                metric: "reboot",
                subject: "".into(),
                message: format!("{reason}，本次已运行 {} 秒", s.uptime_s),
                ts,
            });
        }
        baseline.seen = true;
        if boot.is_some() {
            baseline.boot = boot
        }
        if let Some(ro) = s.root_read_only {
            baseline.writable |= !ro;
            if baseline.writable {
                out.readonly = Some(ro)
            }
        }

        if !failed(s, CollectionSource::Gpu) && s.gpus.iter().all(|g| !g.uuid.is_empty()) {
            let current: BTreeSet<_> = s.gpus.iter().map(|g| g.uuid.clone()).collect();
            baseline.gpus.extend(current.iter().cloned());
            for id in &baseline.gpus {
                out.missing
                    .push((id.clone(), (!current.contains(id)) as u8 as f32));
            }
        }
        if s.docker.available && !failed(s, CollectionSource::Docker) {
            let mut running = BTreeSet::new();
            for c in &s.docker.items {
                if matches!(c.state.as_str(), "running" | "restarting") {
                    running.insert(c.id.clone());
                } else if baseline.running.contains(&c.id)
                    && matches!(c.state.as_str(), "exited" | "dead")
                {
                    if let Some(code) = c.exit_code.filter(|code| *code != 0) {
                        out.events.push(Observation {
                            metric: "docker_exit",
                            subject: c.name.clone(),
                            message: format!("容器已停止，退出码 {code}"),
                            ts,
                        });
                    }
                }
            }
            baseline.running = running;
        }
        self.save(storage, host, baseline);
        Some(out)
    }

    pub fn kernel(
        &mut self,
        storage: &Storage,
        host: &str,
        batch: Option<KernelBatch>,
    ) -> Vec<Observation> {
        let checked = Utc::now().timestamp();
        let previous = self.journal.get(host).and_then(|j| j.last_success);
        let Some(batch) = batch.filter(|b| b.now > 0 && b.oldest > 0 && b.events.len() <= 256)
        else {
            self.journal.insert(
                host.into(),
                JournalStatus {
                    checked,
                    status: "unavailable",
                    last_success: previous,
                },
            );
            return vec![];
        };
        let mut b = self.hosts.get(host).cloned().unwrap_or_default();
        let cursor = b.kernel_cursor;
        let gap = previous.is_some_and(|t| {
            checked - t > 900
                || (batch.full
                    && (batch.now.saturating_sub(batch.oldest) / 1_000_000) < checked - t)
        });
        self.journal.insert(
            host.into(),
            JournalStatus {
                checked,
                status: if gap { "gap" } else { "ok" },
                last_success: Some(checked),
            },
        );
        // Establish a watermark on first use. Bound catch-up after disconnection.
        if cursor == 0 || cursor > batch.now {
            b.kernel_cursor = batch.now;
            self.save(storage, host, b);
            return vec![];
        }
        let mut counts = BTreeMap::new();
        for (stamp, code) in batch.events {
            if stamp <= cursor || stamp > batch.now || stamp < batch.now - 900_000_000 {
                continue;
            }
            let Some(reason) = kernel_reason(&code) else {
                continue;
            };
            let group = counts.entry(reason).or_insert((0, stamp));
            group.0 += 1;
            group.1 = group.1.max(stamp);
            b.kernel_cursor = b.kernel_cursor.max(stamp);
        }
        self.save(storage, host, b);
        counts
            .into_iter()
            .map(|(reason, (count, stamp))| Observation {
                metric: "kernel_event",
                subject: "Linux".into(),
                message: format!("{reason} · {count} 条内核记录"),
                ts: checked - (batch.now - stamp) / 1_000_000,
            })
            .collect()
    }
}
