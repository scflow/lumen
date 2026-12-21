use axum::{Json, Router, routing::post};
use lumen_hub::{HubConfig, start_hub};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{net::TcpListener, sync::mpsc, time::timeout};

#[test]
fn targeted_preset_migrates_only_once() -> anyhow::Result<()> {
    use lumen_hub::storage::Storage;
    let path = std::env::temp_dir().join(format!("lumen-profile-{}", uuid::Uuid::new_v4()));
    {
        let db = Storage::open(&path)?;
        let mut rule = db
            .rules_for("old")?
            .into_iter()
            .find(|r| r.metric == "offline")
            .unwrap();
        rule.host_id = "old".into();
        rule.duration_s = 91;
        db.upsert_alert_rule(&rule)?;
    }
    for _ in 0..2 {
        let db = Storage::open(&path)?;
        let own = db.rules_for("old")?;
        let defaults = db.rules_for("other")?;
        assert_eq!(own.len(), lumen_hub::alerts::PRESETS.len());
        assert_eq!(defaults.len(), own.len());
        assert!(own.iter().all(|r| r.host_id == "old"));
        assert!(
            own.iter()
                .any(|r| r.metric == "offline" && r.enabled && r.duration_s == 91)
        );
        assert!(defaults.iter().any(|r| r.metric == "offline" && !r.enabled));
    }
    std::fs::remove_dir_all(path)?;
    Ok(())
}

#[tokio::test]
async fn profile_api_keeps_independent_settings_and_private_credentials() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("lumen-profile-api-{}", uuid::Uuid::new_v4()));
    let config = HubConfig {
        data_dir: dir.clone(),
        bind_ip: [127, 0, 0, 1],
        port: 0,
        mcp_port: 0,
        ..Default::default()
    };
    let hub = start_hub(config.clone()).await?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()?;
    let base = format!("{}/api/v1", hub.url());
    let channels = format!("{base}/notifications");
    let change = |section: &str, custom: bool| {
        client
            .post(format!("{base}/alerts/profiles"))
            .json(&json!({"host_id":"local","section":section,"custom":custom}))
    };
    assert_eq!(change("unknown", true).send().await?.status(), 400);
    assert_eq!(
        change("rules", true)
            .header("Origin", "https://example.invalid")
            .send()
            .await?
            .status(),
        403
    );
    let data = json!({"name":"Shared","kind":"webhook","host_id":"*","enabled":false,
        "endpoint":"https://example.invalid/callback?key=PRIVATE_KEY","critical_only":false,"resolved":true});
    client
        .post(&channels)
        .json(&data)
        .send()
        .await?
        .error_for_status()?;
    change("rules", true).send().await?.error_for_status()?;
    let cfg: Value = client.get(&channels).send().await?.json().await?;
    assert_eq!(cfg["channels"].as_array().unwrap().len(), 1);
    let rules: Value = client
        .get(format!("{base}/alerts"))
        .send()
        .await?
        .json()
        .await?;
    let mut own = rules["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["host_id"] == "local" && r["metric"] == "offline")
        .unwrap()
        .clone();
    own["duration_s"] = json!(135);
    client
        .post(format!("{base}/alerts/rules"))
        .json(&own)
        .send()
        .await?
        .error_for_status()?;
    let delivery = format!("{channels}/delivery");
    let mute = json!({"host_id":"local","rule_id":own["id"],"enabled":false});
    // An inherited profile is read-only and cannot silently change the system.
    assert_eq!(
        client.post(&delivery).json(&mute).send().await?.status(),
        400
    );
    for value in [true, true, false, true] {
        change("notifications", value)
            .send()
            .await?
            .error_for_status()?;
    }
    client
        .post(&delivery)
        .json(&mute)
        .send()
        .await?
        .error_for_status()?;
    for enabled in [false, true] {
        client
            .post(&delivery)
            .json(&json!({"host_id":"local","enabled":enabled}))
            .send()
            .await?
            .error_for_status()?;
    }
    let cfg: Value = client.get(&channels).send().await?.json().await?;
    assert_eq!(
        cfg["mutes"],
        json!([{"host_id":"local","key":"builtin-offline"}])
    );
    assert!(!cfg.to_string().contains("PRIVATE_KEY"));
    let all = cfg["channels"].as_array().unwrap();
    assert_eq!(all.len(), 2);
    let mut own_channel = all
        .iter()
        .find(|c| c["host_id"] == "local")
        .unwrap()
        .clone();
    own_channel["name"] = json!("Local");
    // Saving the copy without re-entering its endpoint must reuse the sealed credentials.
    client
        .post(&channels)
        .json(&own_channel)
        .send()
        .await?
        .error_for_status()?;
    change("rules", false).send().await?.error_for_status()?;
    hub.shutdown().await;
    let hub = start_hub(config).await?;
    let base = format!("{}/api/v1", hub.url());
    let state: Value = client
        .get(format!("{base}/alerts"))
        .send()
        .await?
        .json()
        .await?;
    let profiles = state["profiles"].as_array().unwrap();
    assert_eq!(profiles.len(), 2);
    assert!(
        profiles
            .iter()
            .any(|p| p["section"] == "notifications" && p["custom"] == true)
    );
    assert!(
        profiles
            .iter()
            .any(|p| p["section"] == "rules" && p["custom"] == false)
    );
    let rules = state["rules"].as_array().unwrap();
    assert!(
        rules
            .iter()
            .any(|r| r["host_id"] == "local" && r["metric"] == "offline" && r["duration_s"] == 135)
    );
    assert!(
        rules
            .iter()
            .any(|r| r["host_id"] == "*" && r["metric"] == "offline" && r["duration_s"] == 60)
    );
    let cfg: Value = client
        .get(format!("{base}/notifications"))
        .send()
        .await?
        .json()
        .await?;
    let all = cfg["channels"].as_array().unwrap();
    assert_eq!(
        cfg["mutes"],
        json!([{"host_id":"local","key":"builtin-offline"}])
    );
    assert!(
        all.iter()
            .any(|c| c["host_id"] == "*" && c["name"] == "Shared")
    );
    assert!(
        all.iter()
            .any(|c| c["host_id"] == "local" && c["name"] == "Local")
    );
    hub.shutdown().await;
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[tokio::test]
async fn notification_round_trip_is_private_and_reports_delivery() -> anyhow::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let endpoint = format!("http://{}/incoming?key=NOT_PUBLIC", listener.local_addr()?);
    let (tx, mut rx) = mpsc::channel(8);
    let mock = Router::new().route(
        "/incoming",
        post(move |Json(value): Json<Value>| async move {
            tx.send(value).await.unwrap();
            Json(json!({"ok":true}))
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    let dir = std::env::temp_dir().join(format!("lumen-delivery-{}", uuid::Uuid::new_v4()));
    let config = HubConfig {
        data_dir: dir.clone(),
        bind_ip: [127, 0, 0, 1],
        port: 0,
        mcp_port: 0,
        sample_secs: 1,
        ..Default::default()
    };
    let hub = start_hub(config.clone()).await?;
    let base = format!("{}/api/v1", hub.url());
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()?;
    let channels = format!("{base}/notifications");
    let data = json!({"name":"Local receiver","kind":"webhook","host_id":"local","endpoint":endpoint,"enabled":true,"resolved":true,"critical_only":true});
    assert_eq!(
        client
            .post(&channels)
            .header("origin", "https://other.example")
            .json(&data)
            .send()
            .await?
            .status(),
        403
    );
    let saved: Value = client
        .post(&channels)
        .json(&data)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert!(saved.get("endpoint").is_none());
    let id = saved["id"].as_str().unwrap();
    let test: Value = client
        .post(format!("{channels}/{id}/test"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(test["result"], "ok");
    let msg = timeout(Duration::from_secs(3), rx.recv()).await?.unwrap();
    assert!(msg["event"].is_null());
    assert!(msg["text"].as_str().unwrap().contains("Lumen"));
    let rules = format!("{base}/alerts/rules");
    let alert = json!({"name":"CPU test","metric":"cpu_pct","host_id":"local","duration_s":0,"threshold":0,"severity":"crit"});
    let rule: Value = client
        .post(&rules)
        .json(&alert)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let firing = timeout(Duration::from_secs(6), rx.recv()).await?.unwrap();
    assert_eq!(firing["event"]["severity"], "crit");
    let state: Value = client
        .get(format!("{base}/alerts"))
        .send()
        .await?
        .json()
        .await?;
    assert!(
        state["active"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["rule_id"] == rule["id"])
    );
    assert!(
        timeout(Duration::from_millis(1300), rx.recv())
            .await
            .is_err()
    );
    let mut preset = state["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "builtin-disk_pct")
        .unwrap()
        .clone();
    preset["enabled"] = json!(false);
    client
        .post(&rules)
        .json(&preset)
        .send()
        .await?
        .error_for_status()?;
    hub.shutdown().await;
    let hub = start_hub(config).await?;
    let state: Value = client
        .get(format!("{}/api/v1/alerts", hub.url()))
        .send()
        .await?
        .json()
        .await?;
    let all = state["rules"].as_array().unwrap();
    assert_eq!(
        all.iter().filter(|r| r["host_id"] == "*").count(),
        lumen_hub::alerts::PRESETS.len()
    );
    assert_eq!(
        all.iter().filter(|r| r["host_id"] == "local").count(),
        lumen_hub::alerts::PRESETS.len() + 1
    );
    assert!(
        all.iter()
            .any(|r| r["host_id"] == "local" && r["metric"] == "disk_pct" && r["enabled"] == true)
    );
    assert!(
        state["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == "builtin-disk_pct" && r["enabled"] == false)
    );
    let channels = format!("{}/api/v1/notifications", hub.url());
    let cfg: Value = client.get(&channels).send().await?.json().await?;
    assert!(!cfg.to_string().contains("NOT_PUBLIC"));
    assert_eq!(cfg["log"].as_array().unwrap().len(), 2);
    assert!(
        timeout(Duration::from_millis(1200), rx.recv())
            .await
            .is_err()
    );
    client
        .delete(format!("{channels}/{id}"))
        .send()
        .await?
        .error_for_status()?;
    hub.shutdown().await;
    server.abort();
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn existing_rules_and_history_survive_upgrade_without_resending() -> anyhow::Result<()> {
    let path = std::env::temp_dir().join(format!("lumen-migration-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&path)?;
    {
        let db = rusqlite::Connection::open(path.join("meta.db"))?;
        db.execute_batch("
            CREATE TABLE alert_rules(
                id TEXT PRIMARY KEY, name TEXT, host_id TEXT, metric TEXT, threshold REAL,
                duration_s INTEGER, webhook_url TEXT, enabled INTEGER);
            CREATE TABLE alert_events(
                id INTEGER PRIMARY KEY AUTOINCREMENT, rule_id TEXT, rule_name TEXT, host_id TEXT,
                severity TEXT, value REAL, threshold REAL, message TEXT, ts INTEGER);
            INSERT INTO alert_rules VALUES('test','Old rule','*','mem_pct',80,60,'https://example.invalid/private',0);
            INSERT INTO alert_events VALUES(1,'test','Old rule','example','crit',82,80,'Old incident',12345);
        ")?;
    }
    for _ in 0..2 {
        let storage = lumen_hub::storage::Storage::open(&path)?;
        let rules = storage.list_alert_rules()?;
        assert_eq!(rules.len(), lumen_hub::alerts::PRESETS.len() + 1);
        let old = rules.iter().find(|r| r.id == "test").unwrap();
        assert!(!old.enabled);
        assert_eq!(
            old.webhook_url.as_deref(),
            Some("https://example.invalid/private")
        );
        assert!(!serde_json::to_string(&old)?.contains("private"));
        assert_eq!(old.severity, "crit");
        let events = storage.list_alert_events(false)?;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].message, "Old incident");
        assert!(storage.list_alert_events(true)?.is_empty());
    }
    std::fs::remove_dir_all(path)?;
    Ok(())
}

#[tokio::test]
async fn queued_delivery_survives_restart_and_reminds_only_once() -> anyhow::Result<()> {
    use axum::http::StatusCode;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let endpoint = format!("http://{}/incoming", listener.local_addr()?);
    let (tx, mut rx) = mpsc::channel(8);
    let calls = Arc::new(AtomicUsize::new(0));
    let mock = Router::new().route(
        "/incoming",
        post(move |Json(body): Json<Value>| async move {
            let first = calls.fetch_add(1, Ordering::SeqCst) == 0;
            tx.send(body).await.unwrap();
            if first {
                StatusCode::SERVICE_UNAVAILABLE
            } else {
                StatusCode::OK
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    let dir = std::env::temp_dir().join(format!("lumen-retry-{}", uuid::Uuid::new_v4()));
    let config = HubConfig {
        data_dir: dir.clone(),
        bind_ip: [127, 0, 0, 1],
        port: 0,
        mcp_port: 0,
        sample_secs: 1,
        ..Default::default()
    };
    let hub = start_hub(config.clone()).await?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()?;
    let base = format!("{}/api/v1", hub.url());
    let channels = format!("{base}/notifications");
    client
        .post(&channels)
        .json(&json!({
            "name":"Local retry","kind":"webhook","host_id":"local","endpoint":endpoint,
            "enabled":true,"resolved":true,"critical_only":true,"remind":true
        }))
        .send()
        .await?
        .error_for_status()?;
    client
        .post(format!("{base}/alerts/rules"))
        .json(&json!({
            "name":"Persistent CPU test","metric":"cpu_pct","host_id":"local",
            "duration_s":0,"threshold":0,"severity":"crit"
        }))
        .send()
        .await?
        .error_for_status()?;
    let first = timeout(Duration::from_secs(6), rx.recv()).await?.unwrap();
    let id = first["event"]["id"].as_i64().unwrap();
    timeout(Duration::from_secs(3), async {
        loop {
            let cfg: Value = client.get(&channels).send().await?.json().await?;
            if cfg["retrying"] == 1 {
                assert_eq!(cfg["log"][0]["result"], "HTTP 503");
                return Ok::<_, anyhow::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await??;
    hub.shutdown().await;
    let hub = start_hub(config).await?;
    let retry = timeout(Duration::from_secs(9), rx.recv()).await?.unwrap();
    assert_eq!(retry["event"]["id"], id);
    // Move only this test database's reminder forward instead of waiting half an hour.
    let db = rusqlite::Connection::open(dir.join("meta.db"))?;
    timeout(Duration::from_secs(3), async {
        while db.execute(
            "UPDATE notification_queue SET due=0 WHERE reminder=1 AND event_id=? AND due>?",
            [id, chrono::Utc::now().timestamp() + 1700],
        )? == 0
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await??;
    let reminder = timeout(Duration::from_secs(3), rx.recv()).await?.unwrap();
    assert_eq!(reminder["event"]["id"], id);
    assert!(
        reminder["event"]["rule_name"]
            .as_str()
            .unwrap()
            .contains("仍未恢复")
    );
    assert!(
        timeout(Duration::from_millis(1100), rx.recv())
            .await
            .is_err()
    );
    assert_eq!(
        db.query_row("SELECT count(*) FROM notification_queue", [], |r| r
            .get::<_, i64>(0))?,
        0
    );
    drop(db);
    hub.shutdown().await;
    server.abort();
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
