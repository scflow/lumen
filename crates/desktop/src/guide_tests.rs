use super::{guide_url, open_notification_guide};

#[test]
fn only_bundled_notification_guides_can_be_opened() {
    for (guide, host) in [
        ("feishu", "open.feishu.cn"),
        ("telegram", "core.telegram.org"),
        ("botfather", "t.me"),
        ("webhook", "docs.n8n.io"),
    ] {
        let url = url::Url::parse(guide_url(guide).unwrap()).unwrap();
        assert_eq!(url.scheme(), "https");
        assert_eq!(url.host_str(), Some(host));
    }
    for other in [
        "",
        "file:///test",
        "https://example.org",
        "feishu?next=custom",
    ] {
        assert_eq!(open_notification_guide(other), Err("unknown_guide"));
    }
}

#[cfg(windows)]
#[test]
#[ignore = "Requires a Windows desktop and WebView2"]
fn loopback_webview_can_invoke_guide_command() -> anyhow::Result<()> {
    use super::guide_capability;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::time::Duration;
    use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

    // An unknown key reaches the actual command but never launches a browser.
    // An ACL failure would instead return a Tauri permission error.
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let origin = format!("http://{}", listener.local_addr()?);
    const PAGE: &str = r#"<script>
window.addEventListener('load', async () => {
  try {
    await window.__TAURI_INTERNALS__.invoke('open_notification_guide', {guide:'unknown'});
    document.title = 'result:unexpected_success';
  } catch (e) {
    document.title = 'result:' + e;
  }
});
</script>"#;
    std::thread::spawn(move || {
        // WebView2 can discard a speculative connection before sending a request.
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
            let mut lines = BufReader::new(&stream).lines();
            if !matches!(lines.next(), Some(Ok(line)) if line.starts_with("GET / ")) {
                continue;
            }
            for header in lines {
                if header.unwrap_or_default().is_empty() {
                    break;
                }
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PAGE}",
                PAGE.len()
            );
            if stream.write_all(response.as_bytes()).is_ok() {
                break;
            }
        }
    });
    let app = tauri::Builder::default()
        .any_thread()
        .invoke_handler(tauri::generate_handler![super::open_notification_guide])
        .build(tauri::generate_context!())?;
    app.add_capability(guide_capability(origin.clone()))?;
    let profile = std::env::temp_dir().join(format!("lumen-guide-test-{}", std::process::id()));
    std::fs::create_dir(&profile)?;
    WebviewWindowBuilder::new(&app, "main", WebviewUrl::External(origin.parse()?))
        .data_directory(profile.clone())
        .visible(false)
        .on_document_title_changed(|win, title| {
            if title.starts_with("result:") {
                eprintln!("{title}");
                win.app_handle()
                    .exit(i32::from(title != "result:unknown_guide"));
            }
        })
        .build()?;
    let handle = app.handle().clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(15));
        handle.exit(2);
    });
    let exit = app.run_return(|_, _| {});
    let _ = std::fs::remove_dir_all(profile);
    assert_eq!(exit, 0);
    Ok(())
}
