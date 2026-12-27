//! Feishu shows the card title alone in notification previews. Keep the host
//! and state there, with just the supporting details in the body.
use chrono::{DateTime, Local};
use lumen_core::AlertEvent;

pub(super) struct Notice {
    pub event: AlertEvent,
    pub(super) host: String,
}

impl Notice {
    pub fn new(event: AlertEvent, name: Option<String>) -> Self {
        let fallback = if event.host_id == "local" {
            "本机"
        } else {
            // A queued event can outlive its SSH alias. Keep the internal ID
            // for routing and history, but never use its namespace in chat.
            event
                .host_id
                .strip_prefix(crate::ssh_sync::ID_PREFIX)
                .filter(|alias| !alias.is_empty())
                .unwrap_or(&event.host_id)
        };
        let host = line(
            name.as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(fallback),
        );
        Self { event, host }
    }
}

fn line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let head: String = s.chars().take(max - 5).collect();
    let tail: String = s.chars().skip(s.chars().count() - 4).collect();
    format!("{head}…{tail}")
}

fn elapsed(seconds: i64) -> String {
    let s = seconds.max(0);
    let (days, hours, minutes, secs) = (s / 86400, s / 3600 % 24, s / 60 % 60, s % 60);
    match s {
        0..60 => format!("{secs} 秒"),
        60..3600 if secs == 0 => format!("{minutes} 分钟"),
        60..3600 => format!("{minutes} 分 {secs} 秒"),
        3600..86400 if minutes == 0 => format!("{hours} 小时"),
        3600..86400 => format!("{hours} 小时 {minutes} 分钟"),
        _ if hours == 0 => format!("{days} 天"),
        _ => format!("{days} 天 {hours} 小时"),
    }
}

fn local(ts: i64) -> DateTime<Local> {
    DateTime::from_timestamp(ts, 0)
        .unwrap_or_default()
        .with_timezone(&Local)
}

fn clock(ts: i64, now: i64) -> String {
    let time = local(ts);
    let format = if time.date_naive() == local(now).date_naive() {
        "%H:%M:%S"
    } else {
        "%m-%d %H:%M:%S"
    };
    time.format(format).to_string()
}

fn interval(e: &AlertEvent, now: i64) -> String {
    if e.started_at <= 0 || e.started_at >= e.ts {
        return clock(e.ts, now);
    }
    format!("{}–{}", clock(e.started_at, now), clock(e.ts, now))
}

// Preserve renamed rules and distinguish a host which never connected.
pub(super) fn connection(e: &AlertEvent) -> bool {
    crate::profiles::base_id(&e.rule_id) == "builtin-offline"
        && matches!(e.rule_name.as_str(), "主机失联" | "主机重新上线")
        && !e.message.contains("尚未建立联系")
}

fn connectivity(notices: &[Notice], reminder: bool, now: i64) -> (String, String) {
    let first = &notices[0].event;
    let resolved = first.severity == "resolved";
    let names = notices
        .iter()
        .map(|n| n.host.as_str())
        .collect::<Vec<_>>()
        .join("、");
    let compact = names.chars().count() <= 18 && notices.len() <= 2;
    let who = if compact {
        format!("{names} ")
    } else if notices.len() == 1 {
        format!("{} ", shorten(&names, 18))
    } else {
        format!(
            "{} 等 {} 台主机",
            shorten(&notices[0].host, 12),
            notices.len()
        )
    };
    let end = if reminder { now } else { first.ts };
    let same_start = notices
        .iter()
        .all(|n| n.event.started_at == first.started_at);
    let duration = elapsed(end - first.started_at);
    let title = match (same_start, resolved, reminder) {
        (true, true, _) => format!("{who}已恢复，离线了 {duration}"),
        (true, false, true) => format!("{who}已失联 {duration}，仍未恢复"),
        (true, false, false) => format!("{who}失联 {duration}"),
        (false, true, _) => format!("{who}已恢复"),
        (false, false, true) => format!("{who}仍未恢复"),
        (false, false, false) => format!("{who}失联"),
    };
    let probe = &first.subject;
    let mut lines = Vec::new();
    if !same_start {
        for n in notices {
            lines.push(format!(
                "{} 从 {} 起失联 {}",
                n.host,
                clock(n.event.started_at, now),
                elapsed(end - n.event.started_at)
            ));
        }
    } else if !compact {
        lines.push(names);
    }
    lines.push(if resolved && same_start {
        format!(
            "{probe} 连续两次响应正常，失联时段 {}",
            interval(first, now)
        )
    } else if resolved {
        format!("{} {probe} 连续两次响应正常", clock(end, now))
    } else {
        format!("{} {probe} 未响应", clock(end, now))
    });
    (title, lines.join("\n"))
}

pub(super) fn chat(
    notices: &[Notice],
    channel: &str,
    reminder: bool,
    now: i64,
) -> (String, String) {
    let Some(n) = notices.first() else {
        return (
            format!("{} 测试通知", line(channel)),
            format!("{} 通知发送成功", clock(now, now)),
        );
    };
    let e = &n.event;
    if connection(e) {
        return connectivity(notices, reminder, now);
    }

    let resolved = e.severity == "resolved";
    let host = shorten(&n.host, 18);
    let resource = line(&e.subject);
    let rule = line(&e.rule_name);
    let msg = line(&e.message);
    let rule_id = crate::profiles::base_id(&e.rule_id);
    let preset = crate::alerts::PRESETS
        .iter()
        .find(|(key, name, ..)| rule_id.strip_prefix("builtin-") == Some(*key) && rule == *name);
    let metric = match preset.map(|p| p.0) {
        Some("gpu_temp_c") => Some(("温度", "°C")),
        Some("gpu_util_pct") => Some(("利用率", "%")),
        Some("vram_pct") => Some(("显存使用率", "%")),
        Some("mem_pct") => Some(("内存使用率", "%")),
        Some("cpu_pct") => Some(("CPU 使用率", "%")),
        Some("disk_pct") => Some(("磁盘占用", "%")),
        Some("disk_latency") => Some(("磁盘延迟", "ms")),
        _ => None,
    };
    if let Some((name, unit)) = metric {
        let target = format!("{} {name}", shorten(&resource, 14))
            .trim()
            .to_string();
        let current = format!(
            "{}{}",
            format!("{:.1}", e.value).trim_end_matches(".0"),
            unit
        );
        let title = if resolved {
            format!("{host} {target}已恢复至 {current}")
        } else if reminder {
            format!(
                "{host} {target}已超标 {}，仍未恢复",
                elapsed(now - e.started_at)
            )
        } else {
            format!("{host} {target}已达 {current}")
        };
        let mut details = Vec::new();
        if host != n.host {
            details.push(n.host.clone());
        }
        if !target.contains(&resource) {
            details.push(resource);
        }
        let threshold = format!("阈值 {}{unit}", e.threshold);
        details.push(if resolved {
            format!(
                "{} 达到{threshold}，持续了 {}",
                interval(e, now),
                elapsed(e.ts - e.started_at)
            )
        } else if reminder {
            format!("{} 触发时为 {current}，{threshold}", clock(e.ts, now))
        } else {
            format!("{} 触发告警，{threshold}", clock(e.ts, now))
        });
        return (title, details.join("\n"));
    }
    let (signal, mut detail) = match (rule_id, rule.as_str()) {
        ("builtin-collection", "采集异常") => {
            let (title, status) = msg.split_once('，').unwrap_or((&msg, ""));
            (
                title.trim_end_matches("已恢复").to_owned(),
                status.to_owned(),
            )
        }
        ("builtin-kernel_event", "Linux 内核异常") => {
            let (title, count) = msg.split_once(" · ").unwrap_or((&msg, ""));
            (title.to_owned(), count.to_owned())
        }
        ("builtin-offline", "主机失联") => {
            (format!("{resource} 尚未连接"), "请检查连接配置".into())
        }
        _ => {
            let repeats_rule = msg.split_once(" · ").is_some_and(|(source, status)| {
                source == resource && (status == rule || status == "已恢复")
            });
            let title = if !resource.is_empty()
                && !rule.contains(&resource)
                && resource.chars().count() <= 14
            {
                format!("{resource} {rule}")
            } else {
                rule
            };
            let detail = if repeats_rule || msg == title {
                if title.contains(&resource) {
                    String::new()
                } else {
                    resource
                }
            } else if !title.contains(&resource) && !msg.contains(&resource) {
                format!("{resource}\n{msg}")
            } else {
                msg
            };
            (title, detail)
        }
    };
    // Event descriptions may still use the separator in the event log and Webhook.
    let signal = signal.replace(" · ", "，");
    let brief = shorten(&signal, 24);
    let title = if resolved {
        format!(
            "{host} 已恢复，{brief}持续了 {}",
            elapsed(e.ts - e.started_at)
        )
    } else if reminder {
        format!(
            "{host} {brief}已持续 {}，仍未恢复",
            elapsed(now - e.started_at)
        )
    } else {
        format!("{host} {brief}")
    };
    let mut parts = Vec::new();
    if host != n.host {
        parts.push(n.host.clone());
    }
    if brief != signal {
        parts.push(signal);
    }
    if !detail.is_empty() {
        if reminder {
            detail = format!("触发时 {detail}");
        }
        parts.push(detail.replace(" · ", "，"));
    }
    parts.push(if resolved {
        interval(e, now)
    } else {
        clock(e.ts, now)
    });
    (title, parts.join("\n"))
}
