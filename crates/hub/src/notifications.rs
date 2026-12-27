//! Server-side notification channels. Public settings never contain bot credentials.
use crate::{AppState, storage::Storage};
use anyhow::Result;
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{Local, Utc};
use lumen_core::{AlertEvent, AlertRule};
use reqwest::{Client, Url};
use ring::hmac;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

mod message;
use message::Notice;

type Api = Result<Json<Value>, (StatusCode, Json<Value>)>;
fn error(code: &str) -> (StatusCode, Json<Value>) {
    (StatusCode::BAD_REQUEST, Json(json!({"error":code})))
}

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Feishu,
    Telegram,
    Webhook,
}

#[derive(Deserialize, Serialize, Clone)]
struct Channel {
    #[serde(default)]
    id: String,
    name: String,
    kind: Kind,
    #[serde(default)]
    chat_id: String,
    #[serde(default)]
    thread_id: Option<i64>,
    host_id: String,
    critical_only: bool,
    resolved: bool,
    #[serde(default)]
    remind: bool,
    enabled: bool,
    #[serde(default)]
    signed: bool,
}

#[derive(Deserialize, Serialize, Default)]
struct Credentials {
    #[serde(default)]
    endpoint: String, // Telegram token or webhook URL
    #[serde(default)]
    secret: String,
}

#[derive(Deserialize)]
pub struct Input {
    #[serde(flatten)]
    channel: Channel,
    #[serde(default)]
    endpoint: String,
    #[serde(default)]
    secret: String,
}

#[cfg(windows)]
fn protect(mut bytes: Vec<u8>, encrypt: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into()?,
        pbData: bytes.as_mut_ptr(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: input owns the full buffer during the call. DPAPI allocates the
    // output with LocalAlloc and we copy it before releasing it exactly once.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let out = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(out)
    }
}
#[cfg(not(windows))]
fn protect(bytes: Vec<u8>, _: bool) -> Result<Vec<u8>> {
    Ok(bytes)
}

fn channels(db: &Storage) -> Result<Vec<Channel>> {
    let conn = db.meta.lock().unwrap();
    let mut stmt = conn.prepare("SELECT settings FROM notification_channels ORDER BY rowid")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    rows.map(|s| Ok(serde_json::from_str(&s?)?)).collect()
}

fn credentials(db: &Storage, id: &str) -> Result<Credentials> {
    let raw = db.meta.lock().unwrap().query_row(
        "SELECT credentials FROM notification_channels WHERE id=?",
        [id],
        |r| r.get(0),
    )?;
    unseal(raw)
}

fn unseal(raw: Vec<u8>) -> Result<Credentials> {
    Ok(serde_json::from_slice(&protect(raw, false)?)?)
}

pub async fn list(State(st): State<Arc<AppState>>) -> Api {
    let config = channels(&st.storage).map_err(|_| error("storage"))?;
    let conn = st.storage.meta.lock().unwrap();
    let mut stmt=conn.prepare("SELECT id,channel_id,channel_name,title,result,ts,host_ids FROM notification_log ORDER BY id DESC LIMIT 100")
        .map_err(|_|error("storage"))?;
    let log = stmt
        .query_map([], |r| {
            Ok(json!({
                "id":r.get::<_,i64>(0)?, "channel_id":r.get::<_,String>(1)?,
                "name":r.get::<_,String>(2)?, "title":r.get::<_,String>(3)?,
                "result":r.get::<_,String>(4)?,"ts":r.get::<_,i64>(5)?,
                "hosts":serde_json::from_str::<Vec<String>>(&r.get::<_,String>(6)?).unwrap_or_default()
            }))
        })
        .map_err(|_| error("storage"))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| error("storage"))?;
    let waiting: i64 = conn
        .query_row(
            "SELECT count(*) FROM notification_queue WHERE attempts>0",
            [],
            |r| r.get(0),
        )
        .map_err(|_| error("storage"))?;
    let mutes = list_mutes(&conn).map_err(|_| error("storage"))?;
    Ok(Json(
        json!({"channels":config,"log":log,"protected":cfg!(windows),"retrying":waiting,"mutes":mutes}),
    ))
}

// Notification policy belongs to the delivery profile, independently of where
// the alert rule came from. '*' mutes the whole profile. A rule and its host
// copies share the same stable key, even after their thresholds are edited.
fn list_mutes(db: &rusqlite::Connection) -> Result<Vec<Value>> {
    let mut query = db.prepare("SELECT host_id,rule_key FROM notification_mutes")?;
    let rows = query.query_map([], |r| {
        Ok(json!({"host_id":r.get::<_,String>(0)?,"key":r.get::<_,String>(1)?}))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[derive(Deserialize)]
pub struct DeliverySetting {
    host_id: String,
    rule_id: Option<String>,
    enabled: bool,
}

pub async fn set_delivery(
    State(st): State<Arc<AppState>>,
    Json(setting): Json<DeliverySetting>,
) -> Api {
    apply_delivery(&st.storage, &setting).map_err(|_| error("invalid"))?;
    Ok(Json(json!({"ok":true})))
}

fn apply_delivery(storage: &Storage, setting: &DeliverySetting) -> Result<()> {
    use crate::profiles::{base_id, owner};
    let mut db = storage.meta.lock().unwrap();
    let tx = db.transaction()?;
    let host = setting.host_id.as_str();
    anyhow::ensure!(
        owner(&tx, host, "notifications")? == host,
        "inherited profile"
    );
    let key = if let Some(id) = setting.rule_id.as_deref() {
        let scope = owner(&tx, host, "rules")?;
        tx.query_row(
            "SELECT 1 FROM alert_rules WHERE id=? AND host_id=?",
            params![id, scope],
            |_| Ok(()),
        )?;
        base_id(id)
    } else {
        "*"
    };
    if setting.enabled {
        tx.execute(
            "DELETE FROM notification_mutes WHERE host_id=? AND rule_key=?",
            params![host, key],
        )?;
    } else {
        tx.execute(
            "INSERT OR IGNORE INTO notification_mutes(host_id,rule_key) VALUES(?,?)",
            params![host, key],
        )?;
        // Cancel only this destination profile's retries and reminders. Do not
        // touch alert_events, including open incidents and their recovery state.
        tx.execute(
            "DELETE FROM notification_queue WHERE channel_id IN
              (SELECT id FROM notification_channels WHERE json_extract(settings,'$.host_id')=?1)
            AND (?2='*' OR event_id IN (SELECT id FROM alert_events
              WHERE substr(rule_id,1,instr(rule_id||'@','@')-1)=?2))",
            params![host, key],
        )?;
    }
    tx.commit()?;
    Ok(())
}

fn delivery_owner<'a>(db: &rusqlite::Connection, event: &'a AlertEvent) -> Result<Option<&'a str>> {
    let scope = crate::profiles::owner(db, &event.host_id, "notifications")?;
    let muted: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM notification_mutes WHERE host_id=? AND rule_key IN ('*',?))",
        params![scope, crate::profiles::base_id(&event.rule_id)],
        |r| r.get(0),
    )?;
    Ok((!muted).then_some(scope))
}

fn valid_token(token: &str) -> bool {
    token.split_once(':').is_some_and(|(id, key)| {
        !id.is_empty()
            && id.bytes().all(|b| b.is_ascii_digit())
            && key.len() >= 16
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    })
}
pub fn valid_url(endpoint: &str, feishu: bool) -> bool {
    let Ok(url) = Url::parse(endpoint) else {
        return false;
    };
    if !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    if !feishu {
        return matches!(url.scheme(), "http" | "https");
    }
    url.scheme() == "https"
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some("open.feishu.cn" | "open.larksuite.com")
        )
        && url
            .path()
            .strip_prefix("/open-apis/bot/v2/hook/")
            .is_some_and(|id| {
                !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
}

pub async fn save(State(st): State<Arc<AppState>>, Json(input): Json<Input>) -> Api {
    let mut c = input.channel;
    c.name = c.name.trim().into();
    c.chat_id = c.chat_id.trim().into();
    if c.name.is_empty()
        || c.name.len() > 160
        || c.host_id.is_empty()
        || c.name.contains(['\n', '\r'])
    {
        return Err(error("invalid"));
    }
    let mut keys = Credentials {
        endpoint: input.endpoint.trim().into(),
        secret: input.secret.trim().into(),
    };
    let creating = c.id.is_empty();
    if creating {
        c.id = uuid::Uuid::new_v4().to_string();
    } else {
        let prior = channels(&st.storage)
            .map_err(|_| error("storage"))?
            .into_iter()
            .find(|v| v.id == c.id && v.kind == c.kind && v.host_id == c.host_id)
            .ok_or_else(|| error("missing"))?;
        if keys.endpoint.is_empty() || (c.signed && prior.signed && keys.secret.is_empty()) {
            let old = credentials(&st.storage, &c.id).map_err(|_| error("credentials"))?;
            if keys.endpoint.is_empty() {
                keys.endpoint = old.endpoint
            }
            if c.signed && keys.secret.is_empty() {
                keys.secret = old.secret
            }
        }
    }
    c.signed = c.kind == Kind::Feishu && c.signed;
    if !c.signed {
        keys.secret.clear()
    }
    if c.signed && keys.secret.is_empty() {
        return Err(error("signature"));
    }
    if keys.endpoint.len() > 4096 || keys.secret.len() > 1024 {
        return Err(error("invalid"));
    }
    if c.kind == Kind::Telegram {
        if !valid_token(&keys.endpoint) {
            return Err(error("token"));
        }
        let username = c.chat_id.strip_prefix('@').is_some_and(|s| {
            s.len() > 1 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        });
        if !(username || c.chat_id.parse::<i64>().is_ok_and(|n| n != 0))
            || c.thread_id.is_some_and(|id| id <= 0)
        {
            return Err(error("chat"));
        }
    } else {
        c.chat_id.clear();
        c.thread_id = None;
        if !valid_url(&keys.endpoint, c.kind == Kind::Feishu) {
            return Err(error("url"));
        }
    }
    let bytes =
        protect(serde_json::to_vec(&keys).unwrap(), true).map_err(|_| error("credentials"))?;
    if creating && c.host_id != "*" {
        st.alerts
            .switch_profile(&c.host_id, "notifications", true)
            .map_err(|_| error("storage"))?;
    }
    let mut conn = st.storage.meta.lock().unwrap();
    let tx = conn.transaction().map_err(|_| error("storage"))?;
    // Never send a queued alert to a replacement destination.
    tx.execute("DELETE FROM notification_queue WHERE channel_id=?", [&c.id])
        .map_err(|_| error("storage"))?;
    tx.execute(
        "INSERT INTO notification_channels(id,settings,credentials) VALUES(?,?,?) ON CONFLICT(id)
         DO UPDATE SET settings=excluded.settings,credentials=excluded.credentials",
        params![c.id, serde_json::to_string(&c).unwrap(), bytes],
    )
    .map_err(|_| error("storage"))?;
    tx.commit().map_err(|_| error("storage"))?;
    Ok(Json(json!(c)))
}

pub async fn remove(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> Api {
    let mut conn = st.storage.meta.lock().unwrap();
    let tx = conn.transaction().map_err(|_| error("storage"))?;
    tx.execute("DELETE FROM notification_queue WHERE channel_id=?", [&id])
        .map_err(|_| error("storage"))?;
    tx.execute("DELETE FROM notification_channels WHERE id=?", [id])
        .map_err(|_| error("storage"))?;
    tx.commit().map_err(|_| error("storage"))?;
    Ok(Json(json!({"ok":true})))
}

#[derive(Deserialize)]
pub struct Lookup {
    token: String,
}
pub async fn chats(State(st): State<Arc<AppState>>, Json(input): Json<Lookup>) -> Api {
    let token = input.token.trim();
    if !valid_token(token) {
        return Err(error("token"));
    }
    // No offset, no acknowledgment, no changes to webhooks. Don't forward messages.
    let response = st
        .alerts
        .http
        .post(format!("https://api.telegram.org/bot{token}/getUpdates"))
        .json(&json!({"timeout":0,"limit":30}))
        .send()
        .await
        .map_err(|_| error("network"))?;
    let body: Value = response.json().await.map_err(|_| error("response"))?;
    if body["ok"] != true {
        return Err(error(match body["error_code"].as_i64() {
            Some(409) => "conflict",
            Some(401 | 404) => "token",
            _ => "response",
        }));
    }
    Ok(Json(json!({"chats":chat_choices(&body["result"])})))
}

// Return just enough to recognize a destination. Never return or store message bodies.
fn chat_choices(updates: &Value) -> Vec<Value> {
    let mut choices = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for update in updates.as_array().into_iter().flatten().rev() {
        for field in ["message", "channel_post", "my_chat_member"] {
            let message = &update[field];
            let chat = &message["chat"];
            let Some(id) = chat["id"].as_i64() else {
                continue;
            };
            let topic = message["message_thread_id"]
                .as_i64()
                .filter(|n| *n > 0 && message["is_topic_message"] == true);
            if seen.insert((id, topic)) {
                choices.push(json!({
                    "id": id.to_string(),
                    "type": chat["type"],
                    "name": chat["title"].as_str().or_else(|| chat["first_name"].as_str()),
                    "thread_id": topic,
                }));
            }
        }
    }
    choices
}

fn payload(
    c: &Channel,
    keys: &Credentials,
    notices: &[Notice],
    reminder: bool,
    now: i64,
) -> (String, Value, String) {
    let event = notices.first().map(|n| &n.event);
    let (label, color) = match event.map(|e| e.severity.as_str()) {
        Some("crit") => ("严重", "red"),
        Some("warn") => ("警告", "orange"),
        Some(_) => ("已恢复", "green"),
        None => ("测试", "blue"),
    };
    let (title, detail) = if c.kind == Kind::Webhook {
        // Workflows may depend on the existing text as well as the event object.
        let title = format!(
            "Lumen · {label} · {}",
            event.map_or("通知渠道测试", |e| &e.rule_name)
        );
        let when = chrono::DateTime::<Utc>::from_timestamp(event.map_or(now, |e| e.ts), 0)
            .unwrap_or_default()
            .with_timezone(&Local)
            .format("%Y-%m-%d %H:%M:%S %:z");
        let mut detail = if let Some(ev) = event {
            let mut msg = format!("主机  {}", ev.host_id);
            if !ev.subject.is_empty() && !ev.message.contains(&ev.subject) {
                msg.push_str(&format!("  /  {}", ev.subject))
            }
            msg.push_str(&format!("\n{}", ev.message));
            if ev.severity == "resolved" {
                msg.push_str(&format!("\n持续  {} 秒", (ev.ts - ev.started_at).max(0)))
            }
            msg
        } else {
            format!("渠道  {}\n收到此消息表示测试发送成功。", c.name)
        };
        detail.push_str(&format!("\n时间  {when}"));
        (title, detail)
    } else {
        message::chat(notices, &c.name, reminder, now)
    };
    // Telegram has no card color to indicate severity.
    let text = if c.kind == Kind::Telegram && matches!(color, "red" | "orange") {
        format!("{title}\n{label}　{detail}")
    } else {
        format!("{title}\n{detail}")
    };
    let (url, body) = match c.kind {
        Kind::Feishu => {
            let mut body = json!({"msg_type":"interactive","card":{
                "header":{"template":color,"title":{"tag":"plain_text","content":title}},
                "elements":[{"tag":"div","text":{"tag":"plain_text","content":detail}}]
            }});
            if c.signed {
                let key = hmac::Key::new(
                    hmac::HMAC_SHA256,
                    format!("{now}\n{}", keys.secret).as_bytes(),
                );
                body["timestamp"] = json!(now.to_string());
                body["sign"] = json!(STANDARD.encode(hmac::sign(&key, b"").as_ref()));
            }
            (keys.endpoint.clone(), body)
        }
        Kind::Telegram => {
            let mut body = json!({"chat_id":c.chat_id,"text":text.chars().take(4000).collect::<String>(),"link_preview_options":{"is_disabled":true}});
            if let Some(id) = c.thread_id {
                body["message_thread_id"] = json!(id)
            }
            (
                format!("https://api.telegram.org/bot{}/sendMessage", keys.endpoint),
                body,
            )
        }
        Kind::Webhook => (
            keys.endpoint.clone(),
            json!({"text":text,"content":text,"event":event}),
        ),
    };
    (url, body, title)
}

fn receipt(kind: Kind, status: u16, data: &Value) -> String {
    if status == 429 {
        return "rate".into();
    }
    if kind == Kind::Telegram {
        if status == 401 || status == 404 {
            return "token".into();
        }
        if status == 403 || status == 400 {
            return "chat".into();
        }
    }
    if !(200..300).contains(&status) {
        return format!("HTTP {status}");
    }
    match kind {
        Kind::Webhook => "ok".into(),
        Kind::Telegram if data["ok"] == true => "ok".into(),
        Kind::Telegram => "response".into(),
        Kind::Feishu => match data["code"]
            .as_i64()
            .or_else(|| data["StatusCode"].as_i64())
        {
            Some(0) => "ok".into(),
            Some(19021) => "signature".into(),
            Some(19024) => "keyword".into(),
            Some(19022) => "allowlist".into(),
            Some(11232) => "rate".into(),
            Some(code) => format!("Feishu {code}"),
            None => "response".into(),
        },
    }
}

async fn post(client: &Client, kind: Kind, url: &str, body: &Value) -> String {
    let response = match client.post(url).json(body).send().await {
        Ok(r) => r,
        Err(err) => {
            return if err.is_timeout() {
                "timeout"
            } else {
                "network"
            }
            .into();
        }
    };
    let status = response.status().as_u16();
    let data = if kind == Kind::Webhook {
        Value::Null
    } else {
        response.json().await.unwrap_or(Value::Null)
    };
    receipt(kind, status, &data)
}

async fn deliver(
    db: &Storage,
    client: &Client,
    c: &Channel,
    keys: Result<Credentials>,
    notices: &[Notice],
    reminder: bool,
) -> String {
    let now = Utc::now().timestamp();
    let (title, result) = match keys {
        Ok(keys) => {
            let (url, body, title) = payload(c, &keys, notices, reminder, now);
            let result = post(client, c.kind, &url, &body).await;
            (title, result)
        }
        Err(_) => ("Lumen".into(), "credentials".into()),
    };
    // Only store locally generated diagnostics. Provider bodies and transport errors
    // can include the complete URL, a token, or private chat contents.
    let title = match notices.first() {
        Some(n) if c.kind == Kind::Webhook => {
            format!("{title} · {}", n.event.host_id)
        }
        Some(n) if result == "credentials" => format!("{title} {}", n.host),
        _ => title,
    };
    let conn = db.meta.lock().unwrap();
    let hosts = if notices.is_empty() {
        vec![&c.host_id]
    } else {
        notices.iter().map(|n| &n.event.host_id).collect()
    };
    if conn.execute("INSERT INTO notification_log(channel_id,channel_name,title,result,ts,host_ids) VALUES(?,?,?,?,?,?)",
        params![c.id,c.name,title,result,now,json!(hosts).to_string()]).is_err(){tracing::warn!("Cannot write notification log")}
    let _ = conn.execute(
        "DELETE FROM notification_log WHERE id <= (SELECT max(id) FROM notification_log)-500",
        [],
    );
    result
}

pub async fn test(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> Api {
    let c = channels(&st.storage)
        .map_err(|_| error("storage"))?
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| error("missing"))?;
    let result = deliver(
        &st.storage,
        &st.alerts.http,
        &c,
        credentials(&st.storage, &c.id),
        &[],
        false,
    )
    .await;
    Ok(Json(json!({"result":result})))
}

fn matches(c: &Channel, owner: &str, r: &AlertRule, e: &AlertEvent) -> bool {
    c.enabled
        && c.host_id == owner
        && (!c.critical_only || r.severity == "crit")
        && (e.severity != "resolved" || c.resolved)
}

pub fn dispatch_legacy(storage: &Storage, client: &Client, rule: &AlertRule, event: &AlertEvent) {
    // Existing per-rule webhooks retain their original payload.
    if let Some(url) = rule.webhook_url.clone() {
        // Per-host routing must also be able to mute older rule-bound webhooks.
        if !matches!(
            delivery_owner(&storage.meta.lock().unwrap(), event),
            Ok(Some("*"))
        ) {
            return;
        }
        let client = client.clone();
        let body = json!({"text":event.message,"content":event.message,"event":event});
        tokio::spawn(async move {
            if post(&client, Kind::Webhook, &url, &body).await != "ok" {
                tracing::warn!("Legacy alert webhook failed")
            }
        });
    }
}

/// Persist intent in the same transaction as the incident. Secrets stay in the
/// channel row. In particular the queue contains no webhook URLs or tokens.
pub(crate) fn enqueue(
    tx: &rusqlite::Transaction<'_>,
    event: &AlertEvent,
    rule: &AlertRule,
    id: i64,
) -> Result<()> {
    let Some(owner) = delivery_owner(tx, event)? else {
        return Ok(());
    };
    let mut stmt = tx.prepare("SELECT settings FROM notification_channels")?;
    for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
        let Ok(c) = serde_json::from_str::<Channel>(&row?) else {
            continue;
        };
        if matches(&c, owner, rule, event) {
            // Close the current second before dispatching simultaneous host transitions.
            let due = if c.kind == Kind::Feishu && message::connection(event) {
                event.ts + 1
            } else {
                Utc::now().timestamp()
            };
            tx.execute(
                "INSERT INTO notification_queue(channel_id,event_id,due) VALUES(?,?,?)",
                params![c.id, id, due],
            )?;
        }
    }
    Ok(())
}

struct Pending {
    channel: Channel,
    sealed: Vec<u8>,
    notices: Vec<Notice>,
    attempts: usize,
    reminder: bool,
}

impl Pending {
    fn accepts(&self, channel_id: &str, next: &Notice, attempts: usize, reminder: bool) -> bool {
        let first = &self.notices[0].event;
        let e = &next.event;
        self.channel.kind == Kind::Feishu
            && self.channel.id == channel_id
            && self.attempts == attempts
            && self.reminder == reminder
            && message::connection(first)
            && message::connection(e)
            && first.rule_id == e.rule_id
            && first.severity == e.severity
            && first.subject == e.subject
            && first.ts == e.ts
            && !self.notices.iter().any(|n| n.event.host_id == e.host_id)
    }
}

fn pending_with_names(
    db: &Storage,
    now: i64,
    synced_name: impl Fn(&str) -> Option<String>,
) -> Result<Vec<Pending>> {
    let conn = db.meta.lock().unwrap();
    // Cancel delayed reminders on recovery or when a rule is disabled.
    conn.execute(
        "DELETE FROM notification_queue WHERE reminder=1 AND event_id NOT IN
        (SELECT id FROM alert_events WHERE active=1)",
        [],
    )?;
    let mut stmt=conn.prepare(
        "SELECT e.id,e.rule_id,e.rule_name,e.host_id,e.severity,e.value,e.threshold,e.message,e.ts,
                e.subject,e.started_at,e.one_shot,c.settings,c.credentials,q.attempts,q.reminder,h.name
         FROM notification_queue q JOIN notification_channels c ON c.id=q.channel_id
         JOIN alert_events e ON e.id=q.event_id
         LEFT JOIN hosts h ON h.id=e.host_id
         WHERE q.due<=? AND NOT EXISTS (
            SELECT 1 FROM notification_queue older JOIN alert_events prior ON prior.id=older.event_id
            WHERE older.channel_id=q.channel_id AND older.event_id<q.event_id AND older.reminder=0
              AND prior.rule_id=e.rule_id AND prior.host_id=e.host_id AND prior.subject=e.subject
         ) ORDER BY q.due, q.event_id LIMIT 12")?;
    let mut rows = stmt.query([now])?;
    let mut jobs: Vec<Pending> = Vec::new();
    while let Some(row) = rows.next()? {
        let Ok(channel) = serde_json::from_str::<Channel>(&row.get::<_, String>(12)?) else {
            continue;
        };
        if channel.enabled {
            let event = Storage::read_alert(row)?;
            // SSH config aliases live in memory, outside the hosts table.
            let name = row
                .get::<_, Option<String>>(16)?
                .filter(|s| !s.trim().is_empty())
                .or_else(|| synced_name(&event.host_id));
            let notice = Notice::new(event, name);
            let attempts = row.get(14)?;
            let reminder = row.get(15)?;
            if let Some(job) = jobs
                .iter_mut()
                .find(|job| job.accepts(&channel.id, &notice, attempts, reminder))
            {
                job.notices.push(notice);
                continue;
            }
            jobs.push(Pending {
                channel,
                sealed: row.get(13)?,
                notices: vec![notice],
                attempts,
                reminder,
            });
        }
    }
    Ok(jobs)
}

fn retry_delay(result: &str, attempt: usize) -> Option<i64> {
    let transient = matches!(result, "timeout" | "network" | "rate" | "HTTP 408")
        || result.starts_with("HTTP 5");
    if !transient {
        return None;
    }
    let delay = *[5, 30, 120, 300].get(attempt)?;
    Some(if result == "rate" {
        delay.max(60)
    } else {
        delay
    })
}

async fn send_pending(state: &AppState, mut job: Pending) -> Result<()> {
    if job.reminder && job.channel.kind == Kind::Webhook {
        let e = &mut job.notices[0].event;
        e.rule_name = format!("仍未恢复 · {}", e.rule_name);
    }
    let result = deliver(
        &state.storage,
        &state.alerts.http,
        &job.channel,
        unseal(std::mem::take(&mut job.sealed)),
        &job.notices,
        job.reminder,
    )
    .await;
    record_result(&state.storage, &job, &result, Utc::now().timestamp())
}

fn record_result(storage: &Storage, job: &Pending, result: &str, now: i64) -> Result<()> {
    let mut db = storage.meta.lock().unwrap();
    let conn = db.transaction()?;
    for notice in &job.notices {
        let e = &notice.event;
        if let Some(delay) = retry_delay(result, job.attempts) {
            conn.execute("UPDATE notification_queue SET attempts=attempts+1,due=? WHERE channel_id=? AND event_id=?",
            params![now+delay,job.channel.id,e.id])?;
        } else if result == "ok"
            && !job.reminder
            && job.channel.remind
            && !e.one_shot
            && e.severity == "crit"
        {
            conn.execute("UPDATE notification_queue SET reminder=1,attempts=0,due=? WHERE channel_id=? AND event_id=?",
            params![now+1800,job.channel.id,e.id])?;
        } else {
            conn.execute(
                "DELETE FROM notification_queue WHERE channel_id=? AND event_id=?",
                params![job.channel.id, e.id],
            )?;
        }
    }
    conn.commit()?;
    Ok(())
}

pub async fn run(state: Arc<AppState>) {
    let mut poll = tokio::time::interval(std::time::Duration::from_millis(500));
    poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! { _=state.shutdown.cancelled()=>break, _=poll.tick()=>{} }
        let jobs = match pending_with_names(&state.storage, Utc::now().timestamp(), |id| {
            state.ssh_sync.as_ref()?.display_name(id)
        }) {
            Ok(jobs) => jobs,
            Err(err) => {
                tracing::warn!(%err,"Cannot read notification queue");
                continue;
            }
        };
        let batch =
            futures_util::future::join_all(jobs.into_iter().map(|job| send_pending(&state, job)));
        tokio::select! {
            _=state.shutdown.cancelled()=>break,
            results=batch=>for err in results.into_iter().filter_map(Result::err){
                tracing::warn!(%err,"Cannot update notification queue");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pending(db: &Storage, now: i64) -> Result<Vec<Pending>> {
        pending_with_names(db, now, |_| None)
    }

    #[test]
    fn retries_stop_and_skip_permanent_failures() {
        for code in ["timeout", "network", "HTTP 503", "HTTP 408"] {
            assert_eq!(
                (0..5).map(|n| retry_delay(code, n)).collect::<Vec<_>>(),
                [Some(5), Some(30), Some(120), Some(300), None]
            );
        }
        assert_eq!(retry_delay("rate", 0), Some(60));
        for code in ["ok", "HTTP 403", "token", "chat", "signature"] {
            assert_eq!(retry_delay(code, 0), None);
        }
    }

    #[test]
    fn chat_lookup_distinguishes_topics_and_omits_message_content() {
        let group = json!({"id":-100123,"type":"supergroup","title":"Lab"});
        let result = chat_choices(&json!([
            {"my_chat_member":{"chat":group}},
            {"message":{"chat":group,"text":"private","message_thread_id":9}},
            {"message":{"chat":group,"is_topic_message":true,"message_thread_id":7}},
            {"message":{"chat":group,"is_topic_message":true,"message_thread_id":7,"text":"private"}},
            {"message":{"chat":{"id":1,"type":"private","first_name":"Alex","last_name":"Hidden"}}}
        ]));
        assert_eq!(
            result,
            vec![
                json!({"id":"1","type":"private","name":"Alex","thread_id":null}),
                json!({"id":"-100123","type":"supergroup","name":"Lab","thread_id":7}),
                json!({"id":"-100123","type":"supergroup","name":"Lab","thread_id":null}),
            ]
        );
    }

    fn channel(kind: Kind) -> Channel {
        Channel {
            id: "team".into(),
            name: "Lab".into(),
            kind,
            chat_id: "-100123".into(),
            thread_id: Some(42),
            host_id: "*".into(),
            critical_only: false,
            remind: false,
            resolved: true,
            enabled: true,
            signed: kind == Kind::Feishu,
        }
    }

    fn connection_event(host: &str, start: i64, duration: i64, back: bool) -> AlertEvent {
        AlertEvent {
            id: 0,
            one_shot: false,
            rule_id: "builtin-offline".into(),
            rule_name: if back {
                "主机重新上线"
            } else {
                "主机失联"
            }
            .into(),
            host_id: host.into(),
            subject: "SSH".into(),
            started_at: start,
            ts: start + duration,
            severity: if back { "resolved" } else { "crit" }.into(),
            message: if back {
                "主机已重新上线，SSH 连续两次响应正常"
            } else {
                "SSH 已有 60 秒未响应"
            }
            .into(),
            value: if back { 0. } else { 1. },
            threshold: 1.,
        }
    }

    #[test]
    fn phone_titles_distinguish_hosts_and_show_elapsed_time() {
        let start = 1_700_000_000;
        let channel = channel(Kind::Feishu);
        for (name, seconds, expected) in [
            ("web", 536, "web 已恢复，离线了 8 分 56 秒"),
            ("Node-01", 568, "Node-01 已恢复，离线了 9 分 28 秒"),
            ("Node-01", 197, "Node-01 已恢复，离线了 3 分 17 秒"),
        ] {
            let e = connection_event("internal-id", start, seconds, true);
            let (_, body, logged) = payload(
                &channel,
                &Credentials::default(),
                &[Notice::new(e, Some(name.into()))],
                false,
                start + seconds,
            );
            let card = &body["card"];
            assert_eq!(logged, expected);
            assert_eq!(card["header"]["title"]["content"], expected);
            assert_eq!(card["header"]["template"], "green");
            assert!(!card.to_string().contains('·'));
            let detail = card["elements"][0]["text"]["content"].as_str().unwrap();
            assert!(!detail.contains("Lumen") && detail.contains("SSH") && detail.contains('–'));
            assert_eq!(detail.lines().count(), 1);
            assert!(!detail.contains("重新上线"));
        }
    }

    #[test]
    fn queued_feishu_cards_use_synced_aliases_without_changing_host_ids() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("lumen-alias-{}", uuid::Uuid::new_v4()));
        let db = Storage::open(&dir)?;
        let c = channel(Kind::Feishu);
        let rule = db
            .list_alert_rules()?
            .into_iter()
            .find(|r| r.id == "builtin-offline")
            .unwrap();
        db.meta.lock().unwrap().execute(
            "INSERT INTO notification_channels VALUES(?,?,X'00')",
            params![c.id, serde_json::to_string(&c)?],
        )?;
        let start = 1_700_000_000;
        for id in [
            "ssh-config-pro5000",
            "ssh-config-ac2100",
            "ssh-config-old-node",
        ] {
            db.insert_alert_event(&connection_event(id, start, 61, false), &rule)?;
        }
        let jobs = pending_with_names(&db, start + 62, |id| match id {
            "ssh-config-pro5000" => Some("Pro5000".into()),
            "ssh-config-ac2100" => Some("AC2100".into()),
            _ => None, // Removed between enqueue and delivery.
        })?;
        assert_eq!(jobs.len(), 1);
        let notices = &jobs[0].notices;
        assert_eq!(notices[0].event.host_id, "ssh-config-pro5000");
        let keys = Credentials::default();
        let (_, card, title) = payload(&c, &keys, &notices[..1], false, start + 62);
        assert_eq!(title, "Pro5000 失联 1 分 1 秒");
        assert_eq!(card["card"]["header"]["title"]["content"], title);
        for reminder in [false, true] {
            let (_, card, _) = payload(&c, &keys, notices, reminder, start + 1900);
            let details = &card["card"]["elements"][0]["text"]["content"];
            assert!(
                details
                    .as_str()
                    .unwrap()
                    .contains("Pro5000、AC2100、old-node")
            );
            assert!(!card.to_string().contains("ssh-config-"));
            assert!(!card.to_string().contains('·'));
        }
        let recovery = Notice::new(
            connection_event("ssh-config-ac2100", start, 418, true),
            Some("AC2100".into()),
        );
        let (_, _, title) = payload(&c, &keys, &[recovery], false, start + 418);
        assert_eq!(title, "AC2100 已恢复，离线了 6 分 58 秒");
        let mut disk = connection_event("ssh-config-a8002", start, 600, false);
        disk.rule_id = "builtin-disk_pct".into();
        disk.rule_name = "磁盘空间不足".into();
        disk.subject = "/data".into();
        disk.severity = "warn".into();
        disk.value = 93.;
        disk.threshold = 90.;
        let (_, card, title) = payload(&c, &keys, &[Notice::new(disk, None)], false, start + 600);
        assert_eq!(title, "a8002 /data 磁盘占用已达 93%");
        assert_eq!(card["card"]["header"]["template"], "orange");
        assert!(!card.to_string().contains('·'));
        assert!(!card.to_string().contains("ssh-config-"));
        let (_, hook, _) = payload(&channel(Kind::Webhook), &keys, notices, false, start + 62);
        assert_eq!(hook["event"]["host_id"], "ssh-config-pro5000");
        drop(db);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn muting_preserves_events_and_cancels_only_matching_deliveries() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("lumen-mute-{}", uuid::Uuid::new_v4()));
        let db = Arc::new(Storage::open(&dir)?);
        let engine = crate::alerts::AlertEngine::new(db.clone())?;
        let mut c = channel(Kind::Feishu);
        c.remind = true;
        db.meta.lock().unwrap().execute(
            "INSERT INTO notification_channels VALUES(?,?,X'CAFE')",
            params![c.id, serde_json::to_string(&c)?],
        )?;
        let start = 1_700_000_000;
        let fire = |host: &str, back: bool| -> Result<()> {
            let mut e = connection_event(host, start, if back { 125 } else { 60 }, back);
            let rule = db
                .rules_for(host)?
                .into_iter()
                .find(|r| r.metric == "offline")
                .unwrap();
            e.rule_id = rule.id.clone();
            db.insert_alert_event(&e, &rule)?;
            Ok(())
        };
        let set = |host: &str, rule: Option<&str>, enabled: bool| {
            apply_delivery(
                &db,
                &DeliverySetting {
                    host_id: host.into(),
                    rule_id: rule.map(str::to_owned),
                    enabled,
                },
            )
        };
        engine.switch_profile("a", "rules", true)?;
        assert!(set("a", None, false).is_err());
        fire("a", false)?;
        let jobs = pending(&db, start + 62)?;
        record_result(&db, &jobs[0], "ok", start + 62)?;
        assert_eq!(pending(&db, start + 2000)?.len(), 1);
        set("*", Some("builtin-offline"), false)?;
        assert!(pending(&db, start + 2000)?.is_empty());
        assert_eq!(db.list_alert_events(true)?.len(), 1);
        fire("a", true)?;
        assert_eq!(db.list_alert_events(false)?.len(), 2);
        assert!(db.list_alert_events(true)?.is_empty());
        engine.switch_profile("a", "notifications", true)?;
        set("*", Some("builtin-offline"), true)?;
        fire("a", false)?;
        fire("b", false)?;
        let jobs = pending(&db, start + 2000)?;
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].notices[0].event.host_id, "b");
        let id = db
            .rules_for("a")?
            .into_iter()
            .find(|r| r.metric == "offline")
            .unwrap()
            .id;
        set("a", Some(&id), true)?;
        fire("a", true)?;
        set("*", None, false)?;
        fire("b", true)?;
        let jobs = pending(&db, start + 2000)?;
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].notices[0].event.host_id, "a");
        set("a", None, false)?;
        set("a", None, true)?;
        assert!(pending(&db, start + 2000)?.is_empty());
        drop(engine);
        drop(db);
        let db = Storage::open(&dir)?;
        assert_eq!(db.list_alert_events(false)?.len(), 6);
        assert_eq!(
            list_mutes(&db.meta.lock().unwrap())?,
            vec![json!({"host_id":"*","key":"*"})]
        );
        drop(db);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn host_profiles_isolate_delivery_rules_and_pending_incidents() -> Result<()> {
        use crate::alerts::AlertEngine;
        let dir =
            std::env::temp_dir().join(format!("lumen-host-profiles-{}", uuid::Uuid::new_v4()));
        let db = Arc::new(Storage::open(&dir)?);
        let engine = AlertEngine::new(db.clone())?;
        let c = channel(Kind::Feishu);
        db.meta.lock().unwrap().execute(
            "INSERT INTO notification_channels VALUES(?,?,X'CAFE')",
            params![c.id, serde_json::to_string(&c)?],
        )?;
        let offline = |host: &str| {
            db.rules_for(host)
                .unwrap()
                .into_iter()
                .find(|r| r.metric == "offline")
                .unwrap()
        };
        let start = 1_700_000_000;
        let fire = |host: &str| -> Result<()> {
            let mut event = connection_event(host, start, 60, false);
            let rule = offline(host);
            event.rule_id = rule.id.clone();
            db.insert_alert_event(&event, &rule)?;
            Ok(())
        };
        fire("a")?;
        engine.switch_profile("a", "rules", true)?;
        let mut private = offline("a");
        assert_ne!(private.id, offline("b").id);
        assert_eq!(db.list_alert_events(true)?[0].rule_id, private.id);
        assert_eq!(pending(&db, start + 62)?[0].channel.id, c.id);
        engine.switch_profile("a", "notifications", true)?;
        fire("b")?;
        let jobs = pending(&db, start + 62)?;
        assert_eq!(jobs.len(), 2);
        for job in &jobs {
            assert_eq!(job.notices.len(), 1);
            assert_eq!(job.sealed, vec![0xca, 0xfe]);
            let host = &job.notices[0].event.host_id;
            assert_eq!(job.channel.id == c.id, host == "b");
            let (_, body, title) = payload(
                &job.channel,
                &Credentials::default(),
                &job.notices,
                false,
                start + 62,
            );
            assert_eq!(title, format!("{host} 失联 1 分钟"));
            assert!(!body.to_string().contains("Lumen"));
            record_result(&db, job, "ok", start + 62)?;
        }
        private.duration_s = 180;
        db.upsert_alert_rule(&private)?;
        assert_eq!(offline("b").duration_s, 60);
        engine.switch_profile("a", "rules", false)?;
        let mut defaults = offline("b");
        defaults.duration_s = 90;
        db.upsert_alert_rule(&defaults)?;
        assert_eq!(offline("a").duration_s, 90);
        engine.switch_profile("a", "rules", true)?;
        assert_eq!(offline("a").duration_s, 180);
        // Deleting all private channels is a valid way to silence only one host.
        db.meta
            .lock()
            .unwrap()
            .execute("DELETE FROM notification_channels WHERE id!='team'", [])?;
        fire("a")?;
        assert!(pending(&db, start + 65)?.is_empty());
        engine.switch_profile("a", "notifications", false)?;
        fire("a")?;
        assert_eq!(pending(&db, start + 65)?[0].channel.id, "team");
        engine.switch_profile("a", "notifications", true)?;
        assert!(pending(&db, start + 65)?.is_empty());
        assert_eq!(channels(&db)?.len(), 1);
        drop(engine);
        drop(db);
        let db = Storage::open(&dir)?;
        assert_eq!(
            db.rules_for("a")?
                .iter()
                .find(|r| r.metric == "offline")
                .unwrap()
                .duration_s,
            180
        );
        assert_eq!(channels(&db)?.len(), 1);
        db.delete_host("a")?;
        assert!(crate::profiles::list(&db)?.is_empty());
        assert!(db.list_alert_rules()?.iter().all(|r| r.host_id == "*"));
        drop(db);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn grouped_recoveries_keep_every_host_and_its_own_start_time() {
        let end = 1_700_000_000;
        let notices = [("gpu-01", 62), ("gpu-02", 197), ("gpu-03", 568)].map(|(host, duration)| {
            Notice::new(connection_event(host, end - duration, duration, true), None)
        });
        let (_, body, title) = payload(
            &channel(Kind::Feishu),
            &Credentials::default(),
            &notices,
            false,
            end,
        );
        assert_eq!(title, "gpu-01 等 3 台主机已恢复");
        let detail = body["card"]["elements"][0]["text"]["content"]
            .as_str()
            .unwrap();
        assert!(!detail.contains('·'));
        for (host, duration) in [
            ("gpu-01", "1 分 2 秒"),
            ("gpu-02", "3 分 17 秒"),
            ("gpu-03", "9 分 28 秒"),
        ] {
            assert!(
                detail
                    .lines()
                    .any(|line| line.starts_with(host) && line.ends_with(duration))
            );
        }
        let (_, body, _) = payload(
            &channel(Kind::Feishu),
            &Credentials::default(),
            &notices[..1],
            false,
            end + 86400,
        );
        let detail = body["card"]["elements"][0]["text"]["content"]
            .as_str()
            .unwrap();
        assert!(
            detail.contains(
                &chrono::DateTime::from_timestamp(end, 0)
                    .unwrap()
                    .with_timezone(&Local)
                    .format("%m-%d")
                    .to_string()
            )
        );
    }

    #[test]
    fn feishu_combines_same_second_outages_and_tracks_hosts_independently() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("lumen-group-{}", uuid::Uuid::new_v4()));
        let db = Storage::open(&dir)?;
        let mut c = channel(Kind::Feishu);
        c.remind = true;
        let rule = db
            .list_alert_rules()?
            .into_iter()
            .find(|r| r.id == "builtin-offline")
            .unwrap();
        {
            let conn = db.meta.lock().unwrap();
            conn.execute(
                "INSERT INTO notification_channels VALUES(?,?,X'00')",
                params![c.id, serde_json::to_string(&c)?],
            )?;
            conn.execute(
                "INSERT INTO hosts(id,name,mode,created_at) VALUES('node-01','Node-01','ssh',0)",
                [],
            )?;
        }
        let start = 1_700_000_000;
        for host in ["node-01", "web"] {
            db.insert_alert_event(&connection_event(host, start, 60, false), &rule)?;
        }
        assert!(pending(&db, start + 60)?.is_empty());
        let jobs = pending(&db, start + 61)?;
        assert_eq!(jobs.len(), 1);
        let job = &jobs[0];
        assert_eq!(job.notices.len(), 2);
        let (_, body, title) =
            payload(&c, &Credentials::default(), &job.notices, false, start + 61);
        assert_eq!(title, "Node-01、web 失联 1 分钟");
        assert_eq!(body["card"]["header"]["template"], "red");
        let mut another = Notice::new(connection_event("x", start, 60, false), None);
        assert!(!job.accepts("other", &another, 0, false));
        assert!(!job.accepts("team", &another, 0, true));
        another.event.ts += 1;
        assert!(!job.accepts("team", &another, 0, false));
        record_result(&db, job, "HTTP 503", start + 61)?;
        assert!(pending(&db, start + 65)?.is_empty());
        let retry = pending(&db, start + 66)?;
        assert_eq!(retry.len(), 1);
        assert_eq!(retry[0].notices.len(), 2);
        record_result(&db, &retry[0], "ok", start + 66)?;
        db.insert_alert_event(&connection_event("web", start, 536, true), &rule)?;
        let recovered = pending(&db, start + 537)?;
        assert_eq!(recovered.len(), 1);
        assert_eq!(recovered[0].notices.len(), 1);
        assert_eq!(recovered[0].notices[0].event.host_id, "web");
        record_result(&db, &recovered[0], "ok", start + 537)?;
        let reminders = pending(&db, start + 1866)?;
        assert_eq!(reminders.len(), 1);
        assert!(reminders[0].reminder);
        assert_eq!(reminders[0].notices.len(), 1);
        let (_, _, title) = payload(
            &c,
            &Credentials::default(),
            &reminders[0].notices,
            true,
            start + 1866,
        );
        assert_eq!(title, "Node-01 已失联 31 分 6 秒，仍未恢复");
        drop(db);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn metrics_keep_the_resource_and_reading_and_webhooks_stay_unchanged() {
        let mut e = connection_event("gpu01", 1700000000, 120, false);
        e.rule_id = "builtin-gpu_temp_c".into();
        e.rule_name = "GPU 温度过高".into();
        e.subject = "GPU 2".into();
        e.message = "91.0 °C · 阈值 85 °C".into();
        e.value = 91.;
        e.threshold = 85.;
        let events = [Notice::new(e.clone(), None)];
        let (_, card, title) = payload(
            &channel(Kind::Feishu),
            &Credentials::default(),
            &events,
            false,
            e.ts,
        );
        assert_eq!(title, "gpu01 GPU 2 温度已达 91°C");
        assert_eq!(card["card"]["header"]["template"], "red");
        assert!(!card.to_string().contains('·'));
        assert!(card.to_string().contains("阈值 85°C"));
        let (_, hook, _) = payload(
            &channel(Kind::Webhook),
            &Credentials::default(),
            &events,
            false,
            e.ts,
        );
        assert_eq!(hook["event"], json!(e));
        assert_eq!(hook["text"], hook["content"]);
        assert!(
            hook["text"]
                .as_str()
                .unwrap()
                .starts_with("Lumen · 严重 · GPU 温度过高")
        );
    }

    #[test]
    fn chat_formats_legacy_event_details_without_repeating_the_title() {
        let mut e = connection_event("ssh-config-gpu01", 1700000000, 120, false);
        e.rule_id = "custom".into();
        e.rule_name = "磁盘告警".into();
        e.subject = "/data".into();
        for (message, expected) in [
            ("/data · 磁盘告警", None),
            ("92.0% · 阈值 90%", Some("92.0%，阈值 90%")),
        ] {
            e.message = message.into();
            let events = [Notice::new(e.clone(), None)];
            let (_, body, title) = payload(
                &channel(Kind::Feishu),
                &Credentials::default(),
                &events,
                false,
                e.ts,
            );
            assert_eq!(title, "gpu01 /data 磁盘告警");
            let detail = body["card"]["elements"][0]["text"]["content"]
                .as_str()
                .unwrap();
            assert!(!body.to_string().contains('·'));
            assert!(!detail.contains("磁盘告警"));
            if let Some(value) = expected {
                assert!(detail.contains(value));
            }
        }
    }

    #[test]
    fn feishu_signs_cards_and_checks_application_status() {
        let hook = "https://open.feishu.cn/open-apis/bot/v2/hook/test-123";
        assert!(valid_url(hook, true));
        assert!(!valid_url(
            "https://other.example/open-apis/bot/v2/hook/test-123",
            true
        ));
        let keys = Credentials {
            endpoint: hook.into(),
            secret: "demo".into(),
        };
        let (url, body, _) = payload(&channel(Kind::Feishu), &keys, &[], false, 1_700_000_000);
        assert_eq!(url, hook);
        assert_eq!(body["msg_type"], "interactive");
        assert!(!body.to_string().contains('·'));
        assert_eq!(body["timestamp"], "1700000000");
        // Fixed compatibility vector, computed independently with Node's crypto library.
        assert_eq!(body["sign"], "8oT2n3SMKFfEnDoiwer8BUM/SjKLwe9SqoEIHlhDTKo=");
        assert!(!body.to_string().contains("demo"));
        for (code, result) in [
            (0, "ok"),
            (19021, "signature"),
            (19024, "keyword"),
            (19022, "allowlist"),
        ] {
            assert_eq!(receipt(Kind::Feishu, 200, &json!({"code":code})), result);
        }
        assert_eq!(receipt(Kind::Feishu, 200, &Value::Null), "response");
    }

    #[test]
    fn telegram_keeps_bot_token_out_of_message_and_routes_recovery() {
        let mut c = channel(Kind::Telegram);
        let token = "123456:fakeTokenOnlyForTests";
        let keys = Credentials {
            endpoint: token.into(),
            ..Default::default()
        };
        let rule = AlertRule {
            id: "disk".into(),
            name: "Disk".into(),
            host_id: "*".into(),
            metric: "disk_pct".into(),
            threshold: 90.,
            duration_s: 60,
            severity: "crit".into(),
            webhook_url: None,
            enabled: true,
        };
        let mut event = AlertEvent {
            one_shot: false,
            id: 1,
            rule_id: rule.id.clone(),
            rule_name: rule.name.clone(),
            host_id: "gpu01".into(),
            subject: "/data".into(),
            ts: 900,
            started_at: 600,
            severity: "resolved".into(),
            value: 80.,
            threshold: 90.,
            message: "80%".into(),
        };
        let (url, body, _) = payload(&c, &keys, &[Notice::new(event.clone(), None)], false, 901);
        assert_eq!(
            url,
            format!("https://api.telegram.org/bot{token}/sendMessage")
        );
        assert_eq!(body["chat_id"], "-100123");
        assert_eq!(body["message_thread_id"], 42);
        let message = body["text"].as_str().unwrap();
        assert!(message.contains("/data") && message.contains("5 分钟"));
        assert!(!body.to_string().contains(token));
        assert_eq!(receipt(Kind::Telegram, 200, &json!({"ok":true})), "ok");
        assert_eq!(
            receipt(Kind::Telegram, 200, &json!({"ok":false})),
            "response"
        );
        assert_eq!(receipt(Kind::Telegram, 403, &Value::Null), "chat");
        assert_eq!(receipt(Kind::Telegram, 429, &Value::Null), "rate");
        c.critical_only = true;
        assert!(matches(&c, "*", &rule, &event));
        c.resolved = false;
        assert!(!matches(&c, "*", &rule, &event));
        event.severity = "crit".into();
        assert!(matches(&c, "*", &rule, &event));
        c.host_id = "gpu02".into();
        assert!(!matches(&c, "gpu01", &rule, &event));
        c.host_id = "gpu01".into();
        c.enabled = false;
        assert!(!matches(&c, "gpu01", &rule, &event));
    }
}
