//! Zero-ops embedded storage:
//! - `meta.db` (SQLite WAL): hosts, AI servers, alert rules & events.
//! - `metrics-YYYY-Www.db` (weekly sharded SQLite WAL): batched high-throughput writes
//!   and instant O(1) retention pruning via file deletion (no slow DELETE/VACUUM).

use anyhow::Result;
use chrono::{DateTime, Datelike, Duration, TimeZone, Utc};
use lumen_core::{
    AiServerConfig, AlertEvent, AlertRule, DiskIoPoint, DiskSeries, GpuPoint, GpuProcPoint,
    GpuSeries, HistoryResponse, HostMode, HostRecord, MetricPoint,
};
use rusqlite::{Connection, params};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tracing::{info, warn};
pub(crate) mod temperatures;

pub struct PendingSample {
    pub(crate) temperatures: Vec<temperatures::Point>,
    pub host_id: String,
    pub point: MetricPoint,
    pub disk_points: Vec<DiskIoPoint>,
    pub gpu_points: Vec<GpuPoint>,
    pub gpu_proc_points: Vec<GpuProcPoint>,
}

pub struct Storage {
    data_dir: PathBuf,
    pub(crate) meta: Mutex<Connection>,
    // Keep just one weekly writer open so closing it does not checkpoint every batch.
    writer: Mutex<Option<(String, Connection)>>,
}

impl Storage {
    pub fn open(data_dir: impl AsRef<Path>) -> Result<Self> {
        let data_dir = data_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&data_dir)?;

        let meta_path = data_dir.join("meta.db");
        let mut conn = open_sqlite(&meta_path)?;
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS hosts (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                mode TEXT NOT NULL,
                address TEXT,
                ssh_key_path TEXT,
                os_family TEXT,
                tags TEXT NOT NULL DEFAULT '[]',
                created_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS ai_servers (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                provider TEXT NOT NULL,
                url TEXT NOT NULL,
                host_id TEXT NOT NULL DEFAULT 'local'
            );
            CREATE TABLE IF NOT EXISTS alert_rules (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                host_id TEXT NOT NULL,
                metric TEXT NOT NULL,
                threshold REAL NOT NULL,
                duration_s INTEGER NOT NULL DEFAULT 30,
                webhook_url TEXT,
                enabled INTEGER NOT NULL DEFAULT 1
            );
            CREATE TABLE IF NOT EXISTS alert_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                rule_id TEXT NOT NULL,
                rule_name TEXT NOT NULL,
                host_id TEXT NOT NULL,
                severity TEXT NOT NULL,
                value REAL NOT NULL,
                threshold REAL NOT NULL,
                message TEXT NOT NULL,
                ts INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_alert_events_ts ON alert_events(ts DESC);
            CREATE TABLE IF NOT EXISTS notification_channels (
                id TEXT PRIMARY KEY, settings TEXT NOT NULL, credentials BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS host_baselines (
                host_id TEXT PRIMARY KEY, data TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS hardware_state (
                host_id TEXT PRIMARY KEY, data TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS hardware_changes (
                id INTEGER PRIMARY KEY, host_id TEXT NOT NULL, data TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS hardware_by_host ON hardware_changes(host_id, id DESC);
            CREATE TABLE IF NOT EXISTS notification_queue (
                channel_id TEXT NOT NULL, event_id INTEGER NOT NULL, reminder INTEGER NOT NULL DEFAULT 0,
                due INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY(channel_id,event_id)
            );
            CREATE TABLE IF NOT EXISTS notification_log (
                id INTEGER PRIMARY KEY, channel_id TEXT NOT NULL, channel_name TEXT NOT NULL,
                title TEXT NOT NULL, result TEXT NOT NULL, ts INTEGER NOT NULL
            );
            "#,
        )?;

        // Idempotent migration for existing meta.db without ssh_key_path
        let _ = conn.execute("ALTER TABLE hosts ADD COLUMN ssh_key_path TEXT", []);

        for (table, column, spec) in [
            ("alert_rules", "severity", "TEXT NOT NULL DEFAULT 'crit'"),
            ("alert_events", "subject", "TEXT NOT NULL DEFAULT ''"),
            ("alert_events", "started_at", "INTEGER NOT NULL DEFAULT 0"),
            ("alert_events", "active", "INTEGER NOT NULL DEFAULT 0"),
            ("alert_events", "one_shot", "INTEGER NOT NULL DEFAULT 0"),
            ("notification_log", "host_ids", "TEXT NOT NULL DEFAULT '[]'"),
        ] {
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?) WHERE name=?)",
                [table, column],
                |r| r.get(0),
            )?;
            if !exists {
                conn.execute(
                    &format!("ALTER TABLE {table} ADD COLUMN {column} {spec}"),
                    [],
                )?;
            }
        }
        conn.execute("CREATE INDEX IF NOT EXISTS active_alerts ON alert_events(rule_id,host_id,subject) WHERE active=1", [])?;
        for (metric, name, threshold, seconds, severity, enabled) in crate::alerts::PRESETS {
            conn.execute(
                "INSERT OR IGNORE INTO alert_rules(id,name,host_id,metric,threshold,duration_s,severity,enabled)
                 VALUES(?1,?2,'*',?3,?4,?5,?6,?7)",
                params![format!("builtin-{metric}"),name,metric,threshold,seconds,severity,enabled],
            )?;
        }

        crate::profiles::initialize(&mut conn)?;
        Ok(Self {
            data_dir,
            meta: Mutex::new(conn),
            writer: Mutex::new(None),
        })
    }

    // ── Hosts CRUD ───────────────────────────────────────────────────────────

    pub fn list_hosts(&self) -> Result<Vec<HostRecord>> {
        let conn = self.meta.lock().expect("meta lock");
        let mut stmt = conn.prepare(
            "SELECT id, name, mode, address, ssh_key_path, os_family, tags, created_at FROM hosts ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let mode_s: String = r.get(2)?;
            let mode = match mode_s.as_str() {
                "agent" => HostMode::Agent,
                "ssh" => HostMode::Ssh,
                _ => HostMode::Local,
            };
            let tags_json: String = r.get(6)?;
            let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
            Ok(HostRecord {
                id: r.get(0)?,
                name: r.get(1)?,
                mode,
                address: r.get(3)?,
                ssh_key_path: r.get(4)?,
                os_family: r.get(5)?,
                tags,
                created_at: r.get(7)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn upsert_host(&self, rec: &HostRecord) -> Result<()> {
        let conn = self.meta.lock().expect("meta lock");
        let mode = match rec.mode {
            HostMode::Local => "local",
            HostMode::Agent => "agent",
            HostMode::Ssh => "ssh",
        };
        let tags = serde_json::to_string(&rec.tags)?;
        conn.execute(
            "INSERT INTO hosts(id, name, mode, address, ssh_key_path, os_family, tags, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                name=excluded.name, mode=excluded.mode, address=excluded.address,
                ssh_key_path=excluded.ssh_key_path, os_family=excluded.os_family, tags=excluded.tags",
            params![
                rec.id,
                rec.name,
                mode,
                rec.address,
                rec.ssh_key_path,
                rec.os_family,
                tags,
                rec.created_at
            ],
        )?;
        Ok(())
    }

    pub fn delete_host(&self, id: &str) -> Result<()> {
        let mut conn = self.meta.lock().expect("meta lock");
        let tx = conn.transaction()?;
        crate::profiles::remove_host(&tx, id)?;
        tx.execute("DELETE FROM hosts WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    // ── AI Servers CRUD ──────────────────────────────────────────────────────

    pub fn list_ai_servers(&self) -> Result<Vec<AiServerConfig>> {
        let conn = self.meta.lock().expect("meta lock");
        let mut stmt =
            conn.prepare("SELECT id, name, provider, url, host_id FROM ai_servers ORDER BY name")?;
        let rows = stmt.query_map([], |r| {
            Ok(AiServerConfig {
                id: r.get(0)?,
                name: r.get(1)?,
                provider: r.get(2)?,
                url: r.get(3)?,
                host_id: r.get(4)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn upsert_ai_server(&self, cfg: &AiServerConfig) -> Result<()> {
        let conn = self.meta.lock().expect("meta lock");
        conn.execute(
            "INSERT INTO ai_servers(id, name, provider, url, host_id)
             VALUES(?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                name=excluded.name, provider=excluded.provider, url=excluded.url, host_id=excluded.host_id",
            params![cfg.id, cfg.name, cfg.provider, cfg.url, cfg.host_id],
        )?;
        Ok(())
    }

    pub fn delete_ai_server(&self, id: &str) -> Result<()> {
        let conn = self.meta.lock().expect("meta lock");
        conn.execute("DELETE FROM ai_servers WHERE id = ?1", params![id])?;
        Ok(())
    }

    // ── Alert Rules & Events ─────────────────────────────────────────────────

    pub fn list_alert_rules(&self) -> Result<Vec<AlertRule>> {
        let conn = self.meta.lock().expect("meta lock");
        Self::read_rules(&conn, None)
    }

    pub fn rules_for(&self, host: &str) -> Result<Vec<AlertRule>> {
        let conn = self.meta.lock().expect("meta lock");
        let owner = crate::profiles::owner(&conn, host, "rules")?;
        Self::read_rules(&conn, Some(owner))
    }

    fn read_rules(conn: &Connection, owner: Option<&str>) -> Result<Vec<AlertRule>> {
        let mut stmt = conn.prepare(
            "SELECT id, name, host_id, metric, threshold, duration_s, webhook_url, enabled, severity FROM alert_rules
             WHERE (?1 IS NULL OR host_id=?1) ORDER BY rowid",
        )?;
        let rows = stmt.query_map([owner], |r| {
            let enabled: i64 = r.get(7)?;
            Ok(AlertRule {
                id: r.get(0)?,
                name: r.get(1)?,
                host_id: r.get(2)?,
                metric: r.get(3)?,
                threshold: r.get(4)?,
                duration_s: r.get::<_, i64>(5)? as u32,
                webhook_url: r.get(6)?,
                enabled: enabled != 0,
                severity: r.get(8)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn upsert_alert_rule(&self, rule: &AlertRule) -> Result<()> {
        let conn = self.meta.lock().expect("meta lock");
        conn.execute(
            "INSERT INTO alert_rules(id, name, host_id, metric, threshold, duration_s, webhook_url, enabled, severity)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                name=excluded.name, host_id=excluded.host_id, metric=excluded.metric,
                threshold=excluded.threshold, duration_s=excluded.duration_s,
                webhook_url=excluded.webhook_url, enabled=excluded.enabled, severity=excluded.severity",
            params![
                rule.id,
                rule.name,
                rule.host_id,
                rule.metric,
                rule.threshold,
                rule.duration_s as i64,
                rule.webhook_url,
                rule.enabled, rule.severity
            ],
        )?;
        Ok(())
    }

    pub fn delete_alert_rule(&self, id: &str) -> Result<()> {
        let conn = self.meta.lock().expect("meta lock");
        conn.execute("DELETE FROM alert_rules WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn insert_alert_event(&self, ev: &AlertEvent, rule: &AlertRule) -> Result<i64> {
        let mut conn = self.meta.lock().expect("meta lock");
        let tx = conn.transaction()?;
        anyhow::ensure!(
            crate::profiles::owner(&tx, &ev.host_id, "rules")? == rule.host_id,
            "Alert profile changed"
        );
        if !ev.one_shot {
            tx.execute("UPDATE alert_events SET active=0 WHERE active=1 AND rule_id=? AND host_id=? AND subject=?",
                params![ev.rule_id, ev.host_id, ev.subject])?;
        }
        tx.execute(
            "INSERT INTO alert_events(rule_id, rule_name, host_id, severity, value, threshold, message, ts, subject, started_at, active, one_shot)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                ev.rule_id,
                ev.rule_name,
                ev.host_id,
                ev.severity,
                ev.value,
                ev.threshold,
                ev.message,
                ev.ts, ev.subject, ev.started_at, ev.severity != "resolved" && !ev.one_shot, ev.one_shot
            ],
        )?;
        let id = tx.last_insert_rowid();
        crate::notifications::enqueue(&tx, ev, rule, id)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn list_alert_events(&self, active: bool) -> Result<Vec<AlertEvent>> {
        let conn = self.meta.lock().expect("meta lock");
        let filter = if active {
            "WHERE active=1 ORDER BY id DESC"
        } else {
            "ORDER BY id DESC LIMIT 100"
        };
        let mut stmt = conn.prepare(&format!(
            "SELECT id, rule_id, rule_name, host_id, severity, value, threshold, message, ts, subject, started_at, one_shot
             FROM alert_events {filter}"))?;
        let rows = stmt.query_map([], Self::read_alert)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub(crate) fn read_alert(r: &rusqlite::Row<'_>) -> rusqlite::Result<AlertEvent> {
        Ok(AlertEvent {
            one_shot: r.get(11)?,
            id: r.get(0)?,
            rule_id: r.get(1)?,
            rule_name: r.get(2)?,
            host_id: r.get(3)?,
            severity: r.get(4)?,
            value: r.get(5)?,
            threshold: r.get(6)?,
            message: r.get(7)?,
            ts: r.get(8)?,
            subject: r.get(9)?,
            started_at: r.get(10)?,
        })
    }

    // ── Weekly Sharded Time-Series Writes & Queries ──────────────────────────

    /// Flush a batch of metric samples grouped by ISO-week shard in one transaction per shard.
    pub fn flush_batch(&self, batch: &[PendingSample]) -> Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        let mut by_shard: HashMap<String, Vec<&PendingSample>> = HashMap::new();
        for item in batch {
            let key = shard_key_for_ts(item.point.ts);
            by_shard.entry(key).or_default().push(item);
        }

        let mut writer = self.writer.lock().expect("shard writer lock");
        for (shard_key, items) in by_shard {
            if writer.as_ref().is_none_or(|(key, _)| *key != shard_key) {
                let conn = self.open_shard(&shard_key)?;
                *writer = Some((shard_key, conn));
            }
            let (_, conn) = writer.as_mut().expect("weekly writer initialized");
            let tx = conn.transaction()?;
            {
                let mut stmt_h = tx.prepare_cached(
                    "INSERT INTO host_points(
                        host_id, ts, cpu_pct, mem_pct, mem_used_gb, load1,
                        gpu_util_max, vram_used_mb, vram_total_mb, gpu_temp_max, gpu_power_w,
                        disk_read_mb_s, disk_write_mb_s, net_rx_mb_s, net_tx_mb_s
                    ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
                )?;
                let mut stmt_d = tx.prepare_cached(
                    "INSERT INTO disk_io_points(
                        host_id, ts, device, read_mb_s, write_mb_s, util_pct, read_lat_ms, write_lat_ms
                    ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                )?;
                let mut stmt_g = tx.prepare_cached(
                    "INSERT INTO gpu_points(
                        host_id, ts, gpu_index, util_pct, vram_used_mb, temp_c, power_w,
                        fan_pct, clock_mhz, throttled, thermal
                    ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                )?;
                let mut stmt_t = tx.prepare_cached(
                    "INSERT INTO temperature_points(host_id, ts, sensor, celsius, events)
                     VALUES(?1,?2,?3,?4,?5)",
                )?;
                let mut stmt_gp = tx.prepare_cached(
                    "INSERT INTO gpu_proc_points(
                        host_id, ts, service, vram_used_mb
                    ) VALUES(?1,?2,?3,?4)",
                )?;

                for item in items {
                    let p = &item.point;
                    stmt_h.execute(params![
                        item.host_id,
                        p.ts,
                        p.cpu_pct,
                        p.mem_pct,
                        p.mem_used_gb,
                        p.load1,
                        p.gpu_util_max,
                        p.vram_used_mb,
                        p.vram_total_mb,
                        p.gpu_temp_max,
                        p.gpu_power_w,
                        p.disk_read_mb_s,
                        p.disk_write_mb_s,
                        p.net_rx_mb_s,
                        p.net_tx_mb_s
                    ])?;
                    for t in &item.temperatures {
                        // GPU core history already lives in gpu_points.
                        if !t.id.starts_with("gpu:") {
                            stmt_t.execute(params![item.host_id, t.ts, t.id, t.celsius, t.events])?;
                        }
                    }
                    for d in &item.disk_points {
                        stmt_d.execute(params![
                            item.host_id,
                            d.ts,
                            d.device,
                            d.read_mb_s,
                            d.write_mb_s,
                            d.util_pct,
                            d.read_lat_ms,
                            d.write_lat_ms
                        ])?;
                    }
                    for g in &item.gpu_points {
                        stmt_g.execute(params![
                            item.host_id,
                            g.ts,
                            g.gpu_index as i64,
                            g.util_pct,
                            g.vram_used_mb,
                            g.temp_c,
                            g.power_w,
                            g.fan_pct.map(|v| v as f64),
                            g.clock_mhz.map(|v| v as f64),
                            g.throttled,
                            g.thermal
                        ])?;
                    }
                    for gp in &item.gpu_proc_points {
                        stmt_gp.execute(params![
                            item.host_id,
                            gp.ts,
                            gp.service,
                            gp.vram_used_mb
                        ])?;
                    }
                }
            }
            tx.commit()?;
        }
        Ok(())
    }

    /// Query time-series across all shards overlapping `[since_ts, now_ts]` and return
    /// uPlot-ready aligned columnar arrays (merged with any hot in-memory tail).
    pub fn query_history(
        &self,
        host_id: &str,
        range: &str,
        hot_points: &[MetricPoint],
        hot_disk: &[DiskIoPoint],
        hot_gpu: &[GpuPoint],
        hot_gpu_procs: &[GpuProcPoint],
    ) -> Result<HistoryResponse> {
        let now_ts = Utc::now().timestamp();
        let (span_s, bucket_sec) = parse_range(range);
        let since_ts = now_ts - span_s;

        // Bucketed aggregation maps keyed by aligned bucket timestamp
        #[derive(Default)]
        struct HostAcc {
            cnt: u32,
            cpu: f64,
            mem_pct: f64,
            gpu_util_max: Option<f32>,
            vram_used_mb: f64,
            vram_cnt: u32,
            gpu_power: f64,
            gpu_power_cnt: u32,
            gpu_temp_max: Option<f32>,
            disk_read: f64,
            disk_write: f64,
            net_rx: f64,
            net_tx: f64,
        }

        #[derive(Default)]
        struct GpuAcc {
            util: f64,
            util_c: u32,
            vram: f64,
            vram_c: u32,
            temp: f64,
            temp_c: u32,
            power: f64,
            power_c: u32,
            fan: f64,
            fan_c: u32,
            clock: f64,
            clock_c: u32,
            throttled: bool,
        }

        let mut host_buckets: BTreeMap<i64, HostAcc> = BTreeMap::new();
        let mut disk_buckets: BTreeMap<(String, i64), (f64, f64, f64, u32, u32)> = BTreeMap::new();
        let mut gpu_buckets: BTreeMap<(u32, i64), GpuAcc> = BTreeMap::new();
        let mut svc_buckets: BTreeMap<(String, i64), (f64, u32)> = BTreeMap::new();

        let mut max_db_ts = since_ts - 1;

        for key in shard_keys_between(since_ts, now_ts) {
            let path = self.shard_path(&key);
            if !path.exists() {
                continue;
            }
            let Ok(conn) = open_sqlite_readonly(&path) else {
                continue;
            };

            // 1) Host series
            if let Ok(mut stmt) = conn.prepare(
                "SELECT (ts / ?1) * ?1 AS b,
                        AVG(cpu_pct), AVG(mem_pct), MAX(gpu_util_max),
                        AVG(vram_used_mb), AVG(gpu_power_w), MAX(gpu_temp_max),
                        AVG(disk_read_mb_s), AVG(disk_write_mb_s),
                        AVG(net_rx_mb_s), AVG(net_tx_mb_s), MAX(ts)
                 FROM host_points
                 WHERE host_id = ?2 AND ts >= ?3
                 GROUP BY b ORDER BY b ASC",
            ) {
                if let Ok(rows) = stmt.query_map(params![bucket_sec, host_id, since_ts], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, f64>(1)?,
                        r.get::<_, f64>(2)?,
                        r.get::<_, Option<f32>>(3)?,
                        r.get::<_, Option<f64>>(4)?,
                        r.get::<_, Option<f64>>(5)?,
                        r.get::<_, Option<f32>>(6)?,
                        r.get::<_, f64>(7)?,
                        r.get::<_, f64>(8)?,
                        r.get::<_, f64>(9)?,
                        r.get::<_, f64>(10)?,
                        r.get::<_, i64>(11)?,
                    ))
                }) {
                    for row in rows.flatten() {
                        let (b, cpu, mem, gu, vr, gp, gt, dr, dw, nr, nt, raw_ts) = row;
                        max_db_ts = max_db_ts.max(raw_ts);
                        let acc = host_buckets.entry(b).or_default();
                        acc.cnt += 1;
                        acc.cpu += cpu;
                        acc.mem_pct += mem;
                        if let Some(v) = gu {
                            acc.gpu_util_max = Some(acc.gpu_util_max.map_or(v, |c| c.max(v)));
                        }
                        if let Some(v) = vr {
                            acc.vram_used_mb += v;
                            acc.vram_cnt += 1;
                        }
                        if let Some(v) = gp {
                            acc.gpu_power += v;
                            acc.gpu_power_cnt += 1;
                        }
                        if let Some(v) = gt {
                            acc.gpu_temp_max = Some(acc.gpu_temp_max.map_or(v, |c| c.max(v)));
                        }
                        acc.disk_read += dr;
                        acc.disk_write += dw;
                        acc.net_rx += nr;
                        acc.net_tx += nt;
                    }
                }
            }

            // 2) Per-device Disk I/O series
            if let Ok(mut stmt) = conn.prepare(
                "SELECT (ts / ?1) * ?1 AS b, device,
                        AVG(read_mb_s), AVG(write_mb_s), AVG(util_pct)
                 FROM disk_io_points
                 WHERE host_id = ?2 AND ts >= ?3
                 GROUP BY device, b ORDER BY b ASC",
            ) {
                if let Ok(rows) = stmt.query_map(params![bucket_sec, host_id, since_ts], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, f64>(2)?,
                        r.get::<_, f64>(3)?,
                        r.get::<_, Option<f64>>(4)?,
                    ))
                }) {
                    for (b, dev, rd, wr, util) in rows.flatten() {
                        let e = disk_buckets.entry((dev, b)).or_default();
                        e.0 += rd;
                        e.1 += wr;
                        if let Some(u) = util {
                            e.2 += u;
                            e.4 += 1;
                        }
                        e.3 += 1;
                    }
                }
            }

            // 3) Per-GPU series (supports both upgraded schema and older 4-column shards)
            if let Ok(mut stmt) = conn.prepare(
                "SELECT (ts / ?1) * ?1 AS b, gpu_index,
                        AVG(util_pct), AVG(vram_used_mb), AVG(temp_c), AVG(power_w),
                        AVG(fan_pct), AVG(clock_mhz), MAX(COALESCE(throttled, 0))
                 FROM gpu_points
                 WHERE host_id = ?2 AND ts >= ?3
                 GROUP BY gpu_index, b ORDER BY b ASC",
            ) {
                if let Ok(rows) = stmt.query_map(params![bucket_sec, host_id, since_ts], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)? as u32,
                        r.get::<_, Option<f64>>(2)?,
                        r.get::<_, f64>(3)?,
                        r.get::<_, Option<f64>>(4)?,
                        r.get::<_, Option<f64>>(5)?,
                        r.get::<_, Option<f64>>(6)?,
                        r.get::<_, Option<f64>>(7)?,
                        r.get::<_, i64>(8).unwrap_or(0) != 0,
                    ))
                }) {
                    for (b, idx, u, vr, t, pw, fan, clk, thr) in rows.flatten() {
                        let e = gpu_buckets.entry((idx, b)).or_default();
                        if let Some(v) = u {
                            e.util += v;
                            e.util_c += 1;
                        }
                        e.vram += vr;
                        e.vram_c += 1;
                        if let Some(v) = t {
                            e.temp += v;
                            e.temp_c += 1;
                        }
                        if let Some(v) = pw {
                            e.power += v;
                            e.power_c += 1;
                        }
                        if let Some(v) = fan {
                            e.fan += v;
                            e.fan_c += 1;
                        }
                        if let Some(v) = clk {
                            e.clock += v;
                            e.clock_c += 1;
                        }
                        if thr {
                            e.throttled = true;
                        }
                    }
                }
            } else if let Ok(mut stmt) = conn.prepare(
                "SELECT (ts / ?1) * ?1 AS b, gpu_index,
                        AVG(util_pct), AVG(vram_used_mb), AVG(temp_c), AVG(power_w)
                 FROM gpu_points
                 WHERE host_id = ?2 AND ts >= ?3
                 GROUP BY gpu_index, b ORDER BY b ASC",
            ) {
                if let Ok(rows) = stmt.query_map(params![bucket_sec, host_id, since_ts], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)? as u32,
                        r.get::<_, Option<f64>>(2)?,
                        r.get::<_, f64>(3)?,
                        r.get::<_, Option<f64>>(4)?,
                        r.get::<_, Option<f64>>(5)?,
                    ))
                }) {
                    for (b, idx, u, vr, t, pw) in rows.flatten() {
                        let e = gpu_buckets.entry((idx, b)).or_default();
                        if let Some(v) = u {
                            e.util += v;
                            e.util_c += 1;
                        }
                        e.vram += vr;
                        e.vram_c += 1;
                        if let Some(v) = t {
                            e.temp += v;
                            e.temp_c += 1;
                        }
                        if let Some(v) = pw {
                            e.power += v;
                            e.power_c += 1;
                        }
                    }
                }
            }

            // 4) Per-service / container VRAM series
            if let Ok(mut stmt) = conn.prepare(
                "SELECT (ts / ?1) * ?1 AS b, service, AVG(vram_used_mb)
                 FROM gpu_proc_points
                 WHERE host_id = ?2 AND ts >= ?3
                 GROUP BY service, b ORDER BY b ASC",
            ) {
                if let Ok(rows) = stmt.query_map(params![bucket_sec, host_id, since_ts], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, f64>(2)?,
                    ))
                }) {
                    for (b, svc, vr) in rows.flatten() {
                        let e = svc_buckets.entry((svc, b)).or_default();
                        e.0 += vr;
                        e.1 += 1;
                    }
                }
            }
        }

        // Fold hot un-flushed in-memory points so charts are always up-to-the-second!
        for p in hot_points
            .iter()
            .filter(|p| p.ts > max_db_ts && p.ts >= since_ts)
        {
            let b = (p.ts / bucket_sec) * bucket_sec;
            let acc = host_buckets.entry(b).or_default();
            acc.cnt += 1;
            acc.cpu += p.cpu_pct as f64;
            acc.mem_pct += p.mem_pct as f64;
            if let Some(v) = p.gpu_util_max {
                acc.gpu_util_max = Some(acc.gpu_util_max.map_or(v, |c| c.max(v)));
            }
            if let Some(v) = p.vram_used_mb {
                acc.vram_used_mb += v as f64;
                acc.vram_cnt += 1;
            }
            if let Some(v) = p.gpu_power_w {
                acc.gpu_power += v as f64;
                acc.gpu_power_cnt += 1;
            }
            if let Some(v) = p.gpu_temp_max {
                acc.gpu_temp_max = Some(acc.gpu_temp_max.map_or(v, |c| c.max(v)));
            }
            acc.disk_read += p.disk_read_mb_s as f64;
            acc.disk_write += p.disk_write_mb_s as f64;
            acc.net_rx += p.net_rx_mb_s as f64;
            acc.net_tx += p.net_tx_mb_s as f64;
        }
        for d in hot_disk
            .iter()
            .filter(|d| d.ts > max_db_ts && d.ts >= since_ts)
        {
            let b = (d.ts / bucket_sec) * bucket_sec;
            let e = disk_buckets.entry((d.device.clone(), b)).or_default();
            e.0 += d.read_mb_s as f64;
            e.1 += d.write_mb_s as f64;
            if let Some(u) = d.util_pct {
                e.2 += u as f64;
                e.4 += 1;
            }
            e.3 += 1;
        }
        for g in hot_gpu
            .iter()
            .filter(|g| g.ts > max_db_ts && g.ts >= since_ts)
        {
            let b = (g.ts / bucket_sec) * bucket_sec;
            let e = gpu_buckets.entry((g.gpu_index, b)).or_default();
            if let Some(v) = g.util_pct {
                e.util += v as f64;
                e.util_c += 1;
            }
            e.vram += g.vram_used_mb as f64;
            e.vram_c += 1;
            if let Some(v) = g.temp_c {
                e.temp += v as f64;
                e.temp_c += 1;
            }
            if let Some(v) = g.power_w {
                e.power += v as f64;
                e.power_c += 1;
            }
            if let Some(v) = g.fan_pct {
                e.fan += v as f64;
                e.fan_c += 1;
            }
            if let Some(v) = g.clock_mhz {
                e.clock += v as f64;
                e.clock_c += 1;
            }
            if g.throttled {
                e.throttled = true;
            }
        }
        for gp in hot_gpu_procs
            .iter()
            .filter(|gp| gp.ts > max_db_ts && gp.ts >= since_ts)
        {
            let b = (gp.ts / bucket_sec) * bucket_sec;
            let e = svc_buckets.entry((gp.service.clone(), b)).or_default();
            e.0 += gp.vram_used_mb as f64;
            e.1 += 1;
        }

        let n = host_buckets.len();
        let mut resp = HistoryResponse {
            host_id: host_id.to_string(),
            range: range.to_string(),
            bucket_sec,
            timestamps: Vec::with_capacity(n),
            cpu: Vec::with_capacity(n),
            mem_pct: Vec::with_capacity(n),
            gpu_util: Vec::with_capacity(n),
            vram_used_gb: Vec::with_capacity(n),
            gpu_power: Vec::with_capacity(n),
            gpu_temp: Vec::with_capacity(n),
            disk_read: Vec::with_capacity(n),
            disk_write: Vec::with_capacity(n),
            net_rx: Vec::with_capacity(n),
            net_tx: Vec::with_capacity(n),
            disk_devices: BTreeMap::new(),
            gpu_series: BTreeMap::new(),
            gpu_services: BTreeMap::new(),
        };

        let mut ts_index: HashMap<i64, usize> = HashMap::with_capacity(n);
        for (i, (b, acc)) in host_buckets.into_iter().enumerate() {
            let cnt = acc.cnt.max(1) as f64;
            ts_index.insert(b, i);
            resp.timestamps.push(b);
            resp.cpu.push(Some(round1(acc.cpu / cnt)));
            resp.mem_pct.push(Some(round1(acc.mem_pct / cnt)));
            resp.gpu_util
                .push(acc.gpu_util_max.map(|v| round1(v as f64)));
            resp.vram_used_gb.push(
                (acc.vram_cnt > 0)
                    .then(|| round2((acc.vram_used_mb / acc.vram_cnt as f64) / 1024.0)),
            );
            resp.gpu_power.push(
                (acc.gpu_power_cnt > 0).then(|| round1(acc.gpu_power / acc.gpu_power_cnt as f64)),
            );
            resp.gpu_temp
                .push(acc.gpu_temp_max.map(|v| round1(v as f64)));
            resp.disk_read.push(Some(round3(acc.disk_read / cnt)));
            resp.disk_write.push(Some(round3(acc.disk_write / cnt)));
            resp.net_rx.push(Some(round3(acc.net_rx / cnt)));
            resp.net_tx.push(Some(round3(acc.net_tx / cnt)));
        }

        for ((dev, b), (rd, wr, ut, cnt, ucnt)) in disk_buckets {
            let Some(&idx) = ts_index.get(&b) else {
                continue;
            };
            let s = resp.disk_devices.entry(dev).or_insert_with(|| DiskSeries {
                read_mb_s: vec![None; n],
                write_mb_s: vec![None; n],
                util_pct: vec![None; n],
            });
            let c = cnt.max(1) as f64;
            s.read_mb_s[idx] = Some(round3(rd / c));
            s.write_mb_s[idx] = Some(round3(wr / c));
            if ucnt > 0 {
                s.util_pct[idx] = Some(round1(ut / ucnt as f64));
            }
        }

        for ((gidx, b), e) in gpu_buckets {
            let Some(&idx) = ts_index.get(&b) else {
                continue;
            };
            let s = resp.gpu_series.entry(gidx).or_insert_with(|| GpuSeries {
                util_pct: vec![None; n],
                vram_used_gb: vec![None; n],
                temp_c: vec![None; n],
                power_w: vec![None; n],
                fan_pct: vec![None; n],
                clock_mhz: vec![None; n],
                throttled: vec![false; n],
            });
            if e.util_c > 0 {
                s.util_pct[idx] = Some(round1(e.util / e.util_c as f64));
            }
            if e.vram_c > 0 {
                s.vram_used_gb[idx] = Some(round2((e.vram / e.vram_c as f64) / 1024.0));
            }
            if e.temp_c > 0 {
                s.temp_c[idx] = Some(round1(e.temp / e.temp_c as f64));
            }
            if e.power_c > 0 {
                s.power_w[idx] = Some(round1(e.power / e.power_c as f64));
            }
            if e.fan_c > 0 {
                s.fan_pct[idx] = Some(round1(e.fan / e.fan_c as f64));
            }
            if e.clock_c > 0 {
                s.clock_mhz[idx] = Some(round1(e.clock / e.clock_c as f64));
            }
            s.throttled[idx] = e.throttled;
        }

        // Rank services by cumulative VRAM usage and cap at top 16 (+ optional "other")
        if !svc_buckets.is_empty() {
            let mut totals: HashMap<String, f64> = HashMap::new();
            for ((svc, _), (vr, cnt)) in &svc_buckets {
                *totals.entry(svc.clone()).or_insert(0.0) += vr / (*cnt).max(1) as f64;
            }
            let mut ranked: Vec<(String, f64)> = totals.into_iter().collect();
            ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            let top_set: std::collections::HashSet<String> =
                ranked.into_iter().take(16).map(|(k, _)| k).collect();

            for ((svc, b), (vr, cnt)) in svc_buckets {
                let Some(&idx) = ts_index.get(&b) else {
                    continue;
                };
                let gb = round2((vr / cnt.max(1) as f64) / 1024.0);
                let key = if top_set.contains(&svc) {
                    svc
                } else {
                    "other".to_string()
                };
                let arr = resp
                    .gpu_services
                    .entry(key)
                    .or_insert_with(|| vec![None; n]);
                arr[idx] = Some(round2(arr[idx].unwrap_or(0.0) as f64 + gb as f64));
            }
        }

        Ok(resp)
    }

    /// Delete entire weekly metric shard files older than `retention_days` (O(1) instant cleanup).
    pub fn prune_old_shards(&self, retention_days: i64) -> usize {
        let cutoff = Utc::now() - Duration::days(retention_days.max(7));
        let keep_keys: std::collections::HashSet<String> =
            shard_keys_between(cutoff.timestamp(), Utc::now().timestamp() + 86_400)
                .into_iter()
                .collect();

        let Ok(entries) = std::fs::read_dir(&self.data_dir) else {
            return 0;
        };
        let mut removed = 0;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if let Some(stem) = name
                .strip_prefix("metrics-")
                .and_then(|s| s.strip_suffix(".db"))
            {
                if !keep_keys.contains(stem) {
                    let mut writer = self.writer.lock().expect("shard writer lock");
                    if writer.as_ref().is_some_and(|(key, _)| key == stem) {
                        *writer = None;
                    }
                    let base = entry.path();
                    if std::fs::remove_file(&base).is_ok() {
                        let _ = std::fs::remove_file(format!("{}-wal", base.display()));
                        let _ = std::fs::remove_file(format!("{}-shm", base.display()));
                        info!(shard = %name, "Pruned expired weekly metrics shard");
                        removed += 1;
                    } else {
                        warn!(shard = %name, "Failed to prune expired shard");
                    }
                }
            }
        }
        removed
    }

    fn shard_path(&self, key: &str) -> PathBuf {
        self.data_dir.join(format!("metrics-{key}.db"))
    }

    fn open_shard(&self, key: &str) -> Result<Connection> {
        let conn = open_sqlite(&self.shard_path(key))?;
        // Sync each batch to the WAL even when the next checkpoint is hours away.
        conn.pragma_update(None, "synchronous", "FULL")?;
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS host_points (
                host_id TEXT NOT NULL,
                ts INTEGER NOT NULL,
                cpu_pct REAL NOT NULL,
                mem_pct REAL NOT NULL,
                mem_used_gb REAL NOT NULL,
                load1 REAL,
                gpu_util_max REAL,
                vram_used_mb REAL,
                vram_total_mb REAL,
                gpu_temp_max REAL,
                gpu_power_w REAL,
                disk_read_mb_s REAL NOT NULL,
                disk_write_mb_s REAL NOT NULL,
                net_rx_mb_s REAL NOT NULL,
                net_tx_mb_s REAL NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_hp_host_ts ON host_points(host_id, ts);

            CREATE TABLE IF NOT EXISTS disk_io_points (
                host_id TEXT NOT NULL,
                ts INTEGER NOT NULL,
                device TEXT NOT NULL,
                read_mb_s REAL NOT NULL,
                write_mb_s REAL NOT NULL,
                util_pct REAL,
                read_lat_ms REAL,
                write_lat_ms REAL
            );
            CREATE INDEX IF NOT EXISTS idx_dio_host_ts ON disk_io_points(host_id, ts);

            CREATE TABLE IF NOT EXISTS gpu_points (
                host_id TEXT NOT NULL,
                ts INTEGER NOT NULL,
                gpu_index INTEGER NOT NULL,
                util_pct REAL,
                vram_used_mb REAL NOT NULL,
                temp_c REAL,
                power_w REAL,
                fan_pct REAL,
                clock_mhz REAL,
                throttled INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_gpu_host_ts ON gpu_points(host_id, ts);

            CREATE TABLE IF NOT EXISTS temperature_points (
                host_id TEXT NOT NULL, ts INTEGER NOT NULL, sensor TEXT NOT NULL,
                celsius REAL NOT NULL, events INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_temperature_host_ts ON temperature_points(host_id, ts);

            CREATE TABLE IF NOT EXISTS gpu_proc_points (
                host_id TEXT NOT NULL,
                ts INTEGER NOT NULL,
                service TEXT NOT NULL,
                vram_used_mb REAL NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_gproc_host_ts ON gpu_proc_points(host_id, ts);
            "#,
        )?;
        if conn.prepare("SELECT thermal FROM gpu_points LIMIT 0").is_err() {
            conn.execute("ALTER TABLE gpu_points ADD COLUMN thermal INTEGER", [])?;
        }
        // Idempotent migration for existing weekly shards created before fan/clock/throttled
        let _ = conn.execute("ALTER TABLE gpu_points ADD COLUMN fan_pct REAL", []);
        let _ = conn.execute("ALTER TABLE gpu_points ADD COLUMN clock_mhz REAL", []);
        let _ = conn.execute(
            "ALTER TABLE gpu_points ADD COLUMN throttled INTEGER NOT NULL DEFAULT 0",
            [],
        );
        Ok(conn)
    }
}

fn open_sqlite(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "busy_timeout", 5000)?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    Ok(conn)
}

fn open_sqlite_readonly(path: &Path) -> Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.pragma_update(None, "busy_timeout", 3000)?;
    Ok(conn)
}

pub fn shard_key_for_ts(ts: i64) -> String {
    let dt: DateTime<Utc> = Utc.timestamp_opt(ts, 0).single().unwrap_or_else(Utc::now);
    let iso = dt.iso_week();
    format!("{:04}-W{:02}", iso.year(), iso.week())
}

fn shard_keys_between(start_ts: i64, end_ts: i64) -> Vec<String> {
    let mut keys = Vec::new();
    let mut cur = start_ts;
    while cur <= end_ts + 86_400 {
        let k = shard_key_for_ts(cur);
        if keys.last() != Some(&k) {
            keys.push(k);
        }
        cur += 86_400;
    }
    keys
}

pub fn parse_range(range: &str) -> (i64, i64) {
    match range {
        "15m" => (15 * 60, 4),
        "1h" => (3600, 15),
        "6h" => (6 * 3600, 60),
        "24h" => (24 * 3600, 300),
        "7d" => (7 * 86400, 1800),
        _ => (3600, 15),
    }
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

    #[test]
    fn sharded_write_and_columnar_history_query() {
        let tmp = std::env::temp_dir().join(format!("lumen-test-{}", uuid::Uuid::new_v4()));
        let store = Storage::open(&tmp).unwrap();
        let now = Utc::now().timestamp();

        let batch = vec![PendingSample {
            temperatures: vec![temperatures::Point {
                ts: now - 30, id: "cpu:0".into(), celsius: 59., events: 3,
            }],
            host_id: "local".into(),
            point: MetricPoint {
                ts: now - 30,
                cpu_pct: 25.0,
                mem_pct: 40.0,
                mem_used_gb: 16.0,
                load1: Some(1.0),
                gpu_util_max: Some(60.0),
                vram_used_mb: Some(10240.0),
                vram_total_mb: Some(24576.0),
                gpu_temp_max: Some(65.0),
                gpu_power_w: Some(220.0),
                disk_read_mb_s: 12.5,
                disk_write_mb_s: 3.25,
                net_rx_mb_s: 1.5,
                net_tx_mb_s: 0.5,
            },
            disk_points: vec![DiskIoPoint {
                ts: now - 30,
                device: "nvme0n1".into(),
                read_mb_s: 12.5,
                write_mb_s: 3.25,
                util_pct: Some(18.0),
                read_lat_ms: Some(0.4),
                write_lat_ms: Some(0.6),
            }],
            gpu_points: vec![GpuPoint {
                ts: now - 30,
                gpu_index: 0,
                util_pct: Some(60.0),
                vram_used_mb: 10240.0,
                temp_c: Some(65.0),
                power_w: Some(220.0),
                fan_pct: Some(55),
                clock_mhz: Some(1410),
                throttled: false,
                thermal: false,
            }],
            gpu_proc_points: vec![GpuProcPoint {
                ts: now - 30,
                service: "host:python".into(),
                vram_used_mb: 8192.0,
            }],
        }];

        store.flush_batch(&batch).unwrap();
        let thermal = store.query_temperatures("local", "1h", 2, &[]).unwrap();
        assert_eq!(thermal.series["cpu:0"].events, 3);
        assert_eq!(thermal.series["gpu:0"].peak, 65.);
        let hist = store
            .query_history("local", "1h", &[], &[], &[], &[])
            .unwrap();
        assert_eq!(hist.timestamps.len(), 1);
        assert_eq!(hist.cpu[0], Some(25.0));
        assert_eq!(hist.vram_used_gb[0], Some(10.0));
        assert_eq!(hist.disk_devices["nvme0n1"].read_mb_s[0], Some(12.5));
        assert_eq!(hist.gpu_series[&0].temp_c[0], Some(65.0));
        assert_eq!(hist.gpu_series[&0].clock_mhz[0], Some(1410.0));
        assert_eq!(hist.gpu_series[&0].fan_pct[0], Some(55.0));
        assert_eq!(hist.gpu_services["host:python"][0], Some(8.0));

        drop(store);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
