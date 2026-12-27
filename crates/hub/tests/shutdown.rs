use lumen_core::{HostMode, HostRecord};
use lumen_hub::{HubConfig, start_hub, storage::Storage};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

#[tokio::test]
async fn loopback_hub_guards_origin_and_flushes_on_shutdown() -> anyhow::Result<()> {
    let data_dir = std::env::temp_dir().join(format!("lumen-local-{}", uuid::Uuid::new_v4()));
    let hub = start_hub(HubConfig {
        bind_ip: [127, 0, 0, 1],
        port: 0,
        mcp_port: 0,
        flush_secs: 120,
        data_dir: data_dir.clone(),
        ..HubConfig::default()
    })
    .await?;
    let client = reqwest::Client::builder().no_proxy().build()?;
    let url = format!("{}/api/v1/fleet", hub.url());
    for (header, value) in [
        ("origin", "https://other.example"),
        ("host", "other.example"),
    ] {
        let response = client.get(&url).header(header, value).send().await?;
        assert_eq!(response.status(), reqwest::StatusCode::FORBIDDEN);
    }
    client
        .get(&url)
        .header("host", "127.0.0.1:19800")
        .header("origin", "http://127.0.0.1:19800")
        .send()
        .await?
        .error_for_status()?;
    let history = format!("{}/api/v1/hosts/local/history?range=15m", hub.url());
    timeout(Duration::from_secs(15), async {
        loop {
            let response = client.get(&history).send().await?.error_for_status()?;
            let body: serde_json::Value = response.json().await?;
            if body["timestamps"]
                .as_array()
                .is_some_and(|ts| !ts.is_empty())
            {
                return Ok::<_, anyhow::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await??;
    assert!(
        Storage::open(&data_dir)?
            .query_history("local", "15m", &[], &[], &[], &[])?
            .timestamps
            .is_empty()
    );
    hub.shutdown().await;
    assert!(
        !Storage::open(&data_dir)?
            .query_history("local", "15m", &[], &[], &[], &[])?
            .timestamps
            .is_empty()
    );
    std::fs::remove_dir_all(data_dir)?;
    Ok(())
}

#[tokio::test]
async fn shutdown_finishes_with_an_open_dashboard_stream() -> anyhow::Result<()> {
    let data_dir = std::env::temp_dir().join(format!("lumen-shutdown-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&data_dir)?;
    let hub = start_hub(HubConfig {
        bind_ip: [127, 0, 0, 1],
        port: 0,
        mcp_port: 0,
        data_dir: data_dir.clone(),
        ..HubConfig::default()
    })
    .await?;

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(20))
        .build()?;
    let mut stream = client
        .get(format!("{}/api/v1/stream", hub.url()))
        .send()
        .await?
        .error_for_status()?;
    assert_eq!(stream.headers()["content-type"], "text/event-stream");
    assert!(stream.chunk().await?.is_some());

    // Keep the client connected until the server ends the response itself.
    let result = timeout(Duration::from_secs(10), async {
        let (_, body) = tokio::join!(hub.shutdown(), stream.bytes());
        body
    })
    .await;
    let cleanup = std::fs::remove_dir_all(data_dir);
    result.expect("Hub shutdown blocked on a dashboard stream")?;
    cleanup?;
    Ok(())
}

async fn accept_ssh(listener: &TcpListener) -> anyhow::Result<TcpStream> {
    // Accept the client's version line, but never complete the SSH handshake.
    let (mut client, _) = timeout(Duration::from_secs(5), listener.accept()).await??;
    let mut prefix = [0; 4];
    timeout(Duration::from_secs(2), client.read_exact(&mut prefix)).await??;
    assert_eq!(&prefix, b"SSH-");
    Ok(client)
}

async fn expect_disconnect(mut client: TcpStream) -> std::io::Result<()> {
    // Terminating a process on Windows can reset the socket instead of sending FIN.
    match client.read_to_end(&mut Vec::new()).await {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => Ok(()),
        Err(e) => Err(e),
    }
}

#[tokio::test]
async fn shutdown_interrupts_ssh_poll_and_connection_test() -> anyhow::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let data_dir = std::env::temp_dir().join(format!("lumen-ssh-{}", uuid::Uuid::new_v4()));
    Storage::open(&data_dir)?.upsert_host(&HostRecord {
        id: "test".into(),
        name: "test".into(),
        mode: HostMode::Ssh,
        address: Some(listener.local_addr()?.to_string()),
        ssh_key_path: None,
        os_family: None,
        tags: vec![],
        created_at: 0,
    })?;
    let hub = start_hub(HubConfig {
        bind_ip: [127, 0, 0, 1],
        port: 0,
        mcp_port: 0,
        data_dir: data_dir.clone(),
        ..HubConfig::default()
    })
    .await?;
    let poll = accept_ssh(&listener).await?;
    let request = reqwest::Client::builder()
        .no_proxy()
        .build()?
        .post(format!("{}/api/v1/hosts/test", hub.url()))
        .json(&serde_json::json!({ "address": listener.local_addr()?.to_string() }));
    let response = tokio::spawn(request.send());
    let probe = accept_ssh(&listener).await?;

    // Both SSH processes should exit before OpenSSH's six-second connect timeout.
    let result = timeout(Duration::from_secs(3), async {
        hub.shutdown().await;
        expect_disconnect(poll).await?;
        expect_disconnect(probe).await?;
        Ok::<_, anyhow::Error>(response.await??.status())
    })
    .await;
    let cleanup = std::fs::remove_dir_all(data_dir);
    assert_eq!(
        result.expect("SSH client still running during hub shutdown")?,
        reqwest::StatusCode::SERVICE_UNAVAILABLE
    );
    cleanup?;
    Ok(())
}
