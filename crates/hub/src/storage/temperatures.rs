//! Per-sensor history, queried only while the temperature view is open.
//! Preserve the raw maximum, its timestamp and a sample-weighted mean.
use super::{Storage, open_sqlite_readonly, parse_range, shard_keys_between};
use anyhow::Result;
use chrono::Utc;
use lumen_core::{HostSnapshot, TemperatureSensor};
use rusqlite::params;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone)]
pub(crate) struct Point {
    pub ts: i64,
    pub id: String,
    pub celsius: f32,
    pub events: u64,
}

fn counter_delta(now: Option<u64>, last: Option<u64>) -> u64 {
    now.zip(last).map_or(0, |(n, l)| n.saturating_sub(l))
}

pub(crate) fn sample(snap: &mut HostSnapshot, previous: Option<&HostSnapshot>) -> Vec<Point> {
    let previous = previous.filter(|s| {
        s.boot_id == snap.boot_id
            && s.uptime_s <= snap.uptime_s
            && (1..=30_000).contains(&snap.at_ms.saturating_sub(s.at_ms))
    });
    let sensors = &mut snap.temperatures;
    // Older agents only supply the CPU summary and the per-GPU fields.
    sensors.retain(|s| !s.id.starts_with("gpu:") && !s.id.starts_with("vram:"));
    if let Some(celsius) = snap
        .cpu
        .temp_c
        .filter(|_| !sensors.iter().any(|s| s.id.starts_with("cpu:")))
    {
        sensors.push(TemperatureSensor {
            id: "cpu:CPU".into(),
            source: "CPU".into(),
            celsius,
            ..Default::default()
        });
    }
    for gpu in &snap.gpus {
        for (kind, reading) in [("gpu", gpu.temp_c), ("vram", gpu.memory_temp_c)] {
            if let Some(celsius) = reading {
                sensors.push(TemperatureSensor {
                    id: format!("{kind}:{}", gpu.index),
                    source: format!("NVML / {}", gpu.name),
                    celsius,
                    ..Default::default()
                });
            }
        }
    }
    sensors.retain(|s| s.celsius.is_finite() && s.celsius > 0. && s.celsius < 150.);
    sensors
        .iter()
        .map(|s| {
            let events = if let Some(index) = s.id.strip_prefix("gpu:") {
                // Count thermally limited samples, never power caps or generic slowdown.
                u64::from(
                    snap.gpus
                        .iter()
                        .find(|g| Some(g.index) == index.parse().ok())
                        .is_some_and(|g| {
                            g.throttle_reasons
                                .iter()
                                .any(|r| matches!(r.as_str(), "sw_thermal" | "hw_thermal"))
                        }),
                )
            } else {
                let last = previous
                    .and_then(|p| p.temperatures.iter().find(|old| old.id == s.id))
                    .and_then(|old| old.throttle_count);
                counter_delta(s.throttle_count, last)
            };
            Point {
                ts: snap.at_ms / 1000,
                id: s.id.clone(),
                celsius: s.celsius,
                events,
            }
        })
        .collect()
}

#[derive(Serialize, Default)]
pub(crate) struct Series {
    peaks: Vec<Option<f32>>,
    pub peak: f32,
    peak_at: i64,
    last_at: i64,
    mean: f64,
    pub events: u64,
    five_min_ago: Option<f32>,
    #[serde(skip)]
    distance: Option<i64>,
    #[serde(skip)]
    count: u64,
}

#[derive(Serialize)]
pub(crate) struct History {
    start: i64,
    end: i64,
    step: i64,
    pub series: BTreeMap<String, Series>,
}

impl History {
    fn new(now: i64, span: i64, step: i64) -> Self {
        Self {
            start: (now - span) / step * step,
            end: now,
            step,
            series: BTreeMap::new(),
        }
    }

    fn add(&mut self, ts: i64, id: &str, celsius: f32, events: u64) {
        if !(celsius > 0. && celsius < 150.) || ts < self.start || ts > self.end {
            return;
        }
        if !self.series.contains_key(id) {
            let len = ((self.end - self.start) / self.step + 1) as usize;
            self.series.insert(
                id.into(),
                Series {
                    peaks: vec![None; len],
                    ..Default::default()
                },
            );
        }
        let s = self.series.get_mut(id).unwrap();
        let bucket = &mut s.peaks[((ts - self.start) / self.step) as usize];
        *bucket = Some(bucket.unwrap_or_default().max(celsius));
        if s.peak < celsius {
            s.peak = celsius;
            s.peak_at = ts;
        }
        s.last_at = s.last_at.max(ts);
        s.count += 1;
        s.mean += (celsius as f64 - s.mean) / s.count as f64;
        s.events = s.events.saturating_add(events);
        let distance = (ts - (self.end - 300)).abs();
        if distance <= 20 && s.distance.is_none_or(|d| distance < d) {
            s.distance = Some(distance);
            s.five_min_ago = Some(celsius);
        }
    }
}

impl Storage {
    pub(crate) fn query_temperatures(
        &self,
        host: &str,
        range: &str,
        local_sample_secs: u64,
        hot: &[Point],
    ) -> Result<History> {
        let now = Utc::now().timestamp();
        let (span, step) = parse_range(range);
        let since = now - span;
        // A 4 s bucket on a 10 s ARM collector would turn every sample into
        // an isolated dot. Keep actual missed samples visible as gaps.
        let min_step = if host == "local" {
            local_sample_secs.min(span as u64) as i64
        } else {
            15
        };
        let step = step.max(min_step);
        let mut history = History::new(now, span, step);
        for key in shard_keys_between(since, now) {
            let path = self.shard_path(&key);
            if !path.exists() {
                continue;
            }
            let conn = open_sqlite_readonly(&path)?;
            // Old weekly shards contain GPU temperatures but no thermal-specific flags.
            let gpu = if conn
                .prepare("SELECT thermal FROM gpu_points LIMIT 0")
                .is_ok()
            {
                "SELECT ts, 'gpu:' || gpu_index, temp_c, COALESCE(thermal,0) FROM gpu_points"
            } else {
                "SELECT ts, 'gpu:' || gpu_index, temp_c, 0 FROM gpu_points"
            };
            let mut queries = vec![gpu];
            if conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='temperature_points')", [], |r| r.get::<_,bool>(0))? {
                queries.push("SELECT ts, sensor, celsius, events FROM temperature_points");
            }
            for sql in queries {
                let mut stmt = conn.prepare(&format!(
                    "{sql} WHERE host_id=?1 AND ts BETWEEN ?2 AND ?3 ORDER BY ts"
                ))?;
                let mut rows = stmt.query(params![host, since, now])?;
                while let Some(row) = rows.next()? {
                    if let Some(value) = row.get::<_, Option<f32>>(2)? {
                        history.add(row.get(0)?, row.get_ref(1)?.as_str()?, value, row.get(3)?);
                    }
                }
            }
        }
        // A batch can commit while we read. Merge only the unflushed tail for each sensor.
        for p in hot {
            if p.ts >= since && history.series.get(&p.id).is_none_or(|s| p.ts > s.last_at) {
                history.add(p.ts, &p.id, p.celsius, p.events);
            }
        }
        Ok(history)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_gpu_samples_survive_migration_and_do_not_count_power_caps() -> Result<()> {
        let tmp = std::env::temp_dir().join(format!("lumen-legacy-{}", uuid::Uuid::new_v4()));
        let store = Storage::open(&tmp)?;
        let ts = Utc::now().timestamp() - 10;
        let key = super::super::shard_key_for_ts(ts);
        let db = rusqlite::Connection::open(store.shard_path(&key))?;
        db.execute_batch("CREATE TABLE gpu_points(host_id TEXT, ts INTEGER, gpu_index INTEGER, temp_c REAL, throttled INTEGER)")?;
        db.execute("INSERT INTO gpu_points VALUES('node', ?1, 0, 62, 1)", [ts])?;
        drop(db);
        let hot = [
            Point {
                ts,
                id: "gpu:0".into(),
                celsius: 62.,
                events: 0,
            },
            Point {
                ts: ts + 5,
                id: "gpu:0".into(),
                celsius: 66.,
                events: 1,
            },
        ];
        for migrate in [false, true] {
            if migrate {
                drop(store.open_shard(&key)?);
            }
            let h = store.query_temperatures("node", "7d", 2, &hot)?;
            let s = &h.series["gpu:0"];
            assert_eq!((s.mean, s.peak, s.events, s.count), (64., 66., 1, 2));
        }
        drop(store);
        std::fs::remove_dir_all(tmp)?;
        Ok(())
    }

    #[test]
    fn short_range_follows_the_local_sampling_interval() -> Result<()> {
        let tmp = std::env::temp_dir().join(format!("lumen-sampling-{}", uuid::Uuid::new_v4()));
        let store = Storage::open(&tmp)?;
        let start = Utc::now().timestamp() - 60;
        let hot = [0, 10, 30].map(|delta| Point {
            ts: start + delta,
            id: "soc:SoC".into(),
            celsius: 57.,
            events: 0,
        });
        let h = store.query_temperatures("local", "15m", 10, &hot)?;
        assert_eq!(h.step, 10);
        let first = ((start - h.start) / h.step) as usize;
        assert_eq!(
            h.series["soc:SoC"].peaks[first..first + 4],
            [Some(57.), Some(57.), None, Some(57.)]
        );
        assert_eq!(store.query_temperatures("local", "15m", 2, &[])?.step, 4);
        assert_eq!(store.query_temperatures("node", "15m", 10, &[])?.step, 15);
        drop(store);
        std::fs::remove_dir_all(tmp)?;
        Ok(())
    }

    #[test]
    fn history_keeps_gaps_peaks_and_an_independent_five_minute_reference() {
        let mut h = History::new(3600, 3600, 60);
        for (ts, value) in [(3304, 46.), (3311, 78.), (3470, 50.)] {
            h.add(ts, "cpu:1", value, 1);
        }
        let s = &h.series["cpu:1"];
        assert_eq!(s.five_min_ago, Some(46.));
        assert_eq!(s.peaks[55], Some(78.));
        assert_eq!(s.peaks[56], None);
        assert_eq!(s.peak_at, 3311);
        assert_eq!(s.mean, 58.);
        assert_eq!(s.events, 3);
        assert_eq!(counter_delta(Some(10), None), 0);
        assert_eq!(counter_delta(Some(1), Some(10)), 0);
        assert_eq!(counter_delta(Some(17), Some(10)), 7);
    }
}
