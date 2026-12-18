# Lumen

Lightweight, single-binary homelab & GPU telemetry platform built with **Rust (Axum + Tokio + NVML)** and **Svelte 5 + TypeScript + Tailwind CSS v4 + uPlot**.

## Highlights
- **Single binary, ~15–25 MB RAM**: Web dashboard (`:9800`), REST/SSE API, embedded Svelte 5 UI, and read-only MCP server (`:9810/mcp`) run in one compiled Rust process.
- **Direct NVML GPU telemetry**: Calls `nvml.dll` / `libnvidia-ml.so.1` in-process (<1 ms, zero `nvidia-smi` forks).
- **Zero-ops sharded storage**: Metadata in `meta.db` (SQLite WAL), metrics in weekly shards (`metrics-YYYY-Www.db`) flushed in batched async transactions; retention cleanup deletes expired shard files in O(1).
- **Native macOS / OrbStack-inspired UI**: System, light and dark themes, 8 dedicated views, per-GPU small-multiples & stacked VRAM charts, synchronized `uPlot` crosshairs with zero-jitter floating tooltips, cached on-demand directory space explorer, full-lifecycle Docker control & live log drawer, `~/.ssh/config` auto-discovery & import, `Cmd/Ctrl + K` command palette, bilingual ZH/EN.
- **Native Windows Desktop App (Tauri v2 + WebView2)**: Embedded `lumen-hub`, system tray close-to-background, single-instance guard, one-click Windows autostart, and signed in-app updates, and NSIS/MSI installers.

## Windows downloads and updates

Get the [latest Windows x64 release](https://github.com/scflow/lumen/releases/latest). For an existing installation, use the same installer format for the first upgrade to v0.2.0. From v0.2.0 onward, open **Settings → Check for updates**, read the release notes and select **Update now**. The desktop app verifies the installer signature and version, then restarts after installation. The browser dashboard displays release notes and a link to GitHub.

**Elapsed** shows time since a process started, including time before it began using a GPU. Values refresh with each host sample. A dash means the host could not report the start time or uses an older agent.

## Native Windows Installer (Tauri v2)

```powershell
cd web
npm install
cd ..\crates\desktop
..\..\web\node_modules\.bin\tauri.cmd build
```

Installers are emitted under `target\release\bundle\nsis\` and `target\release\bundle\msi\`.

### Publishing a signed update

Use the same version in the workspace, Tauri configuration and web package. After building both installers, run the following from the repository root with PowerShell 7 and the matching Tauri signing key available through the standard signing environment variables or the local Windows account's encrypted key.

```powershell
./deploy/sign-windows-release.ps1 -NotesFile ./release-notes.md
```

Attach both installers, `latest.json` and `SHA256SUMS.txt` from the bundle directory to the same stable GitHub Release, tagged `v<version>`. Use the same notes file for the GitHub release body. Keep the signing key outside the repository and back it up securely.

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
