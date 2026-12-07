//! Lightweight alert rule evaluator with breach-duration hysteresis, recovery events,
//! and asynchronous JSON webhook delivery.

use crate::storage::Storage;
use chrono::Utc;
use lumen_core::{AlertEvent, AlertRule, HostSnapshot};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tracing::warn;

struct RuleState {
    breach_since: Option<Instant>,
    firing: bool,
}

pub struct AlertEngine {
    states: Mutex<HashMap<(String, String), RuleState>>,
    http: reqwest::Client,
}

impl AlertEngine {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .expect("alert http client");
        Self {
            states: Mutex::new(HashMap::new()),
            http,
        }
    }

    pub fn evaluate(&self, snap: &HostSnapshot, rules: &[AlertRule], storage: &Storage) -> Vec<AlertEvent> {
        let mut emitted = Vec::new();
        let now = Instant::now();
        let now_ts = Utc::now().timestamp();
        let mut map = self.states.lock().expect("alert state lock");

        for rule in rules {
            if !rule.enabled {
                continue;
            }
            if rule.host_id != "*" && rule.host_id != snap.host_id {
                continue;
            }
            let Some(value) = extract_metric(snap, &rule.metric) else {
                continue;
            };
            let key = (rule.id.clone(), snap.host_id.clone());
            let st = map.entry(key).or_insert(RuleState {
                breach_since: None,
                firing: false,
            });

            if value >= rule.threshold {
                let start = *st.breach_since.get_or_insert(now);
                if !st.firing && now.duration_since(start) >= Duration::from_secs(rule.duration_s as u64) {
                    st.firing = true;
                    let mut ev = AlertEvent {
                        id: 0,
                        rule_id: rule.id.clone(),
                        rule_name: rule.name.clone(),
                        host_id: snap.host_id.clone(),
                        severity: "crit".into(),
                        value: (value * 10.0).round() / 10.0,
                        threshold: rule.threshold,
                        message: format!(
                            "[{}] {} reached {:.1} (threshold {:.1})",
                            snap.hostname, rule.metric, value, rule.threshold
                        ),
                        ts: now_ts,
                    };
                    if let Ok(id) = storage.insert_alert_event(&ev) {
                        ev.id = id;
                    }
                    if let Some(url) = &rule.webhook_url {
                        self.fire_webhook(url.clone(), ev.clone());
                    }
                    emitted.push(ev);
                }
            } else {
                st.breach_since = None;
                if st.firing {
                    st.firing = false;
                    let mut ev = AlertEvent {
                        id: 0,
                        rule_id: rule.id.clone(),
                        rule_name: rule.name.clone(),
                        host_id: snap.host_id.clone(),
                        severity: "resolved".into(),
                        value: (value * 10.0).round() / 10.0,
                        threshold: rule.threshold,
                        message: format!(
                            "[{}] {} recovered to {:.1}",
                            snap.hostname, rule.metric, value
                        ),
                        ts: now_ts,
                    };
                    if let Ok(id) = storage.insert_alert_event(&ev) {
                        ev.id = id;
                    }
                    if let Some(url) = &rule.webhook_url {
                        self.fire_webhook(url.clone(), ev.clone());
                    }
                    emitted.push(ev);
                }
            }
        }
        emitted
    }

    fn fire_webhook(&self, url: String, ev: AlertEvent) {
        let client = self.http.clone();
        tokio::spawn(async move {
            let body = serde_json::json!({
                "text": ev.message,
                "content": ev.message,
                "event": ev,
            });
            if let Err(err) = client.post(&url).json(&body).send().await {
                warn!(%url, %err, "Alert webhook delivery failed");
            }
        });
    }
}

fn extract_metric(snap: &HostSnapshot, metric: &str) -> Option<f32> {
    match metric {
        "cpu_pct" => Some(snap.cpu.usage_pct),
        "mem_pct" => Some(snap.memory.used_pct),
        "gpu_temp_c" => snap.gpus.iter().filter_map(|g| g.temp_c).reduce(f32::max),
        "gpu_util_pct" => snap.gpus.iter().filter_map(|g| g.util_pct).reduce(f32::max),
        "vram_pct" => snap
            .gpus
            .iter()
            .filter(|g| g.vram_total_mb > 0.0)
            .map(|g| (g.vram_used_mb / g.vram_total_mb) * 100.0)
            .reduce(f32::max),
        "disk_pct" => snap.disks.iter().map(|d| d.used_pct).reduce(f32::max),
        _ => None,
    }
}
