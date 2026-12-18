use lumen_hub::{HubConfig, start_hub};
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

async fn scan_stream(
    client: &reqwest::Client,
    url: &str,
    path: &Path,
    refresh: bool,
) -> anyhow::Result<Value> {
    let response = client
        .get(url)
        .query(&[("path", path.to_str().unwrap())])
        .query(&[("stream", true), ("refresh", refresh)])
        .send()
        .await?
        .error_for_status()?;
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    assert_eq!(response.headers()["x-accel-buffering"], "no");
    let body = response.text().await?;
    let result = body
        .lines()
        .filter_map(|line| line.strip_prefix("data: "))
        .find(|data| data.starts_with('{'))
        .expect("expected a final JSON event");
    Ok(serde_json::from_str(result)?)
}

#[tokio::test]
async fn streamed_disk_scans_share_the_json_cache_and_support_rescan() -> anyhow::Result<()> {
    let root = std::env::temp_dir().join(format!("lumen-scan-{}", uuid::Uuid::new_v4()));
    let path = root.join("scan target");
    std::fs::create_dir_all(&path)?;
    let hub = start_hub(HubConfig {
        bind_ip: [127, 0, 0, 1],
        port: 0,
        mcp_port: 0,
        data_dir: root.join("data"),
        ..HubConfig::default()
    })
    .await?;
    let url = format!("{}/api/v1/hosts/local/disk-scan", hub.url());
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()?;
    let file = path.join("file");
    std::fs::write(&file, b"abc")?;
    let result = scan_stream(&client, &url, &path, false).await?;
    assert_eq!(result["cached"], false);
    assert_eq!(result["total_bytes"], 3);

    std::fs::write(&file, b"changed")?;
    let cached: Value = client
        .get(&url)
        .query(&[("path", path.to_str().unwrap())])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    assert_eq!(cached["cached"], true);
    assert_eq!(cached["total_bytes"], 3);
    let refreshed = scan_stream(&client, &url, &path, true).await?;
    assert_eq!(refreshed["cached"], false);
    assert_eq!(refreshed["total_bytes"], 7);

    let error = scan_stream(&client, &url, &path.join("missing"), false).await?;
    assert!(error["error"].is_string());
    hub.shutdown().await;
    std::fs::remove_dir_all(root)?;
    Ok(())
}
