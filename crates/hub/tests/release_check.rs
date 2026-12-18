use lumen_hub::{HubConfig, start_hub};
use serde_json::Value;
use std::time::Duration;

/// Run against a published release with `cargo test -p lumen-hub --test release_check -- --ignored`.
#[tokio::test]
#[ignore = "requires access to the public GitHub release"]
async fn published_release_matches_update_manifest() -> anyhow::Result<()> {
    let data_dir = std::env::temp_dir().join(format!("lumen-update-{}", uuid::Uuid::new_v4()));
    let hub = start_hub(HubConfig {
        bind_ip: [127, 0, 0, 1],
        port: 0,
        mcp_port: 0,
        data_dir: data_dir.clone(),
        ..HubConfig::default()
    })
    .await?;
    let response = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(18))
        .build()?
        .get(format!("{}/api/v1/updates/latest", hub.url()))
        .send()
        .await;
    hub.shutdown().await;
    std::fs::remove_dir_all(data_dir)?;

    let update: Value = response?.error_for_status()?.json().await?;
    let manifest: Value = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent("Lumen/release-check")
        .build()?
        .get("https://github.com/scflow/lumen/releases/latest/download/latest.json")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let version = update["version"].as_str().expect("missing release version");
    assert_eq!(manifest["version"], version);
    assert!(!update["notes"].as_str().unwrap_or_default().is_empty());
    for target in ["windows-x86_64-msi", "windows-x86_64-nsis"] {
        let asset = &manifest["platforms"][target];
        let expected = format!("https://github.com/scflow/lumen/releases/download/v{version}/");
        assert!(asset["url"].as_str().unwrap().starts_with(&expected));
        assert!(!asset["signature"].as_str().unwrap().is_empty());
    }
    println!(
        "Verified published update v{version}, available = {}",
        update["available"]
    );
    Ok(())
}
