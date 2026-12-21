# Lumen

Lightweight, single-binary homelab & GPU telemetry platform built with **Rust (Axum + Tokio + NVML)** and **Svelte 5 + TypeScript + Tailwind CSS v4 + uPlot**.

## Highlights
- **Single binary, ~15–25 MB RAM**: Web dashboard (`:9800`), REST/SSE API, embedded Svelte 5 UI, and read-only MCP server (`:9810/mcp`) run in one compiled Rust process.
- **Direct NVML GPU telemetry**: Calls `nvml.dll` / `libnvidia-ml.so.1` in-process (<1 ms, zero `nvidia-smi` forks).
- **Zero-ops sharded storage**: Metadata in `meta.db` (SQLite WAL), metrics in weekly shards (`metrics-YYYY-Www.db`) flushed in batched async transactions; retention cleanup deletes expired shard files in O(1).
- **Native macOS / OrbStack-inspired UI**: System, light and dark themes, 8 dedicated views, per-GPU small-multiples & stacked VRAM charts, synchronized `uPlot` crosshairs with zero-jitter floating tooltips, cached on-demand directory space explorer, full-lifecycle Docker control & live log drawer, `~/.ssh/config` auto-discovery & import, `Cmd/Ctrl + K` command palette, bilingual ZH/EN.
- **Native Windows Desktop App (Tauri v2 + WebView2)**: Embedded `lumen-hub`, system tray close-to-background, single-instance guard, one-click Windows autostart, signed in-app updates, and NSIS/MSI installers.

## SSH host status

An SSH node stays online for 30 seconds after a successful sample or SSH health check. If a Linux probe such as Docker, GPU, or disk usage times out, Lumen shows a warning and keeps the completed readings. When the entire collection fails, the hub checks the remote shell separately. A successful check keeps the node online and labels any previous snapshot with its original timestamp. The check adds no history points and triggers no metric alerts.

## Alerts and notifications

[通知配置指南（中文）](docs/notifications.zh-CN.md) · [飞书群机器人](docs/notifications.zh-CN.md#飞书群机器人) · [Telegram](docs/notifications.zh-CN.md#telegram) · [n8n](docs/notifications.zh-CN.md#n8n)

Open **Hosts & Alerts → Incidents** to see active and past alerts. Details show nearby events on the same host within 15 minutes on either side, using the latest 100 events. In **Settings → Alert rules**, 11 of 18 presets start enabled. They cover lost contact (60 seconds since last contact), collection failures, reboots, a newly read-only Linux root filesystem, memory and disk usage, GPU disappearance and thermal throttling, plus container exits, sustained restarts and failed health checks. Two distinct normal readings confirm recovery. First connection, reboots, abnormal container exits and kernel faults are one-time events.

Opt in to first connection, physical disk latency, CPU, GPU temperature, utilization or VRAM policies as needed. **Linux kernel events** requires an SSH host with Python 3, journalctl and permission to read kernel messages. The first successful read sets a baseline. Later reads scan the latest 256 kernel entries for new faults within 15 minutes. Only timestamps, categories and counts reach the hub. Logs can be missing after a hard lockup or power loss.

In **Settings → Alert rules** and **Settings → Notifications**, choose **System defaults** or a host. Hosts follow the system by default. Each section can independently use **Custom** to make a private copy of the current rules or channels, including stored credentials. Switching back preserves the copy. Changes to system settings only affect hosts following those settings. To mute one host while keeping its incidents, choose **Custom** under Notifications and turn off **Allow notifications**. To record only specific events silently, use **Event notifications**. Muting cancels matching queued messages, retries and reminders. Unmuting does not replay past messages.

Under **Settings → Notifications → Notification channels**, choose a channel and severity. Select **Alerts and recovery** to receive reconnection and resolution times. Each channel can also send one reminder for a critical incident still active 30 minutes after successful delivery. The hub must be running to monitor hosts. Its SQLite queue survives restarts and retries transient delivery failures up to four times. **Send test** sends one real message, even for a paused channel. Manual tests and legacy per-rule webhooks bypass retries.

- **[Feishu](https://open.feishu.cn/document/client-docs/bot-v3/add-custom-bot?lang=zh-CN)** — Add a custom bot to the destination group and paste its webhook. If the group requires signatures, enter its signing secret. Messages have no fixed footer. If your bot requires the keyword `Lumen`, set up signature verification and remove that keyword requirement.
- **[Telegram](https://core.telegram.org/bots/api#sendmessage)** — Use `/newbot` with @BotFather and send `/start` to your new bot. For groups, add the bot and send `/start@botname`. Enter the token, then select **Find chats** or supply the chat ID and optional topic ID. Use the manual ID if another service already uses the bot's webhook or polls for updates.
- **Webhook** — A trusted endpoint receives an HTTP POST with JSON fields `text`, `content` and `event`. A test sends `event: null`. Use HTTPS and return a 2xx status.

Keep the hub on a trusted network. The standalone API does not authenticate dashboard users. Windows protects new channel credentials with the current user's DPAPI account. Other platforms and legacy per-rule webhooks store credentials in plaintext in `meta.db`. Restrict access to the data directory and backups. Legacy per-rule webhooks run only for hosts using system notifications.

## Windows downloads and updates

Get the [latest Windows x64 release](https://github.com/scflow/lumen/releases/latest). For an existing installation, use the same installer format for the first upgrade to v0.2.0. From v0.2.0 onward, open **Settings → Check for updates**, read the release notes and select **Update now**. The desktop app verifies the installer signature and version, then restarts after installation. The browser dashboard displays release notes and a link to GitHub.

**Elapsed** shows time since a process started, including time before it began using a GPU. Values refresh with each host sample. A dash means the host could not report the start time or uses an older agent.

## Windows builds and releases

Use PowerShell 7 at the repository root. Install the web dependencies once with `npm ci --prefix web`. The build script reads the version from Tauri, checks the Rust workspace and web package versions, then builds the embedded frontend and desktop application.

```powershell
./deploy/build-windows.ps1 -NoBundle   # Desktop executable only
./deploy/build-windows.ps1             # Desktop executable and both installers
./deploy/build-windows.ps1 -Sign       # Also sign the update and create its manifest
```

Each version has its own output directory, for example `target/v0.3.0/release/`. Cargo shares intermediate build files across versions. Before the next release, bump the versions in `Cargo.toml`, `crates/desktop/tauri.conf.json` and `web/package.json`, refresh both lockfiles and write `docs/releases/v<version>.md`. Use a new version for each distributed build.

For signed updates, provide the matching Tauri signing key through the standard signing environment variables or the current Windows account’s encrypted key. Keep it outside the repository and back it up securely.

Publish the installers from `release/bundle/nsis/` and `release/bundle/msi/` together with `release/bundle/latest.json` and `release/bundle/SHA256SUMS.txt` in a stable GitHub Release tagged `v<version>`. Use the same [release notes](docs/releases/) for GitHub and the in-app updater.

## Quick Start (Local Development)

```powershell
# 1. Build embedded frontend
cd web
npm install
npm run build

# 2. Run Hub (dashboard on http://127.0.0.1:9800, MCP on :9810/mcp)
cd ..
cargo run --release --bin lumen-hub
```

## Quick Start (Docker Desktop / WSL2 + NVIDIA GPU)

```powershell
docker compose -f deploy/docker-compose.yml -f deploy/docker-compose.wsl.yml -f deploy/docker-compose.gpu.yml up -d --build
```

## Remote Node (`lumen-agent`)

```bash
LUMEN_HUB_URL=http://<hub-ip>:9800 LUMEN_HOST_ID=$(hostname) ./lumen-agent
```
