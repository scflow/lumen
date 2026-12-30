# Lumen

Lightweight, single-binary homelab & GPU telemetry platform built with **Rust (Axum + Tokio + NVML)** and **Svelte 5 + TypeScript + Tailwind CSS v4 + uPlot**.

## Highlights
- **Single binary, ~15–25 MB RAM**: Web dashboard (`:9800`), REST/SSE API, embedded Svelte 5 UI, and read-only MCP server (`:9810/mcp`) run in one compiled Rust process.
- **Direct NVML GPU telemetry**: Calls `nvml.dll` / `libnvidia-ml.so.1` in-process (<1 ms, zero `nvidia-smi` forks).
- **Zero-ops sharded storage**: Metadata in `meta.db` (SQLite WAL), metrics in weekly shards (`metrics-YYYY-Www.db`) flushed in batched async transactions; retention cleanup deletes expired shard files in O(1).
- **Native macOS / OrbStack-inspired UI**: System, light and dark themes, dedicated views, per-GPU small-multiples & stacked VRAM charts, synchronized `uPlot` crosshairs with zero-jitter floating tooltips, cached on-demand directory space explorer, full-lifecycle Docker control & live log drawer, `~/.ssh/config` auto-discovery & import, `Cmd/Ctrl + K` command palette, bilingual ZH/EN.
- **Native Windows Desktop App (Tauri v2 + WebView2)**: Embedded `lumen-hub`, system tray close-to-background, single-instance guard, one-click Windows autostart, signed in-app updates, and NSIS/MSI installers.

## SSH host status

An SSH node stays online for 30 seconds after a successful sample or SSH health check. If a Linux probe such as Docker, GPU, or disk usage times out, Lumen shows a warning and keeps the completed readings. When the entire collection fails, the hub checks the remote shell separately. A successful check keeps the node online and labels any previous snapshot with its original timestamp. The check adds no history points and triggers no metric alerts.

### NVIDIA driver updates

If the running Linux kernel driver and the default NVML library disagree, Lumen tries the versioned system library matching the loaded driver. The SSH probe can also use a trusted copy installed by the SSH user at `~/.local/share/lumen/nvml/libnvidia-ml.so.<kernel-driver-version>`. Use the exact version in `/sys/module/nvidia/version`. No system symlinks or environment changes are required.

For non-root SSH accounts, the probe can recover a temporary nvitop library still mapped by a process belonging to the same user, including a worker that outlived nvitop. It requires a private `/tmp/nvitop-<version>.<suffix>/` directory, checks ownership and the mapped device and inode, then validates the loaded driver version and GPU count through NVML. It never searches arbitrary files in `/tmp`. **Using driver-matched NVML** indicates that charts, history and alerts have live readings. The GPU view identifies the library source. The mismatch warning persists until the default library works again.

By default, after the temporary library returns a UUID and valid total memory for every visible GPU, the probe saves a single private copy per driver version on that SSH host at the path above. The next sample can use the copy even after all workers exit. The probe never overwrites a file. The SSH user must own the path from the home directory down, with no symlinks or group or other write access. If caching fails, temporary monitoring can continue while the mapped file is available.

Set `LUMEN_SSH_NVML_CACHE=0` on the Hub to disable writes while keeping existing copies usable. Set it to `1` to also save a healthy, versioned, root-owned system NVML from `/usr/lib` or `/lib` ahead of a future driver upgrade. Restart the Hub after changing this setting. The probe never downloads libraries. Without a matching local copy or a qualifying live mapping, a version number alone cannot recover telemetry.

If NVML remains unavailable, Lumen displays the kernel device list separately and records a collection issue. This list cannot establish GPU health. Missing readings stay empty and do not trigger or clear GPU alerts. On an SSH host, **GPUs → Check CUDA memory** requests a one-time free/total reading by UUID. It briefly creates CUDA contexts, can consume GPU memory and requires Python 3, GNU timeout and a working CUDA driver. The result stays out of history and alerts.

The **GPU driver issue** warning is enabled by default. Lumen keeps it active when a compatible library restores telemetry. Two consecutive complete GPU samples from the default NVML library clear the warning. A timeout, an empty device list or restarting the hub cannot clear it.

## Temperature

Open **Views → Temperature** and use the dashboard time range (15 minutes to 7 days). On hosts with multiple sensor groups the chart shows each group's highest temperature per interval. Select a group to compare devices or expand a GPU row to compare its core and memory. The table uses raw samples for the mean, peak and peak time. The five-minute change needs a reading within 20 seconds of the reference time. Missing readings and intervals stay blank.

Linux and OpenWrt use readable hwmon and thermal sensors. NVIDIA memory temperature depends on NVML and the card. CPU limits come from the sensor itself. CPU thermal events use changes in per-package counters, while GPU thermal counts represent samples with a thermal slowdown flag. Old GPU core history remains visible. Additional sensors start recording with the first supported sample.

## Hardware & drivers

The hub stores a baseline for each host and its latest 200 changes. Identical checks leave both hardware tables untouched, including after a restart. Normal metrics history continues independently. Kernel version, boot ID and GPU collection mode follow regular samples. The detailed inventory runs every five minutes.

Linux SSH and local Linux collectors use Python 3 to read display adapters, physical network interfaces, disks and storage controllers. Windows collectors use CIM. Driver versions, firmware and library paths depend on the device, available tools and permissions. If a group cannot be read, Lumen keeps the last known devices. Version updates appear in the timeline. Two complete inventories must confirm device loss, driver detachment, device errors or a network link going down or slowing before a hardware alert fires. The hub never installs drivers, replaces libraries or reboots hosts.

## Alerts and notifications

[通知配置指南（中文）](docs/notifications.zh-CN.md) · [飞书群机器人](docs/notifications.zh-CN.md#飞书群机器人) · [Telegram](docs/notifications.zh-CN.md#telegram) · [n8n](docs/notifications.zh-CN.md#n8n)

Open **Hosts & Alerts → Incidents** to see active and past alerts. Details show nearby events on the same host within 15 minutes on either side, using the latest 100 events. In **Settings → Alert rules**, 12 of 19 presets start enabled. They cover lost contact (60 seconds since last contact), collection failures, reboots, confirmed hardware faults, a newly read-only Linux root filesystem, memory and disk usage, GPU disappearance and thermal throttling, plus container exits, sustained restarts and failed health checks. Two distinct normal readings confirm recovery. First connection, reboots, hardware faults, abnormal container exits and kernel faults are one-time events.

Opt in to first connection, physical disk latency, CPU, GPU temperature, utilization or VRAM policies as needed. **Linux kernel events** requires an SSH host with Python 3, journalctl and permission to read kernel messages. The first successful read sets a baseline. Later reads scan the latest 256 kernel entries for new faults within 15 minutes. Only timestamps, categories and counts reach the hub. Logs can be missing after a hard lockup or power loss.

In **Settings → Alert rules** and **Settings → Notifications**, choose **System defaults** or a host. Hosts follow the system by default. Each section can independently use **Custom** to make a private copy of the current rules or channels, including stored credentials. Switching back preserves the copy. Changes to system settings only affect hosts following those settings. To mute one host while keeping its incidents, choose **Custom** under Notifications and turn off **Allow notifications**. To record only specific events silently, use **Event notifications**. Muting cancels matching queued messages, retries and reminders. Unmuting does not replay past messages.

Under **Settings → Notifications → Notification channels**, choose a channel and severity. Select **Alerts and recovery** to receive reconnection and resolution times. Each channel can also send one reminder for a critical incident still active 30 minutes after successful delivery. The hub must be running to monitor hosts. Its SQLite queue survives restarts and retries transient delivery failures up to four times. **Send test** sends one real message, even for a paused channel. Manual tests and legacy per-rule webhooks bypass retries.

- **[Feishu](https://open.feishu.cn/document/client-docs/bot-v3/add-custom-bot?lang=zh-CN)** — Add a custom bot to the destination group and paste its webhook. If the group requires signatures, enter its signing secret. Messages have no fixed footer. If your bot requires the keyword `Lumen`, set up signature verification and remove that keyword requirement.
- **[Telegram](https://core.telegram.org/bots/api#sendmessage)** — Use `/newbot` with @BotFather and send `/start` to your new bot. For groups, add the bot and send `/start@botname`. Enter the token, then select **Find chats** or supply the chat ID and optional topic ID. Use the manual ID if another service already uses the bot's webhook or polls for updates.
- **Webhook** — A trusted endpoint receives an HTTP POST with JSON fields `text`, `content` and `event`. A test sends `event: null`. Use HTTPS and return a 2xx status.

Keep the hub on a trusted network. Standalone Hub authentication is opt-in with `LUMEN_AUTH_REQUIRED=1` and enabled in the supplied Armbian profile. Windows protects new channel credentials with the current user's DPAPI account. Other platforms and legacy per-rule webhooks store credentials in plaintext in `meta.db`. Restrict access to the data directory and backups. Legacy per-rule webhooks run only for hosts using system notifications.

## Windows downloads and updates

Get the [latest Windows x64 release](https://github.com/scflow/lumen/releases/latest). For an existing installation, use the same installer format for the first upgrade to v0.2.0. From v0.2.0 onward, open **Settings → Check for updates**, read the release notes and select **Update now**. The desktop app verifies the installer signature and version, then restarts after installation. The browser dashboard displays release notes and a link to GitHub.

**Elapsed** shows time since a process started, including time before it began using a GPU. Values refresh with each host sample. A dash means the host could not report the start time or uses an older agent.

## Windows builds and releases

The Windows desktop app includes the same SSH probe and GPU views as the ARM64 Hub. Local Windows monitoring uses NVML for live NVIDIA readings. The background CIM inventory also supplies PCI adapter names and driver versions, including AMD and Intel. These appear after the first successful hardware scan. Lumen excludes Windows ROOT and SWD display outputs from GPU monitoring, hardware inventory and the change timeline. See the [GPU support matrix](docs/linux-gpu-detection.zh-CN.md) for driver-specific limits.

Use PowerShell 7 at the repository root. Install the web dependencies once with `npm ci --prefix web`. The build script reads the version from Tauri, checks the Rust workspace and web package versions, then builds the embedded frontend and desktop application.

```powershell
./deploy/build-windows.ps1 -NoBundle   # Desktop executable only
./deploy/build-windows.ps1             # Desktop executable and both installers
./deploy/build-windows.ps1 -Sign       # Also sign the update and create its manifest
./deploy/build-windows.ps1 -Sign -ExistingBundle  # Sign previously tested installers with recorded SHA256SUMS.txt
```

Each version has its own output directory, for example `target/v0.3.0/release/`. Cargo shares intermediate build files across versions. Before the next release, bump the versions in `Cargo.toml`, `crates/desktop/tauri.conf.json` and `web/package.json`, refresh both lockfiles and write `docs/releases/v<version>.md`. Use a new version for each distributed build.

For signed updates, provide the matching Tauri signing key through the standard signing environment variables or the current Windows account’s encrypted key. Keep it outside the repository and back it up securely.

Publish the installers from `release/bundle/nsis/` and `release/bundle/msi/` together with `release/bundle/latest.json` and `release/bundle/SHA256SUMS.txt` in a stable GitHub Release tagged `v<version>`. Use the same [release notes](docs/releases/) for GitHub and the in-app updater.

## Armbian ARM64 server

The [systemd unit](deploy/linux/lumen-hub.service) runs as the unprivileged `lumen` user. The [sample environment](deploy/linux/lumen.env) binds to `127.0.0.1:9800`, requires dashboard sign-in, disables MCP and keeps the data under `/var/lib/lumen`. Keep the Hub on loopback. Access it through an SSH forward or the [private HTTPS gateways](#private-https-gateways).

### Build and transfer

Build the frontend with Node.js 22 on the workstation. Run the ARM64 build script in Linux or WSL with Rust and the `aarch64-unknown-linux-gnu` target installed. A Debian or Ubuntu x86-64 build host also needs `gcc-aarch64-linux-gnu` and `libc6-dev-arm64-cross`. The box needs systemd, glibc, CA certificates and an OpenSSH client for remote polling.

```powershell
npm ci --prefix web
npm --prefix web run build
wsl -d Ubuntu-24.04 --exec bash deploy/linux/build-arm64.sh
$version = (Get-Content -Raw web/package.json | ConvertFrom-Json).version
$out = "target/v$version/release"
$stage = ssh root@N1 'mktemp -d /tmp/lumen-upload.XXXXXXXX'
if ($LASTEXITCODE -ne 0 -or $stage -notmatch '^/tmp/lumen-upload\.[a-zA-Z0-9]{8}$') { throw 'Staging failed' }
scp "$out/lumen-hub" "$out/lumen-hub.sha256" deploy/linux/lumen.env deploy/linux/lumen-hub.service deploy/linux/follow-n1.conf "root@N1:$stage/"
Write-Output "Staged v$version in $stage"
```

### First installation

Replace `N1` with the SSH alias for your board. On the board as root, change into the printed staging directory and use the version just built. These commands assume a fresh install.

```bash
set -eu
version=v0.3.12
sha256sum -c lumen-hub.sha256
useradd --system --user-group --home-dir /var/lib/lumen --no-create-home --shell /usr/sbin/nologin lumen
install -d /opt/lumen/releases/"$version"
install -m 0755 lumen-hub /opt/lumen/releases/"$version"/lumen-hub
ln -s "releases/$version" /opt/lumen/current
install -d -m 0750 /etc/lumen
install -m 0600 lumen.env /etc/lumen/lumen.env
install -d -o lumen -g lumen -m 0700 /var/lib/lumen
install -m 0644 lumen-hub.service /etc/systemd/system/lumen-hub.service
systemctl daemon-reload
systemctl enable --now lumen-hub
curl --retry 5 --retry-connrefused -fsS http://127.0.0.1:9800/healthz
```

### Dashboard login

For an existing v0.3.1 installation, add `LUMEN_AUTH_REQUIRED=1` to `/etc/lumen/lumen.env` before restarting with the new binary. Keep `LUMEN_MCP_PORT=0`. The Hub rejects a nonzero MCP port when sign-in is required. The Windows desktop client keeps its current local access.

1. Open the SSH tunnel below and visit [the dashboard](http://127.0.0.1:19800/). Refresh any tabs left open during the upgrade.
2. In a second terminal, run `ssh root@N1 'cat /var/lib/lumen/setup-code'`. Paste the one-time code into the setup form and choose a password of 8–128 characters for `admin`. Keep the code private. It is invalidated after setup and its file is removed.
3. Use **Settings → General → Change password** to rotate the password. Other sessions are revoked. **Sign out** in the sidebar closes the current session and its live streams.

The Hub stores a salted PBKDF2-HMAC-SHA256 verifier in `meta.db`. Browser sessions use HttpOnly cookies and expire after 12 hours or on Hub restart. Five failed attempts within a minute temporarily limit sign-ins for the single account. To recover a lost password, stop the service, back up the data directory, and remove only the `dashboard_admin` row from `meta.db` as the service user. Restart with authentication still enabled and use the new setup code.

Health checks and static assets remain public. Agent updates require an independent `LUMEN_AGENT_TOKEN` when sign-in is enabled. The dashboard cookie cannot authorize agent uploads. Use HTTPS if serving through a non-loopback listener, where the session cookie requires a secure connection. A rollback to v0.3.1 removes login protection, so keep the SSH-only binding.

### Access and operation

On the workstation, run `ssh -NT -o ExitOnForwardFailure=yes -L 127.0.0.1:19800:127.0.0.1:9800 N1` and open [the dashboard](http://127.0.0.1:19800/). Keep the SSH session open while browsing. The Hub continues monitoring after it closes. Agents on other machines cannot reach a loopback-only listener directly. For outbound SSH polling, provision separate monitoring credentials and an SSH config for the service account in `/var/lib/lumen/.ssh`.

The supplied profile samples locally every 10 seconds and polls SSH hosts every 15 seconds. `LUMEN_FLUSH_SECS` sets the metric commit interval (1–300 seconds, default 5, profile 120). A batch of 128 samples commits sooner. Graceful shutdown flushes pending data. Power loss can discard uncommitted samples. Retention is at least 7 days and removes whole weekly files, so allow space for roughly two weeks at the 7-day setting. Archive completed shards separately if you need them longer.

The ARM profile sets `LUMEN_SSH_PERSISTENT=1` to keep one SSH shell per monitored host. Lumen sends each built-in collection script when the shell starts or the probe changes. Later samples reuse the script in memory. No agent or script file is installed on the monitored machine. Timeout, disconnect and host removal discard the shell. Connection tests, on-demand scans and Docker actions run separately. To enable this on an existing installation, set the variable in `/etc/lumen/lumen.env` and restart `lumen-hub`. Set it to `0` to restore one SSH invocation per poll. Installations without this variable keep the original behavior.

### Temperature monitoring on Armbian

Open **Views → Temperature** and select the local host. On a Phicomm N1, the Amlogic hardware monitor and the CPU thermal zone can report the same SoC sensor. Lumen displays it once. The 15-minute chart follows the 10-second local sampling interval in the ARM profile. Missing readings leave gaps. Earlier GPU core readings stay available after an upgrade. New sensors start their history with the first successful sample.

Install Python 3 on the box for the hardware inventory and on monitored Linux machines for the hardware and GPU probes. The SoC probe reads sysfs directly through the shell. Keep `ProtectSystem=strict` enabled when using the N1 SSH profile. When systemd exposes a read-only view of the filesystem to the service, Lumen checks PID 1's mount information for the same root device and path.

### GPU monitoring on Linux

For the Phicomm N1, open **Views → GPU** to see the Mali-450, its Lima driver, runtime power state, cumulative awake and suspended times, and the clock settings reported by devfreq. The panel shows live readings only. The hardware inventory records device and driver changes. The probe shares the temperature sampling shell for local and SSH hosts. No render group membership or GPU profiling is required.

A sleeping device can retain a reported clock setting. Awake time includes idle time. **Temperature** shows GPU thermal zones separately from the SoC sensor when the kernel exposes them.

The same read-only probe recognizes Mali, Adreno, VideoCore V3D, Tegra, PowerVR and Vivante devices, as well as PCI GPUs bound to amdgpu, radeon, i915, xe or nouveau. Available fields depend on the driver. Selected Rockchip, KGSL and Jetson kernels expose load counters. AMDGPU can report utilization and VRAM, and Intel can report clock readings. Missing readings stay hidden. Proprietary NVIDIA telemetry continues to use NVML. See the [driver matrix and verification plan](docs/linux-gpu-detection.zh-CN.md).

### Private HTTPS gateways

The optional [gateway files](deploy/linux/https/) run two independent nginx instances on port 9800. The WiFi listener accepts clients on the current private IPv4 subnet. The Tailscale listener accepts tailnet IPv4 clients. Both preserve dashboard sign-in, check browser origins, set secure session cookies and stream telemetry without proxy buffering. The existing SSH forward continues to work.

On a Debian 13 board, install nginx, OpenSSL, Python 3 and Tailscale. Keep the stock nginx site disabled on a dedicated board. Use the authenticated Hub on loopback with MCP disabled. Enable [Tailscale HTTPS](https://tailscale.com/docs/how-to/set-up-https-certificates) only if publishing the machine's full DNS name in certificate transparency logs is acceptable. Copy the files from `deploy/linux/https/` to a staging directory. Run these commands as root from that directory with both `wlan0` and Tailscale connected.

```bash
set -eu
install -d -m 0700 /etc/lumen/https
install -m 0600 configure.py nginx.conf routes.conf /etc/lumen/https/
install -m 0644 lumen-https@.service lumen-https-renew.service lumen-https-renew.timer /etc/systemd/system/
systemctl daemon-reload
python3 /etc/lumen/https/configure.py --initialize
systemctl enable --now lumen-https@wifi lumen-https@tailnet lumen-https-renew.timer
```

Use `https://<full-tailnet-DNS-name>:9800/` for a publicly trusted certificate. Direct IP URLs use the local certificate. Verify its fingerprint over SSH with `openssl x509 -in /etc/lumen/https/ip.crt -noout -fingerprint -sha256`. The public certificate can be copied to clients for verification. Keep both private keys on the board. The timer checks expiry daily and restarts the gateways after certificate replacement.

The listeners are pinned to the addresses in `/etc/lumen/https/addresses.json`. Reserve the WiFi address in DHCP or rerun the initialization command after an address change. To remove direct access, run `systemctl disable --now lumen-https@wifi lumen-https@tailnet lumen-https-renew.timer`. The Hub stays available through SSH.

### Automatically follow N1 SSH hosts (optional)

The [N1 drop-in](deploy/linux/follow-n1.conf) runs the Hub under the existing login account `N1`. systemd hides home directories and mounts only `/home/N1/.ssh` read-only for this service. The Hub can read that directory, including SSH private keys. Use this option only for a trusted account and trusted SSH configurations. Keep dashboard authentication and loopback binding enabled. systemd changes ownership of the dedicated `/var/lib/lumen` state directory to match the service account. Other installations keep the separate `lumen` account and manual import by default.

On N1, as root in the staging directory, after installing v0.3.4 or later:

```bash
test -d /home/N1/.ssh
install -D -m 0644 follow-n1.conf /etc/systemd/system/lumen-hub.service.d/follow-n1.conf
systemctl daemon-reload
systemctl restart lumen-hub
```

As `N1`, maintain named hosts in `~/.ssh/config` (mode 0600). For example:

```sshconfig
Host nas
    HostName 192.168.1.20
    User monitor
    Port 22
    IdentityFile ~/.ssh/id_ed25519
```

Install the matching public key on the server and run `ssh nas` as N1 once to verify its fingerprint. Check with `ssh -o BatchMode=yes -o StrictHostKeyChecking=yes nas hostname`. The service has no interactive password prompt or login-shell SSH agent. Keep keys, known hosts and included configs under `~/.ssh`.

With `LUMEN_SSH_AUTO_SYNC=1`, the Hub reads literal Host aliases on each SSH polling tick (15 seconds here). It skips wildcard entries, common Git services and loopback addresses. The fleet shows synced hosts even when offline. OpenSSH resolves each alias, including its user, port, identity and jump host. Removing an alias stops monitoring. The stable alias ID retains history under the normal retention policy. Manual hosts remain independent. To return to the original account and manual import, move the drop-in outside the unit directory, reload systemd and restart the Hub.

### Upgrade and rollback

Build and transfer a fresh version, then run the following from the new staging directory as root. Keep the existing environment and data directory. Back up the data directory while the service is stopped before a schema change.

```bash
set -eu
version=v0.3.12  # replace with the new build version
sha256sum -c lumen-hub.sha256
previous=$(readlink /opt/lumen/current)
mkdir /opt/lumen/releases/"$version"
install -m 0755 lumen-hub /opt/lumen/releases/"$version"/lumen-hub
ln -s "releases/$version" /opt/lumen/next
mv -Tf /opt/lumen/next /opt/lumen/current
if ! systemctl restart lumen-hub || ! curl --retry 5 --retry-connrefused -fsS http://127.0.0.1:9800/healthz; then
    ln -s "$previous" /opt/lumen/next
    mv -Tf /opt/lumen/next /opt/lumen/current
    systemctl restart lumen-hub
    exit 1
fi
```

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
