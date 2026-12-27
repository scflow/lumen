use lumen_hub::{HubConfig, start_hub};
use reqwest::{Client, Response, header};
use serde_json::{Value, json};
use std::{fs, time::Duration};
use tokio::time::timeout;

fn cookie(response: Response) -> String {
    assert_eq!(response.status(), 204);
    let value = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(value.contains("HttpOnly") && value.contains("SameSite=Strict"));
    value.split(';').next().unwrap().to_string()
}

#[tokio::test]
async fn login_guards_api_and_revokes_open_streams() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("lumen-login-{}", uuid::Uuid::new_v4()));
    let cfg = HubConfig {
        auth_required: true,
        data_dir: dir.clone(),
        bind_ip: [127, 0, 0, 1],
        port: 0,
        mcp_port: 0,
        ..Default::default()
    };
    let hub = start_hub(cfg.clone()).await?;
    let http = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(30))
        .build()?;
    let base = format!("{}/api/v1", hub.url());
    let session = http.get(format!("{base}/auth/session")).send().await?;
    assert_eq!(session.headers()[header::CACHE_CONTROL], "no-store");
    let first: Value = session.json().await?;
    assert_eq!(first["setup"], true);
    assert_eq!(first["authenticated"], false);
    assert_eq!(
        http.get(format!("{}/healthz", hub.url()))
            .send()
            .await?
            .status(),
        200
    );
    for url in [
        "hosts",
        "fleet",
        "stream",
        "hosts/local/history",
        "hosts/local/snapshot",
        "hosts/local/containers/x/logs/stream",
        "hosts/local/disk-scan?stream=true",
        "alerts",
        "notifications",
    ] {
        assert_eq!(
            http.get(format!("{base}/{url}")).send().await?.status(),
            401,
            "{url}"
        );
    }
    assert_eq!(
        http.post(format!("{base}/hosts")).send().await?.status(),
        401
    );
    let setup = format!("{base}/auth/setup");
    let code_file = dir.join("setup-code");
    let code = fs::read_to_string(&code_file)?;
    let password = "testpass";
    let form = json!({"code":code.trim(),"password":password});
    assert_eq!(
        http.post(&setup)
            .header("Origin", "https://other.invalid")
            .json(&form)
            .send()
            .await?
            .status(),
        403
    );
    assert_eq!(
        http.post(&setup)
            .json(&json!({"code":"invalid","password":password}))
            .send()
            .await?
            .status(),
        401
    );
    assert_eq!(
        http.post(&setup)
            .json(&json!({"code":code.trim(),"password":"1234567"}))
            .send()
            .await?
            .status(),
        422
    );
    let first = cookie(http.post(&setup).json(&form).send().await?);
    assert!(!code_file.exists());
    assert_eq!(http.post(&setup).json(&form).send().await?.status(), 409);
    let credentials = json!({"username":"admin","password":password});
    let second = cookie(
        http.post(format!("{base}/auth/login"))
            .json(&credentials)
            .send()
            .await?,
    );
    assert_ne!(first, second);
    let mut stream = http
        .get(format!("{base}/stream"))
        .header(header::COOKIE, &first)
        .send()
        .await?
        .error_for_status()?;
    assert!(stream.chunk().await?.is_some());
    assert_eq!(
        http.post(format!("{base}/auth/password"))
            .header(header::COOKIE, &second)
            .json(&json!({"current":password,"password":"1234567"}))
            .send()
            .await?
            .status(),
        422
    );
    let new_password = "12345678";
    let changed = cookie(
        http.post(format!("{base}/auth/password"))
            .header(header::COOKIE, &second)
            .json(&json!({"current":password,"password":new_password}))
            .send()
            .await?,
    );
    timeout(Duration::from_secs(3), stream.bytes()).await??;
    for key in [first, second] {
        assert_eq!(
            http.get(format!("{base}/fleet"))
                .header(header::COOKIE, key)
                .send()
                .await?
                .status(),
            401
        );
    }
    let fleet = format!("{base}/fleet");
    assert_eq!(
        http.get(&fleet)
            .header(header::COOKIE, &changed)
            .send()
            .await?
            .status(),
        200
    );
    let mut live = http
        .get(format!("{base}/stream"))
        .header(header::COOKIE, &changed)
        .send()
        .await?
        .error_for_status()?;
    assert!(live.chunk().await?.is_some());
    assert_eq!(
        http.post(format!("{base}/auth/logout"))
            .header(header::COOKIE, &changed)
            .send()
            .await?
            .status(),
        204
    );
    timeout(Duration::from_secs(3), live.bytes()).await??;
    assert_eq!(
        http.get(&fleet)
            .header(header::COOKIE, &changed)
            .send()
            .await?
            .status(),
        401
    );
    let login = json!({"username":"admin","password":new_password});
    let old = cookie(
        http.post(format!("{base}/auth/login"))
            .json(&login)
            .send()
            .await?,
    );
    hub.shutdown().await;
    let hub = start_hub(cfg).await?;
    assert!(!code_file.exists());
    let base = format!("{}/api/v1", hub.url());
    assert_eq!(
        http.get(format!("{base}/fleet"))
            .header(header::COOKIE, old)
            .send()
            .await?
            .status(),
        401
    );
    let endpoint = format!("{base}/auth/login");
    cookie(http.post(&endpoint).json(&login).send().await?);
    for _ in 0..5 {
        assert_eq!(
            http.post(&endpoint)
                .json(&credentials)
                .send()
                .await?
                .status(),
            401
        );
    }
    assert_eq!(
        http.post(&endpoint)
            .json(&credentials)
            .send()
            .await?
            .status(),
        429
    );
    hub.shutdown().await;
    fs::remove_dir_all(&dir)?;
    Ok(())
}
