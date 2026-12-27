//! Lumen Desktop — native Windows application powered by Tauri v2 (WebView2)
//! with embedded in-process Lumen Hub, system tray, single-instance guard,
//! close-to-tray background telemetry, and one-click Windows autostart.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use lumen_hub::{DesktopTheme, DesktopWindowHandler, EmbeddedHub, HubConfig, start_hub};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Theme, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tracing::{error, info, warn};

const MIN_ZOOM: f64 = 0.5;
const MAX_ZOOM: f64 = 2.0;

struct DesktopWindowController {
    app: AppHandle,
    zoom_file: PathBuf,
    theme_file: PathBuf,
    factor: Mutex<f64>,
    theme: Mutex<Option<DesktopTheme>>,
}

impl DesktopWindowController {
    fn new(app: AppHandle, data_dir: &Path) -> Self {
        let zoom_file = data_dir.join("ui_zoom.txt");
        let saved = std::fs::read_to_string(&zoom_file)
            .ok()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .map(|v| (v.clamp(MIN_ZOOM, MAX_ZOOM) * 100.0).round() / 100.0)
            .unwrap_or(1.0);
        let theme_file = data_dir.join("ui_theme.txt");
        let theme =
            std::fs::read_to_string(&theme_file)
                .ok()
                .and_then(|value| match value.trim() {
                    "system" => Some(DesktopTheme::System),
                    "light" => Some(DesktopTheme::Light),
                    "dark" => Some(DesktopTheme::Dark),
                    _ => None,
                });
        Self {
            app,
            zoom_file,
            theme_file,
            factor: Mutex::new(saved),
            theme: Mutex::new(theme),
        }
    }

    fn apply_saved(&self) {
        let factor = self.get_zoom();
        if (factor - 1.0).abs() > 0.001 {
            if let Some(win) = self.app.get_webview_window("main") {
                let _ = win.set_zoom(factor);
            }
        }
    }
}

fn native_theme(theme: DesktopTheme) -> Option<Theme> {
    match theme {
        DesktopTheme::System => None,
        DesktopTheme::Light => Some(Theme::Light),
        DesktopTheme::Dark => Some(Theme::Dark),
    }
}

// Match --bg while WebView2 is starting or resizing.
fn window_background(theme: Theme) -> tauri::window::Color {
    match theme {
        Theme::Dark => tauri::window::Color(0x14, 0x17, 0x1d, 255),
        _ => tauri::window::Color(0xf3, 0xf5, 0xf9, 255),
    }
}

impl DesktopWindowHandler for DesktopWindowController {
    fn get_zoom(&self) -> f64 {
        *self.factor.lock().expect("zoom lock")
    }

    fn set_zoom(&self, factor: f64) -> Result<f64, String> {
        let clamped = (factor.clamp(MIN_ZOOM, MAX_ZOOM) * 100.0).round() / 100.0;
        if let Some(win) = self.app.get_webview_window("main") {
            win.set_zoom(clamped).map_err(|e| e.to_string())?;
        }
        *self.factor.lock().expect("zoom lock") = clamped;
        if let Some(parent) = self.zoom_file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&self.zoom_file, format!("{clamped:.2}"));
        Ok(clamped)
    }

    fn get_theme(&self) -> Option<DesktopTheme> {
        *self.theme.lock().expect("theme lock")
    }

    fn set_theme(&self, theme: DesktopTheme) -> Result<(), String> {
        let mut current = self.theme.lock().expect("theme lock");
        if *current == Some(theme) {
            return Ok(());
        }
        let window = self
            .app
            .get_webview_window("main")
            .ok_or("Desktop window unavailable")?;
        window
            .set_theme(native_theme(theme))
            .map_err(|err| err.to_string())?;
        *current = Some(theme);
        let label = match theme {
            DesktopTheme::System => "system",
            DesktopTheme::Light => "light",
            DesktopTheme::Dark => "dark",
        };
        if let Err(err) = std::fs::write(&self.theme_file, label) {
            warn!(%err, "Failed to persist window theme");
        }
        Ok(())
    }
}

struct HubState {
    hub: Mutex<Option<EmbeddedHub>>,
    url: String,
    data_dir: PathBuf,
    window: Arc<DesktopWindowController>,
}

impl HubState {
    fn take_for_shutdown(&self) -> Option<EmbeddedHub> {
        let hub = self.hub.lock().ok()?.take()?;
        // Stop scheduling work immediately, even if the async cleanup has to wait.
        hub.cancel.cancel();
        Some(hub)
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

fn resolve_data_dir(app: &AppHandle) -> PathBuf {
    if let Ok(custom) = std::env::var("LUMEN_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    let target = std::env::var_os("LOCALAPPDATA")
        .map(|base| PathBuf::from(base).join("Lumen").join("data"))
        .or_else(|| app.path().app_local_data_dir().ok().map(|p| p.join("data")))
        .unwrap_or_else(|| PathBuf::from("./data"));

    seed_existing_data_if_needed(&target);
    target
}

/// On first launch of the installed desktop app, seamlessly copy any previously
/// imported hosts (`meta.db`) and weekly metric shards (`metrics-*.db`) from the
/// workspace `data` directory so existing configuration & history carry over.
fn seed_existing_data_if_needed(target: &Path) {
    if target.join("meta.db").exists() {
        return;
    }
    let Some(seed_raw) = option_env!("LUMEN_SEED_DATA_DIR") else {
        return;
    };
    let seed_dir = Path::new(seed_raw);
    if !seed_dir.join("meta.db").exists() {
        return;
    }
    if let Err(err) = std::fs::create_dir_all(target) {
        warn!(%err, dir = %target.display(), "Failed to create AppData directory for seed copy");
        return;
    }
    let Ok(entries) = std::fs::read_dir(seed_dir) else {
        return;
    };
    let mut copied = 0_usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("meta.db") || name.starts_with("metrics-") {
            let dest = target.join(&name);
            if !dest.exists() && std::fs::copy(&path, &dest).is_ok() {
                copied += 1;
            }
        }
    }
    if copied > 0 {
        info!(
            copied,
            from = %seed_dir.display(),
            to = %target.display(),
            "Seeded initial desktop telemetry database from existing Lumen data"
        );
    }
}

fn open_folder(path: &Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

#[cfg(windows)]
fn open_url_in_browser(url: &str) -> Result<(), &'static str> {
    use std::ptr::null;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

    let target: Vec<u16> = url.encode_utf16().chain([0]).collect();
    // SAFETY: target is nul-terminated and lives until the call returns. The
    // shell receives a URL and no parameters. Values <= 32 indicate failure.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            windows_sys::w!("open"),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize > 32 {
        Ok(())
    } else {
        Err("browser_unavailable")
    }
}

#[cfg(not(windows))]
fn open_url_in_browser(url: &str) -> Result<(), &'static str> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener)
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|_| "browser_unavailable")
}

// The WebView can select a guide by name, never pass a URL to the shell.
fn guide_url(guide: &str) -> Option<&'static str> {
    static LINKS: std::sync::LazyLock<serde_json::Value> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../web/src/lib/monitor/guideLinks.json"))
            .expect("valid notification guide links")
    });
    LINKS
        .get(guide)?
        .as_str()
        .filter(|url| url.starts_with("https://"))
}

fn guide_capability(origin: String) -> tauri::ipc::CapabilityBuilder {
    tauri::ipc::CapabilityBuilder::new("notification-guides")
        .window("main")
        .local(false)
        .remote(origin)
        .permission("allow-open-notification-guide")
}

#[tauri::command]
fn open_notification_guide(guide: &str) -> Result<(), &'static str> {
    open_url_in_browser(guide_url(guide).ok_or("unknown_guide")?)
}

#[cfg(test)]
mod guide_tests;

fn env_parse<T: std::str::FromStr>(key: &str, default: T) -> T {
    std::env::var(key)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                "lumen_desktop=info,lumen_hub=info,lumen_collector=info".into()
            }),
        )
        .init();

    let start_minimized = std::env::args().any(|a| a == "--minimized");

    tauri::Builder::default()
        // Single-instance MUST be registered first so a second launch wakes the existing window.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![open_notification_guide])
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .setup(move |app| {
            let handle = app.handle().clone();
            let data_dir = resolve_data_dir(&handle);
            let window_ctrl = Arc::new(DesktopWindowController::new(handle.clone(), &data_dir));

            // Loopback-only embedded Hub (fixed preferred port 19900 so WebView2 localStorage
            // persists theme/language cleanly, with automatic fallback if busy).
            let cfg = HubConfig {
                auth_required: false,
                bind_ip: [127, 0, 0, 1],
                port: env_parse("LUMEN_DESKTOP_PORT", 19900),
                fallback_ports: true,
                mcp_port: env_parse("LUMEN_MCP_PORT", 0),
                sample_secs: env_parse("LUMEN_SAMPLE_SECS", 2).max(1),
                flush_secs: env_parse("LUMEN_FLUSH_SECS", 5),
                ssh_interval_secs: env_parse("LUMEN_SSH_INTERVAL_SECS", 8).max(3),
                retention_days: env_parse("LUMEN_RETENTION_DAYS", 90),
                data_dir: data_dir.clone(),
                host_root: None,
                agent_token: None,
                desktop_window: Some(window_ctrl.clone()),
            };

            // Run `start_hub` on a Tokio worker thread (never the main UI thread):
            // `sysinfo` uses Windows COM in MTA mode, while WebView2 / OLE requires STA on the GUI thread.
            let hub = tauri::async_runtime::block_on(tauri::async_runtime::spawn(start_hub(cfg)))
                .map_err(|e| std::io::Error::other(format!("Hub startup task failed: {e}")))?
                .map_err(|e| {
                    std::io::Error::other(format!("Failed to start embedded Lumen Hub: {e}"))
                })?;
            let hub_url = hub.url();
            info!(url = %hub_url, data_dir = %data_dir.display(), "Embedded Lumen Hub ready");

            app.manage(HubState {
                hub: Mutex::new(Some(hub)),
                url: hub_url.clone(),
                data_dir: data_dir.clone(),
                window: window_ctrl.clone(),
            });

            // Build native system tray with show/hide, autostart toggle, zoom reset, data folder, and clean exit
            let autostart_enabled = app.autolaunch().is_enabled().unwrap_or(false);
            let mi_show = MenuItem::with_id(app, "show", "显示主窗口", true, None::<&str>)?;
            let mi_hide = MenuItem::with_id(app, "hide", "最小化到托盘", true, None::<&str>)?;
            let sep1 = PredefinedMenuItem::separator(app)?;
            let mi_autostart = CheckMenuItem::with_id(
                app,
                "autostart",
                "开机自动启动",
                true,
                autostart_enabled,
                None::<&str>,
            )?;
            let mi_reset_zoom =
                MenuItem::with_id(app, "reset_zoom", "重置界面缩放 (100%)", true, None::<&str>)?;
            let mi_data = MenuItem::with_id(app, "open_data", "打开数据目录", true, None::<&str>)?;
            let mi_browser =
                MenuItem::with_id(app, "open_browser", "在浏览器中打开", true, None::<&str>)?;
            let sep2 = PredefinedMenuItem::separator(app)?;
            let mi_quit = MenuItem::with_id(app, "quit", "退出 Lumen", true, None::<&str>)?;

            let tray_menu = Menu::with_items(
                app,
                &[
                    &mi_show,
                    &mi_hide,
                    &sep1,
                    &mi_autostart,
                    &mi_reset_zoom,
                    &mi_data,
                    &mi_browser,
                    &sep2,
                    &mi_quit,
                ],
            )?;

            let autostart_item = mi_autostart.clone();
            let mut tray_builder = TrayIconBuilder::with_id("lumen-tray")
                .tooltip("Lumen · Homelab Telemetry")
                .menu(&tray_menu)
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                })
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "show" => show_main_window(app),
                    "hide" => {
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.hide();
                        }
                    }
                    "autostart" => {
                        let mgr = app.autolaunch();
                        let currently = mgr.is_enabled().unwrap_or(false);
                        let res = if currently {
                            mgr.disable()
                        } else {
                            mgr.enable()
                        };
                        match res {
                            Ok(()) => {
                                let now = mgr.is_enabled().unwrap_or(!currently);
                                let _ = autostart_item.set_checked(now);
                                info!(enabled = now, "Updated Windows autostart setting");
                            }
                            Err(err) => {
                                error!(%err, "Failed to toggle autostart");
                            }
                        }
                    }
                    "reset_zoom" => {
                        let st = app.state::<HubState>();
                        let _ = st.window.set_zoom(1.0);
                    }
                    "open_data" => {
                        let st = app.state::<HubState>();
                        open_folder(&st.data_dir);
                    }
                    "open_browser" => {
                        let st = app.state::<HubState>();
                        if let Err(err) = open_url_in_browser(&st.url) {
                            warn!(err, "Cannot open the dashboard in the default browser");
                        }
                    }
                    "quit" => {
                        let st = app.state::<HubState>();
                        if let Some(hub) = st.take_for_shutdown() {
                            info!("Exiting Lumen Desktop — flushing metrics to disk");
                            // Leave the window event loop free to finish in-flight UI requests.
                            // Taking the handle once also prevents a second click skipping the flush.
                            let app = app.clone();
                            tauri::async_runtime::spawn(async move {
                                hub.shutdown().await;
                                app.exit(0);
                            });
                        }
                    }
                    _ => {}
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            tray_builder.build(app)?;

            // Create main native window pointing directly at embedded Lumen Hub
            app.add_capability(guide_capability(hub_url.clone()))?;
            let parsed_url = url::Url::parse(&hub_url)?;
            let builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(parsed_url))
                .title("Lumen")
                .inner_size(1360.0, 860.0)
                .min_inner_size(800.0, 560.0)
                .resizable(true)
                .maximizable(true)
                .minimizable(true)
                .center()
                .visible(!start_minimized);
            let builder = match window_ctrl.get_theme().and_then(native_theme) {
                Some(theme) => builder
                    .theme(Some(theme))
                    .background_color(window_background(theme)),
                None => builder,
            };

            // Only the WebView hosting this instance's loopback Hub owns the caption.
            // Resolve the origin after binding since the preferred port may be busy.
            #[cfg(windows)]
            let builder = {
                app.add_capability(
                    tauri::ipc::CapabilityBuilder::new("main-desktop")
                        .window("main")
                        .local(false)
                        .remote(hub_url.clone())
                        .permission("updater:allow-check")
                        .permission("updater:allow-download-and-install")
                        .permission("core:resources:allow-close")
                        .permission("core:window:allow-start-dragging")
                        .permission("core:window:allow-internal-toggle-maximize")
                        .permission("core:window:allow-is-maximized")
                        .permission("core:window:allow-toggle-maximize")
                        .permission("core:window:allow-minimize")
                        .permission("core:window:allow-close"),
                )?;
                builder
                    .decorations(false)
                    .shadow(true)
                    .initialization_script(
                        "Object.defineProperty(window, '__LUMEN_CAPTION__', { value: true });",
                    )
            };
            let win = builder.build()?;
            if let Ok(theme) = win.theme() {
                let _ = win.set_background_color(Some(window_background(theme)));
            }

            window_ctrl.apply_saved();

            if !start_minimized {
                let _ = win.set_focus();
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::ThemeChanged(theme) = event {
                if let Some(win) = window.get_webview_window("main") {
                    let _ = win.set_background_color(Some(window_background(*theme)));
                }
            }
            // Clicking the top-right × hides to the system tray instead of killing telemetry
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building Lumen Desktop")
        .run(|app, event| {
            // On Windows, Tao delivers Exit directly on WM_ENDSESSION and
            // terminates the process as soon as this callback returns.
            if !matches!(event, tauri::RunEvent::Exit) {
                return;
            }
            let Some(hub) = app
                .try_state::<HubState>()
                .and_then(|st| st.take_for_shutdown())
            else {
                return;
            };
            tauri::async_runtime::block_on(async move {
                let result = tokio::time::timeout(Duration::from_secs(2), hub.shutdown()).await;
                if result.is_err() {
                    warn!("Timed out waiting for Lumen Hub to stop during session exit");
                }
            });
        });
}
