//! Native smoke test for the actual dashboard at the minimum desktop size.
//! Run after the web build. No single-instance plugin, production DB or SSH hosts.
#![cfg(windows)]

use lumen_hub::{HubConfig, start_hub};
use std::time::Duration;
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

#[test]
#[ignore = "Requires Windows WebView2 and a built web/dist"]
fn temperature_view_keeps_the_driver_warning() -> anyhow::Result<()> {
    anyhow::ensure!(!matches!(
        std::env::var("LUMEN_SSH_AUTO_SYNC").as_deref(),
        Ok("1" | "true")
    ));
    let dir = std::env::temp_dir().join(format!("lumen-thermal-ui-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    let rt = tokio::runtime::Runtime::new()?;
    // Keep sysinfo's MTA initialization off the WebView2 STA, as in main.rs.
    let hub = rt.block_on(rt.spawn(start_hub(HubConfig {
        data_dir: dir.join("data"),
        bind_ip: [127, 0, 0, 1],
        port: 0,
        mcp_port: 0,
        ..Default::default()
    })))??;
    let origin = hub.url();
    let app = tauri::Builder::default()
        .any_thread()
        .build(tauri::generate_context!())?;
    app.add_capability(
        tauri::ipc::CapabilityBuilder::new("temperature-test")
            .window("main")
            .local(false)
            .remote(origin.clone())
            .permission("core:window:allow-is-maximized"),
    )?;
    let test = r#"
        window.__LUMEN_CAPTION__ = true;
        localStorage.setItem('lumen_lang','zh');
        window.addEventListener('load', async () => {
          const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
          const until = async (name, fn) => {
            for (let i=0; i<50; i++) {
              const value = await fn();
              if (value) return value;
              await wait(100);
            }
            throw Error(name);
          };
          try {
            const snapshot = await until('local', async () => {
              const r = await fetch('/api/v1/hosts/local/snapshot');
              return r.ok && r.json();
            });
            Object.assign(snapshot, {
              host_id:'testgpu', hostname:'testgpu', hardware:null, temperatures:[], processes:[],
              platform_gpus:[
                {id:'fb000000.gpu', name:'Arm Mali-G610', vendor:'Arm', bus:'platform', driver:'panthor',
                 frequencies_hz:[300000000,600000000], runtime_status:'active', util_pct:37},
                {id:'0000:04:00.0', name:'AMD GPU (0x7480)', vendor:'AMD', bus:'pci', driver:'amdgpu',
                 frequencies_hz:[], runtime_status:'active', util_pct:0, vram_used_bytes:0, vram_total_bytes:8589934592}
              ],
              gpu_fallback:{ kind:'matched_nvml', kernel_version:'595.91.07', library_version:'595.112.07', devices:[] },
              gpus:[{index:0,name:'GPU',uuid:'GPU-A',temp_c:61,memory_temp_c:72,vram_used_mb:420,
                     vram_total_mb:81920,processes:[],throttle_reasons:[]}]
            });
            const result = await fetch('/api/v1/ingest',{method:'POST',headers:{'Content-Type':'application/json'},
              body:JSON.stringify({snapshot,agent_version:'test'})});
            if (!result.ok) throw Error('ingest');
            const button = await until('node', () => [...document.querySelectorAll('.node-item')]
              .find(node => node.textContent.includes('testgpu')));
            button.click();
            await until('driver warning', () => document.querySelector('main')?.textContent.includes('驱动版本不匹配'));
            await until('chart', () => document.querySelector('.temperatures canvas'));
            const values = document.querySelectorAll('.temperatures .metric-value');
            if (![...values].some(el => el.textContent.includes('72'))) throw Error('VRAM');
            if (document.querySelectorAll('.dashboard-range').length !== 1) throw Error('range');
            const main = document.querySelector('main');
            if (main.scrollWidth > main.clientWidth + 1) throw Error('overflow');
            const a = await (await fetch('/api/v1/alerts')).json();
            if (!a.active.some(e=>e.rule_id==='builtin-gpu_driver' && e.host_id==='testgpu')) throw Error('alert');
            const gpu = await until('GPU navigation', () => [...document.querySelectorAll('.rail-body nav button')]
              .find(item => item.textContent.trim() === '显卡'));
            gpu.click();
            await until('GPU panel', () => document.querySelector('main')?.textContent.includes('Arm Mali-G610'));
            const cards = [...document.querySelectorAll('main section.card')].map(el=>el.textContent);
            if (!cards.some(t=>t.includes('panthor') && t.includes('37%'))) throw Error('Mali load');
            if (!cards.some(t=>t.includes('amdgpu') && t.includes('0%') && t.includes('0 B'))) throw Error('AMD idle');
            if (main.scrollWidth > main.clientWidth + 1) throw Error('GPU overflow');
            document.title = 'lumen-result:pass';
          } catch(e) { document.title = 'lumen-result:' + e.message; }
        });
    "#;
    WebviewWindowBuilder::new(
        &app,
        "main",
        WebviewUrl::External(format!("{origin}/?tab=temperature").parse()?),
    )
    .data_directory(dir.join("profile"))
    .inner_size(800., 560.)
    .visible(false)
    .decorations(false)
    .initialization_script(test)
    .on_document_title_changed(|win, title| {
        if let Some(result) = title.strip_prefix("lumen-result:") {
            eprintln!("Temperature view: {result}");
            win.app_handle().exit(i32::from(result != "pass"));
        }
    })
    .build()?;
    let handle = app.handle().clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(25));
        handle.exit(2);
    });
    let code = app.run_return(|_, _| {});
    rt.block_on(hub.shutdown());
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(code, 0);
    Ok(())
}
