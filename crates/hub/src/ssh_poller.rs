//! Remote SSH poller with OpenSSH ControlMaster multiplexing (on Unix),
//! direct `libnvidia-ml.so.1` NVML C API probing (avoiding nvidia-smi),
//! per-core CPU + htop top processes, physical disk grouping (`lsblk`),
//! full network + listening ports (`ss`), rich Docker inspect/stats + remote control/logs,
//! on-demand directory scanner (`du -x`), and Python-free OpenWrt `ubus` probing.

use crate::AppState;
use crate::storage::PendingSample;
use anyhow::{Result, anyhow};
use chrono::Utc;
use futures_util::Stream;
use lumen_collector::disk_io::DiskIoCollector;
use lumen_core::{
    CollectionIssue, CollectionSource, ContainerItem, CpuSnapshot, DiskIoSnapshot, DiskScanEntry,
    DiskScanResult, DockerSnapshot, GpuDevice, GpuFallback, HostMode, HostRecord, HostSnapshot,
    HostTestResult, ListeningPort, MemorySnapshot, MountUsage, NetIface, NetworkSnapshot,
    PhysicalDisk, ProcessItem, StreamEvent, is_virtual_mount,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

mod session;
use session::Probe;

const DETECT_SCRIPT: &str = concat!(r#"
echo "HOST=$(hostname 2>/dev/null || cat /proc/sys/kernel/hostname 2>/dev/null || echo unknown)"
echo "ARCH=$(uname -m 2>/dev/null || echo unknown)"
if [ -r /etc/os-release ]; then
  . /etc/os-release 2>/dev/null || true
  echo "OS_ID=${ID:-linux}"
  echo "OS_LIKE=${ID_LIKE:-}"
  echo "OS_PRETTY=${PRETTY_NAME:-${NAME:-Linux}}"
fi
command -v ubus >/dev/null 2>&1 && echo "HAS_UBUS=1" || true
command -v docker >/dev/null 2>&1 && echo "HAS_DOCKER=1" || true
# A leftover nvidia-smi installation alone does not establish a GPU.
if [ -e /dev/nvidiactl ] || { [ -e /dev/dxg ] && command -v nvidia-smi >/dev/null 2>&1; }; then
  echo "HAS_GPU=1"
else
  for info in /proc/driver/nvidia/gpus/*/information; do
    if [ -f "$info" ]; then echo "HAS_GPU=1"; break; fi
  done
fi
lumen_detect_only=1
"#, include_str!("../../collector/src/platform_gpu.sh"), r#"
exit 0
"#);

const OPENWRT_PROBE_SCRIPT: &str = concat!(r#"#!/bin/sh
[ -r /usr/share/libubox/jshn.sh ] || { echo 'missing jshn.sh' >&2; exit 1; }
board=$(ubus -S -t 3 call system board) || exit 1
info=$(ubus -S -t 3 call system info) || exit 1
cpu_start=$(grep '^cpu' /proc/stat)
sleep 1
cpu_end=$(grep '^cpu' /proc/stat)
. /usr/share/libubox/jshn.sh
json_init
json_add_string board "$board"
json_add_string info "$info"
json_add_string cpu_start "$cpu_start"
json_add_string cpu_end "$cpu_end"
json_add_int cores "$(grep -c '^processor' /proc/cpuinfo 2>/dev/null || echo 1)"
json_add_string arch "$(uname -m 2>/dev/null)"
json_add_string kernel "$(uname -r 2>/dev/null)"
json_add_string boot_id "$(cat /proc/sys/kernel/random/boot_id 2>/dev/null)"
json_add_string devices "$(ubus -S -t 3 call network.device status 2>/dev/null)"
json_add_string interfaces "$(ubus -S -t 3 call network.interface dump 2>/dev/null)"
json_add_string disks "$(df -kPT 2>/dev/null)"
json_add_string temperature "$(
"#, include_str!("../../collector/src/temperatures.sh"), "\n", include_str!("../../collector/src/platform_gpu.sh"), r#"
)"
json_dump
"#);

/// Single-roundtrip Linux probe: uses Python3 ctypes -> `libnvidia-ml.so.1` direct NVML C API
/// whenever available (avoiding `nvidia-smi` fork!), falling back cleanly only when needed.
const LINUX_PROBE_SCRIPT: &str = concat!(r#"#!/bin/sh
echo "===META==="
hostname 2>/dev/null || cat /proc/sys/kernel/hostname 2>/dev/null
uname -m 2>/dev/null
uname -r 2>/dev/null
if [ -r /etc/os-release ]; then
  . /etc/os-release 2>/dev/null
  echo "${PRETTY_NAME:-${NAME:-Linux}}"
  echo "${ID:-linux}"
else
  echo "Linux"
  echo "linux"
fi
cat /proc/uptime 2>/dev/null | awk '{print int($1)}'
grep -c '^processor' /proc/cpuinfo 2>/dev/null || echo 1
grep -m1 'model name' /proc/cpuinfo 2>/dev/null | cut -d: -f2- | sed 's/^ //'
cat /proc/loadavg 2>/dev/null
(cat /sys/devices/virtual/dmi/id/product_name 2>/dev/null || cat /sys/devices/virtual/dmi/id/board_name 2>/dev/null || echo "") | tr -d '\0\r\n'; echo ""
grep -m1 'cpu MHz' /proc/cpuinfo 2>/dev/null | awk -F: '{print int($2)}' || echo ""
grep -m1 'cpu cores' /proc/cpuinfo 2>/dev/null | awk -F: '{print int($2)}' || echo ""

echo "===CPU_START==="
grep '^cpu' /proc/stat 2>/dev/null
sleep 1
echo "===CPU_END==="
grep '^cpu' /proc/stat 2>/dev/null

echo "===MEM==="
cat /proc/meminfo 2>/dev/null
echo "===BOOT_ID==="
cat /proc/sys/kernel/random/boot_id 2>/dev/null
echo "===ROOT_MODE==="
awk '$5=="/" {split($6,a,","); print a[1]; exit}' /proc/self/mountinfo 2>/dev/null

# Keep the core sample ahead of slow device and service calls. Isolate each
# optional group, including its children, and never pass stderr to the UI.
limit=
if timeout -k 1 1 true >/dev/null 2>&1; then
  limit='timeout -k 1'
elif timeout 1 true >/dev/null 2>&1; then
  limit=timeout
fi
probe() {
  section=$1
  seconds=$2
  shift 2
  if [ -n "$limit" ]; then
    $limit "$seconds" "$@" 2>/dev/null
  else
    "$@" 2>/dev/null
  fi
  case $? in
    0) return ;;
    124|137|143) reason=timeout ;;
    *) reason=failed ;;
  esac
  printf '\n===ISSUE_%s===\n%s\n' "$section" "$reason"
}

# KERNEL_PROBE
echo "===DISKSTATS==="
probe DISKSTATS 2 cat /proc/diskstats

echo "===NET==="
probe NET 2 cat /proc/net/dev

echo "===TEMP==="
probe TEMP 2 sh -s <<'TEMP'
"#, include_str!("../../collector/src/temperatures.sh"), "\n", include_str!("../../collector/src/platform_gpu.sh"), r#"
TEMP

echo "===PROCS==="
probe PROCS 2 sh -s <<'PROCS'
list_procs() {
  LC_ALL=C ps -eo pid=,user:20=,pcpu=,pmem=,rss=,stat=,etimes=,comm=,args= --sort="$1" 2>/dev/null ||
    LC_ALL=C ps -eo pid=,user:20=,pcpu=,pmem=,rss=,stat=,comm=,args= --sort="$1" 2>/dev/null
}
list_procs -pcpu | head -n 30
echo "---MEMPROCS---"
list_procs -rss | head -n 20
PROCS

echo "===DF==="
probe DF 2 df -PTk

echo "===LSBLK==="
if command -v lsblk >/dev/null 2>&1; then
  probe LSBLK 2 lsblk -b -P -o NAME,TYPE,SIZE,MODEL,TRAN,ROTA,SERIAL,MOUNTPOINT,PKNAME
fi

probe NET 2 sh -s <<'NET'
echo "===NET_IP==="
ip -o addr show 2>/dev/null || true
echo "===NET_LINK==="
ip -o link show 2>/dev/null || true
echo "===NET_ROUTE==="
ip route show default 2>/dev/null | head -n 2 || true
echo "===NET_DNS==="
grep '^nameserver' /etc/resolv.conf 2>/dev/null | awk '{print $2}' | head -n 4 || true
echo "===NET_SPEED==="
for f in /sys/class/net/*/speed; do
  [ -r "$f" ] || continue
  d=$(basename "$(dirname "$f")")
  v=$(cat "$f" 2>/dev/null)
  [ -n "$v" ] && echo "$d=$v"
done
exit 0
NET
echo "===PORTS==="
if command -v ss >/dev/null 2>&1; then
  probe PORTS 2 ss -tulnpH | awk '/^===ISSUE_PORTS===$/{issue=1} NR<=60 || issue'
fi

echo "===DOCKER==="
if command -v docker >/dev/null 2>&1; then
  probe DOCKER 4 sh -s <<'DOCKER'
  docker version --format 'VER:{{.Server.Version}}' || exit 1
  docker ps -a --no-trunc --format 'PS:{{.ID}}|{{.Names}}|{{.Image}}|{{.State}}|{{.Status}}|{{.Ports}}' || exit 1
  cids=$(docker ps -aq) || exit 1
  if [ -n "$cids" ]; then
    docker inspect --format 'INS:{{.Id}}|{{.Created}}|{{.State.StartedAt}}|{{.State.FinishedAt}}|{{.State.ExitCode}}|{{.RestartCount}}|{{.HostConfig.RestartPolicy.Name}}|{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}' $cids 2>/dev/null || true
  fi
  rcids=$(docker ps -q) || exit 1
  if [ -n "$rcids" ]; then
    docker stats --no-stream --no-trunc --format 'MET:{{.ID}}|{{.CPUPerc}}|{{.MemUsage}}' $rcids || exit 1
  fi
DOCKER
fi

echo "===GPU_NVML==="
if [ -e /dev/nvidiactl ] || [ -d /proc/driver/nvidia/gpus ] || [ -e /dev/dxg ] || command -v nvidia-smi >/dev/null 2>&1; then
probe GPU_NVML 4 python3 -I -B - NVML_CACHE_MODE <<'PY'
"#, include_str!("gpu_probe.py"), r#"
PY
fi
# HARDWARE_PROBE
echo "===END==="
"#);

#[derive(Default)]
struct PerHostState {
    session: Option<session::Session>,
    detected_family: Option<String>,
    disk_io: Option<DiskIoCollector>,
    net_prev: HashMap<String, (u64, u64, Instant)>,
    failures: u32,
    next_try: Option<Instant>,
    next_hardware: Option<Instant>,
}

pub struct SshTarget {
    pub destination: String,
    pub port: Option<u16>,
}

pub fn parse_ssh_target(raw: &str) -> Result<SshTarget> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("SSH address cannot be empty"));
    }
    if trimmed.starts_with('-') || trimmed
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '$' | '`' | '\n' | '\r'))
    {
        return Err(anyhow!("SSH address contains disallowed characters"));
    }

    let (user_prefix, host_port) = match trimmed.rsplit_once('@') {
        Some((u, hp)) if !u.is_empty() && !hp.is_empty() => (Some(u), hp),
        Some(_) => return Err(anyhow!("Invalid user@host format")),
        None => (None, trimmed),
    };

    let (host, port) = if let Some((h, p_str)) = host_port.rsplit_once(':') {
        if !h.is_empty() && !p_str.is_empty() && p_str.chars().all(|c| c.is_ascii_digit()) {
            let p: u16 = p_str.parse().map_err(|_| anyhow!("Invalid SSH port"))?;
            (h, Some(p))
        } else {
            (host_port, None)
        }
    } else {
        (host_port, None)
    };

    let destination = match user_prefix {
        Some(u) => format!("{u}@{host}"),
        None => host.to_string(),
    };
    Ok(SshTarget { destination, port })
}

// Windows can start tearing down the session before the desktop event loop
// exits. Recheck at each spawn, so cancelling a shutdown also resumes polling.
fn session_ending() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
        // SAFETY: This metric takes no pointers and can be queried on any thread.
        unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn spawn_ssh(mut cmd: Command) -> Result<Child> {
    if session_ending() {
        return Err(anyhow!("Skipping SSH while Windows is shutting down"));
    }
    cmd.kill_on_drop(true)
        .spawn()
        .map_err(|e| anyhow!("Failed to invoke ssh: {e}"))
}

fn build_ssh_command(address: &str, ssh_key_path: Option<&str>) -> Result<Command> {
    ssh_command(address, ssh_key_path, false)
}

fn ssh_command(address: &str, ssh_key_path: Option<&str>, persistent: bool) -> Result<Command> {
    let target = parse_ssh_target(address)?;
    let mut cmd = Command::new("ssh");
    // Suppress black console window flashes when running inside a Windows GUI app (Lumen.exe)
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.arg("-o").arg("BatchMode=yes");
    cmd.arg("-o").arg("ConnectTimeout=6");
    let sync = crate::ssh_sync::enabled();
    if sync {
        // The login user's .ssh is mounted read-only. Only use hosts they
        // have already trusted, without activating interactive forwarding.
        for option in [
            "StrictHostKeyChecking=yes", "UpdateHostKeys=no", "ForwardAgent=no",
            "ForwardX11=no", "ClearAllForwardings=yes", "PermitLocalCommand=no",
            "RequestTTY=no", "RemoteCommand=none",
        ] {
            cmd.arg("-o").arg(option);
        }
        if std::env::var_os("LUMEN_SSH_CONFIG").is_some() || std::env::var_os("SSH_DIR").is_some() {
            if let Some(path) = crate::ssh_config::resolve_ssh_config_path() {
                cmd.arg("-F").arg(path);
            }
        }
    } else {
        cmd.arg("-o").arg("StrictHostKeyChecking=accept-new");
    }
    cmd.arg("-o").arg("ServerAliveInterval=15");
    if persistent {
        cmd.arg("-T").arg("-o").arg("ServerAliveCountMax=2");
    }
    #[cfg(unix)]
    {
        cmd.arg("-o").arg("ControlMaster=auto");
        // A long-running shell can itself be the master. Do not fork a second
        // ssh process just to keep its connection alive in the background.
        cmd.arg("-o").arg(if persistent { "ControlPersist=no" } else { "ControlPersist=120s" });
        if sync {
            cmd.arg("-o").arg(format!("ControlPath=/tmp/lumen-ssh-{:x}-%C", crate::ssh_sync::revision(address)));
        } else {
            cmd.arg("-o").arg("ControlPath=/tmp/lumen-ssh-%C");
        }
    }
    if let Some(port) = target.port {
        cmd.arg("-p").arg(port.to_string());
    }
    if let Some(key) = ssh_key_path.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.arg("-i").arg(key);
    }
    cmd.arg("--").arg(&target.destination);
    Ok(cmd)
}

async fn run_ssh_script(
    address: &str,
    ssh_key_path: Option<&str>,
    remote_cmd: &str,
    stdin_script: &str,
    timeout_s: u64,
) -> Result<(String, u32)> {
    tokio::time::timeout(
        Duration::from_secs(timeout_s),
        run_ssh_script_without_deadline(address, ssh_key_path, remote_cmd, stdin_script),
    )
    .await
    .map_err(|err| anyhow!(err).context(format!("SSH timed out after {timeout_s}s")))?
}

async fn run_ssh_script_without_deadline(
    address: &str,
    ssh_key_path: Option<&str>,
    remote_cmd: &str,
    stdin_script: &str,
) -> Result<(String, u32)> {
    let mut out = Vec::new();
    let ms = run_ssh_into(address, ssh_key_path, remote_cmd, stdin_script, &mut out).await?;
    Ok((String::from_utf8_lossy(&out).into_owned(), ms))
}

// Drain stdout as the remote script runs. The Linux poller can retain complete
// sections on deadline even on minimal distributions without GNU timeout.
async fn run_ssh_into(
    address: &str,
    ssh_key_path: Option<&str>,
    remote_cmd: &str,
    stdin_script: &str,
    out: &mut Vec<u8>,
) -> Result<u32> {
    let start = Instant::now();
    let mut cmd = build_ssh_command(address, ssh_key_path)?;
    cmd.arg(remote_cmd);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = spawn_ssh(cmd)?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| anyhow!("Missing stdin pipe"))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow!("Missing stdout pipe"))?;
    let send = async move {
        let lf_script = stdin_script.replace("\r\n", "\n");
        let _ = stdin.write_all(lf_script.as_bytes()).await;
    };
    let (_, read, result) = tokio::join!(send, stdout.read_to_end(out), child.wait_with_output());
    read?;
    let output = result?;

    let elapsed_ms = start.elapsed().as_millis() as u32;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(anyhow!(if err.is_empty() {
            format!("SSH exited with status {}", output.status)
        } else {
            err
        }));
    }
    Ok(elapsed_ms)
}

#[derive(serde::Deserialize, serde::Serialize)]
pub(crate) struct CudaMemory {
    pub free_bytes: u64,
    pub total_bytes: u64,
}

pub(crate) async fn remote_cuda_memory(host: &HostRecord) -> Result<HashMap<String, CudaMemory>> {
    let (out, _) = run_ssh_script(
        host.address
            .as_deref()
            .ok_or_else(|| anyhow!("Missing SSH address"))?,
        host.ssh_key_path.as_deref(),
        "timeout -k 1 12 python3 -",
        include_str!("cuda_memory.py"),
        16,
    )
    .await?;
    Ok(serde_json::from_str(&out)?)
}

pub async fn test_ssh_connection(address: &str, ssh_key_path: Option<&str>) -> HostTestResult {
    test_ssh_connection_timeout(address, ssh_key_path, 8).await
}

pub async fn test_ssh_connection_timeout(
    address: &str,
    ssh_key_path: Option<&str>,
    timeout_s: u64,
) -> HostTestResult {
    connection_result(run_ssh_script(address, ssh_key_path, "sh -s", DETECT_SCRIPT, timeout_s).await)
}

fn connection_result(result: Result<(String, u32)>) -> HostTestResult {
    match result {
        Ok((out, latency_ms)) => {
            let mut kv = HashMap::new();
            for line in out.lines() {
                if let Some((k, v)) = line.split_once('=') {
                    kv.insert(k.trim(), v.trim().to_string());
                }
            }
            let os_id = kv
                .get("OS_ID")
                .cloned()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let os_like = kv
                .get("OS_LIKE")
                .cloned()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let has_ubus = kv.get("HAS_UBUS").map(|s| s == "1").unwrap_or(false);
            let os_family = if os_id.contains("openwrt")
                || os_id.contains("immortalwrt")
                || os_like.contains("openwrt")
                || has_ubus
            {
                "openwrt".to_string()
            } else {
                "linux".to_string()
            };

            let os_name = kv
                .get("OS_PRETTY")
                .cloned()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| os_family.clone());
            let hostname = kv.get("HOST").cloned().filter(|s| !s.is_empty());
            let has_docker = kv.get("HAS_DOCKER").map(|s| s == "1").unwrap_or(false);
            let has_gpu = kv.get("HAS_GPU").is_some_and(|s| s == "1")
                || !lumen_collector::platform_gpu::parse(&out).is_empty();
            let arch = kv.get("ARCH").cloned().unwrap_or_default();

            HostTestResult {
                ok: true,
                latency_ms,
                os_name: Some(os_name.clone()),
                os_family: Some(os_family.clone()),
                hostname,
                has_docker,
                has_gpu,
                detail: Some(format!("{os_name} ({arch}) · {os_family}")),
                error: None,
            }
        }
        Err(err) => HostTestResult {
            ok: false,
            latency_ms: 0,
            os_name: None,
            os_family: None,
            hostname: None,
            has_docker: false,
            has_gpu: false,
            detail: None,
            error: Some(err.to_string()),
        },
    }
}

/// Execute `docker start/stop/restart` on a remote SSH host safely (strict ID validation).
pub async fn remote_docker_action(
    address: &str,
    ssh_key: Option<&str>,
    container_id: &str,
    action: &str,
) -> Result<()> {
    validate_container_id(container_id)?;
    if !matches!(action, "start" | "stop" | "restart") {
        return Err(anyhow!("Unsupported container action: {action}"));
    }
    let script = format!("docker {action} '{container_id}'\n");
    run_ssh_script(address, ssh_key, "sh -s", &script, 30).await?;
    Ok(())
}

/// Fetch tailed Docker logs from a remote SSH host.
pub async fn remote_docker_logs_tail(
    address: &str,
    ssh_key: Option<&str>,
    container_id: &str,
    tail: usize,
) -> Result<Vec<String>> {
    validate_container_id(container_id)?;
    let script = format!(
        "docker logs --timestamps --tail {} '{}' 2>&1\n",
        tail.min(2000),
        container_id
    );
    let (out, _) = run_ssh_script(address, ssh_key, "sh -s", &script, 15).await?;
    Ok(out.lines().map(String::from).collect())
}

/// Stream live Docker logs from a remote SSH host (`docker logs -f`).
pub fn remote_docker_logs_stream(
    address: &str,
    ssh_key: Option<&str>,
    container_id: &str,
    tail: usize,
) -> Result<Pin<Box<dyn Stream<Item = String> + Send>>> {
    validate_container_id(container_id)?;
    let mut cmd = build_ssh_command(address, ssh_key)?;
    cmd.arg(format!(
        "docker logs -f --timestamps --tail {} '{}' 2>&1",
        tail.min(500),
        container_id
    ));
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = spawn_ssh(cmd)?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow!("Missing stdout pipe"))?;
    let reader = BufReader::new(stdout).lines();

    let stream = futures_util::stream::unfold((reader, child), |(mut r, c)| async move {
        match r.next_line().await {
            Ok(Some(line)) => Some((line, (r, c))),
            _ => None,
        }
    });
    Ok(Box::pin(stream))
}

/// On-demand cached directory usage scan over SSH (`du -x -B1 --max-depth=1`, never crosses mount boundaries).
pub async fn remote_disk_scan(
    host_id: &str,
    address: &str,
    ssh_key: Option<&str>,
    target_path: &str,
) -> Result<DiskScanResult> {
    let clean = target_path.trim();
    if !clean.starts_with('/')
        || clean.contains('\'')
        || clean.contains('\n')
        || clean.contains('\0')
    {
        return Err(anyhow!("Invalid remote scan path"));
    }
    // Probe GNU `-B1 --max-depth` capability on /dev/null (<1ms) instead of running `du` twice on `$p`.
    // Ignore non-zero `du` exit status caused by unreadable subdirectories (e.g. /root, System Volume Information).
    let script = format!(
        r#"
p='{clean}'
[ -d "$p" ] || {{ echo "not a directory" >&2; exit 1; }}
tab=$(printf '\t')
if du -x -B1 --max-depth=0 /dev/null >/dev/null 2>&1; then
  (du -x -B1 --max-depth=1 "$p" 2>/dev/null || true) | while IFS="$tab" read -r sz path; do
    [ "$path" = "$p" ] && continue
    t="f"; [ -d "$path" ] && t="d"
    printf '%s\t%s\t%s\n' "$sz" "$t" "$path"
  done
else
  (du -x -k -d 1 "$p" 2>/dev/null || true) | while IFS="$tab" read -r sz path; do
    [ "$path" = "$p" ] && continue
    t="f"; [ -d "$path" ] && t="d"
    printf '%s\t%s\t%s\n' "$((sz * 1024))" "$t" "$path"
  done
fi
exit 0
"#
    );
    // A single subtree can keep du silent for hours. Let OpenSSH's ConnectTimeout
    // and ServerAliveInterval detect connection failures independently of scan time.
    let (out, _) = run_ssh_script_without_deadline(address, ssh_key, "sh -s", &script).await?;
    let mut entries = Vec::new();
    for line in out.lines() {
        let mut parts = line.splitn(3, '\t');
        let Some(sz_s) = parts.next() else { continue };
        let Some(kind) = parts.next() else { continue };
        let Some(path) = parts.next() else { continue };
        let Ok(size_bytes) = sz_s.trim().parse::<u64>() else {
            continue;
        };
        let name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(path)
            .to_string();
        entries.push(DiskScanEntry {
            path: path.to_string(),
            name,
            size_bytes,
            pct_of_parent: 0.0,
            is_dir: kind == "d",
        });
    }
    entries.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    let total_bytes: u64 = entries.iter().map(|e| e.size_bytes).sum();
    for e in &mut entries {
        e.pct_of_parent = if total_bytes > 0 {
            (((e.size_bytes as f64 / total_bytes as f64) * 1000.0).round() / 10.0) as f32
        } else {
            0.0
        };
    }
    entries.truncate(30);

    Ok(DiskScanResult {
        host_id: host_id.to_string(),
        path: clean.to_string(),
        total_bytes,
        scanned_at_ms: Utc::now().timestamp_millis(),
        cached: false,
        entries,
    })
}

fn validate_container_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    {
        return Err(anyhow!("Invalid container identifier"));
    }
    Ok(())
}

/// Background poller loop for all SSH-managed hosts.
pub async fn run_ssh_poller(state: Arc<AppState>, period: Duration, cancel: CancellationToken) {
    let host_states: Arc<Mutex<HashMap<String, PerHostState>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let mut ticker = tokio::time::interval(period);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut running: HashMap<String, tokio::task::JoinHandle<()>> = HashMap::new();
    let limit = state.ssh_sync.as_ref().map(|_| Arc::new(tokio::sync::Semaphore::new(4)));

    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break,
            _ = ticker.tick() => {
                if session_ending() {
                    continue;
                }
                if let Some(sync) = &state.ssh_sync {
                    let Ok(manual) = state.storage.list_hosts() else { continue };
                    let (removed, updated) = sync.refresh(&manual);
                    if !removed.is_empty() || !updated.is_empty() {
                        // Cancel queued/in-flight operations before removing the ring.
                        // An old result must not recreate a retired alias.
                        for id in removed.iter().chain(updated.iter().map(|host| &host.id)) {
                            if let Some(task) = running.remove(id) {
                                task.abort();
                                let _ = task.await;
                            }
                            host_states.lock().unwrap().remove(id);
                            state.disk_scan_cache.write().unwrap().retain(|(host, _), _| host != id);
                        }
                        for id in &removed {
                            state.ring.remove_host(id);
                            let _ = state.alerts.clear(None, Some(id));
                        }
                        for rec in updated {
                            state.ring.ensure_host(&rec);
                        }
                        let _ = state.events.send(StreamEvent::Fleet(
                            state.ring.fleet_summaries(Utc::now().timestamp_millis()),
                        ));
                    }
                }
                let Ok(hosts) = state.list_hosts() else { continue };
                let ssh_hosts: Vec<HostRecord> = hosts
                    .into_iter()
                    .filter(|h| h.mode == HostMode::Ssh && h.address.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false))
                    .collect();

                // A slow probe must not delay the next tick for other hosts.
                running.retain(|_, task| !task.is_finished());
                let active: HashSet<_> = ssh_hosts.iter().map(|host| host.id.as_str()).collect();
                for (id, task) in &running {
                    if !active.contains(id.as_str()) {
                        task.abort();
                    }
                }
                host_states.lock().unwrap().retain(|id, _| active.contains(id.as_str()));
                for host in ssh_hosts {
                    if running.contains_key(&host.id) {
                        continue;
                    }
                    let st = state.clone();
                    let hs = host_states.clone();
                    let cancel = cancel.clone();
                    let limit = limit.clone();
                    running.insert(host.id.clone(), tokio::spawn(async move {
                        // Dropping the poll also drops its kill-on-drop SSH child.
                        cancel.run_until_cancelled(async move {
                            let _permit = match limit {
                                Some(limit) => limit.acquire_owned().await.ok(),
                                None => None,
                            };
                            poll_one_ssh_host(st, hs, host).await;
                        }).await;
                    }));
                }
            }
        }
    }
    for task in running.into_values() {
        let _ = task.await;
    }
}

async fn ssh_responds(address: &str, key: Option<&str>) -> bool {
    // Require a reply from the remote shell, not just an open TCP connection.
    run_ssh_script(address, key, "echo LUMEN_SSH_OK", "", 6)
        .await
        .is_ok_and(|(out, _)| out.lines().any(|line| line.trim() == "LUMEN_SSH_OK"))
}

async fn poll_one_ssh_host(
    state: Arc<AppState>,
    host_states: Arc<Mutex<HashMap<String, PerHostState>>>,
    host: HostRecord,
) {
    let now = Instant::now();
    {
        let map = host_states.lock().expect("ssh state lock");
        if let Some(st) = map.get(&host.id) {
            if let Some(next_try) = st.next_try {
                if now < next_try {
                    return;
                }
            }
        }
    }

    let Some(address) = host.address.as_deref() else {
        return;
    };
    let mut family = host.os_family.clone();
    let mut detection_error = None;
    if state.synced(&host.id) {
        family = host_states.lock().unwrap().get(&host.id).and_then(|s| s.detected_family.clone());
        if family.is_none() {
            let test = connection_result(session::capture(&host, &host_states, Probe::Detect, 8).await);
            if test.ok {
                family = test.os_family;
                host_states.lock().unwrap().entry(host.id.clone()).or_default().detected_family = family.clone();
            } else {
                detection_error = Some(anyhow!(test.error.unwrap_or_else(|| "SSH detection failed".into())));
            }
        }
    }

    let mut kernel = None;
    let detected = detection_error.is_none();
    let res = if let Some(err) = detection_error {
        Err(err)
    } else if family.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("openwrt")) {
        poll_openwrt(&host, &host_states).await
    } else {
        let inspect = state.storage.rules_for(&host.id).is_ok_and(|rules| {
            rules
                .iter()
                .any(|r| r.metric == "kernel_event" && r.enabled)
        });
        poll_linux(
            &host,
            &host_states,
            inspect,
            &mut kernel,
        )
        .await
    };

    // A late device timeout must not discard an already completed journal read.
    let rules = state.storage.rules_for(&host.id).unwrap_or_default();
    if let Some(batch) = kernel {
        for ev in state.alerts.record_kernel(&host.id, &rules, batch) {
            let _ = state.events.send(StreamEvent::Alert(ev));
        }
    }
    // Only apply connection backoff when both telemetry and a minimal SSH check
    // fail. Never persist a heartbeat or evaluate alert thresholds against it.
    let reachable = res.is_ok()
        || (detected && !session_ending() && ssh_responds(address, host.ssh_key_path.as_deref()).await);
    if reachable {
        let mut map = host_states.lock().expect("ssh state lock");
        let st = map.entry(host.id.clone()).or_default();
        if st.failures > 0 {
            info!(host = %host.id, "SSH host recovered");
        }
        st.failures = 0;
        st.next_try = None;
    }

    match res {
        Ok(mut snap) => {
            let pending = PendingSample {
                temperatures: state.ring.record_temperatures(&mut snap),
                host_id: snap.host_id.clone(),
                point: snap.to_metric_point(),
                disk_points: snap.to_disk_io_points(),
                gpu_points: snap.to_gpu_points(),
                gpu_proc_points: snap.to_gpu_proc_points(),
            };
            let _ = state.write_tx.try_send(pending);

            for ev in state.alerts.evaluate(&snap, &rules) {
                let _ = state.events.send(StreamEvent::Alert(ev));
            }

            state.ring.push_snapshot(snap.clone(), HostMode::Ssh);
            let _ = state.events.send(StreamEvent::Snapshot(snap));
        }
        Err(err) if reachable => {
            let issue = if err.is::<tokio::time::error::Elapsed>() {
                CollectionIssue::Timeout(CollectionSource::System)
            } else {
                CollectionIssue::Failed(CollectionSource::System)
            };
            debug!(host = %host.id, %err, "SSH responded but telemetry failed");
            state
                .ring
                .record_ssh_contact(&host.id, Utc::now().timestamp_millis(), issue);
        }
        // Session shutdown isn't a host failure. Don't back off if the user cancels it.
        Err(_) if session_ending() => return,
        Err(err) => {
            let failures = {
                let mut map = host_states.lock().expect("ssh state lock");
                let st = map.entry(host.id.clone()).or_default();
                st.failures = st.failures.saturating_add(1);
                // Retry transient failures promptly without hammering invalid credentials.
                let reason = err.to_string().to_ascii_lowercase();
                let auth = [
                    "permission denied",
                    "host key verification",
                    "authentication failed",
                    "remote host identification has changed",
                ]
                .iter()
                .any(|s| reason.contains(s));
                let delay = Duration::from_secs(if auth {
                    (10_u64 << st.failures.min(4)).min(120)
                } else {
                    12
                });
                st.next_try = Some(Instant::now() + delay);
                st.failures
            };
            if failures == 1 {
                warn!(host = %host.id, %err, "SSH host poll failed (backing off)");
            } else {
                debug!(host = %host.id, failures, %err, "SSH host still unreachable");
            }
            return;
        }
    }
    let _ = state.events.send(StreamEvent::Fleet(
        state.ring.fleet_summaries(Utc::now().timestamp_millis()),
    ));
}

async fn poll_openwrt(
    host: &HostRecord,
    host_states: &Arc<Mutex<HashMap<String, PerHostState>>>,
) -> Result<HostSnapshot> {
    let (out, _) = session::capture(host, host_states, Probe::OpenWrt, 12).await?;
    let raw: Value = serde_json::from_str(out.trim())?;
    let board: Value = serde_json::from_str(raw["board"].as_str().unwrap_or("{}"))?;
    let info: Value = serde_json::from_str(raw["info"].as_str().unwrap_or("{}"))?;

    let hostname = board["hostname"].as_str().unwrap_or(&host.name).to_string();
    let release = &board["release"];
    let os_name = release["description"]
        .as_str()
        .or_else(|| release["distribution"].as_str())
        .unwrap_or("OpenWrt")
        .to_string();
    let arch = raw["arch"].as_str().unwrap_or("unknown").to_string();
    let kernel = board["kernel"]
        .as_str()
        .or_else(|| raw["kernel"].as_str())
        .map(String::from);
    let machine_model = board["model"].as_str().map(String::from);
    let cores = raw["cores"].as_u64().unwrap_or(1).max(1) as u32;
    let uptime_s = info["uptime"].as_u64().unwrap_or(0);

    let (cpu_pct, per_core) = parse_cpu_stat_block(
        raw["cpu_start"].as_str().unwrap_or(""),
        raw["cpu_end"].as_str().unwrap_or(""),
    );

    let loads: Vec<f32> = info["load"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| {
                    v.as_f64()
                        .map(|x| ((x / 65536.0) * 100.0).round() as f32 / 100.0)
                })
                .collect()
        })
        .unwrap_or_default();

    let temperatures = lumen_collector::temperatures::parse(raw["temperature"].as_str().unwrap_or(""));
    let temp_c = lumen_collector::temperatures::cpu_max(&temperatures);

    let mem = &info["memory"];
    let total_bytes = mem["total"].as_u64().unwrap_or(0);
    let cached_bytes = mem["cached"].as_u64().unwrap_or(0);
    let buffers_bytes = mem["buffered"].as_u64().unwrap_or(0);
    let available_bytes = mem["available"]
        .as_u64()
        .unwrap_or_else(|| mem["free"].as_u64().unwrap_or(0) + cached_bytes + buffers_bytes);
    let used_bytes = total_bytes.saturating_sub(available_bytes);
    let used_pct = if total_bytes > 0 {
        (((used_bytes as f64 / total_bytes as f64) * 1000.0).round() / 10.0) as f32
    } else {
        0.0
    };

    let mut disks = parse_df_ptk_lines(raw["disks"].as_str().unwrap_or(""));
    for d in &mut disks {
        if d.mount == "/" || d.mount == "/overlay" {
            d.is_virtual = false;
        }
    }
    let real_mounts: Vec<MountUsage> = disks.iter().filter(|d| !d.is_virtual).cloned().collect();
    let physical_disks = if real_mounts.is_empty() {
        Vec::new()
    } else {
        let total_sz = real_mounts.iter().map(|m| m.total_bytes).max().unwrap_or(0);
        vec![PhysicalDisk {
            name: "flash".into(),
            model: Some("Router Flash / Overlay".into()),
            transport: Some("mtd".into()),
            rotational: Some(false),
            size_bytes: total_sz,
            temp_c: None,
            serial: None,
            mounts: real_mounts,
        }]
    };
    let network = parse_openwrt_network(
        &host.id,
        raw["devices"].as_str().unwrap_or("{}"),
        raw["interfaces"].as_str().unwrap_or("{}"),
        host_states,
    );

    Ok(HostSnapshot {
        host_id: host.id.clone(),
        hostname,
        os_name,
        os_family: "openwrt".into(),
        temperatures,
        platform_gpus: lumen_collector::platform_gpu::parse(raw["temperature"].as_str().unwrap_or("")),
        boot_id: raw["boot_id"].as_str().map(str::to_owned),
        root_read_only: None,
        collection_issues: vec![],
        gpu_fallback: None,
        hardware: None,
        arch,
        kernel,
        machine_model,
        uptime_s,
        at_ms: Utc::now().timestamp_millis(),
        cpu: CpuSnapshot {
            usage_pct: cpu_pct,
            cores,
            physical_cores: None,
            model: board["system"]
                .as_str()
                .or_else(|| board["model"].as_str())
                .unwrap_or("OpenWrt Router")
                .to_string(),
            freq_mhz: None,
            per_core,
            load1: loads.first().copied(),
            load5: loads.get(1).copied(),
            load15: loads.get(2).copied(),
            temp_c,
        },
        memory: MemorySnapshot {
            total_bytes,
            used_bytes,
            available_bytes,
            cached_bytes,
            buffers_bytes,
            used_pct,
            swap_total_bytes: 0,
            swap_used_bytes: 0,
        },
        processes: Vec::new(),
        disks,
        physical_disks,
        disk_io: DiskIoSnapshot::default(),
        network,
        gpus: Vec::new(),
        docker: DockerSnapshot::default(),
        ai_servers: Vec::new(),
    })
}

async fn poll_linux(
    host: &HostRecord,
    host_states: &Arc<Mutex<HashMap<String, PerHostState>>>,
    inspect: bool,
    kernel: &mut Option<Option<crate::diagnostics::KernelBatch>>,
) -> Result<HostSnapshot> {
    let scan = {
        let mut hosts = host_states.lock().expect("ssh state lock");
        let next = &mut hosts.entry(host.id.clone()).or_default().next_hardware;
        let now = Instant::now();
        let due = next.is_none_or(|t| now >= t);
        if due {
            *next = Some(now + Duration::from_secs(lumen_core::HARDWARE_INTERVAL_SECS));
        }
        due
    };
    let probe = match (inspect, scan) {
        (false, false) => Probe::Linux,
        (true, false) => Probe::LinuxKernel,
        (false, true) => Probe::LinuxHardware,
        (true, true) => Probe::LinuxKernelHardware,
    };
    let mut out = Vec::new();
    let result = tokio::time::timeout(
        Duration::from_secs(16),
        session::run(host, host_states, probe, &mut out),
    )
    .await;
    let text = String::from_utf8_lossy(&out);
    if inspect {
        *kernel = Some(
            text.split_once("\n===KERNEL===\n")
                .and_then(|(_, rest)| rest.lines().next())
                .and_then(|line| serde_json::from_str(line).ok()),
        );
    }
    match result {
        Ok(exit) => {
            exit?;
            parse_linux_snapshot(host, &text, false, host_states)
        }
        Err(elapsed) => {
            parse_linux_snapshot(host, &text, true, host_states).map_err(|_| anyhow!(elapsed))
        }
    }
}

#[derive(Default, serde::Deserialize)]
struct GpuProbe {
    gpus: Vec<GpuDevice>,
    fallback: Option<GpuFallback>,
}

fn parse_linux_snapshot(
    host: &HostRecord,
    out: &str,
    timed_out: bool,
    host_states: &Arc<Mutex<HashMap<String, PerHostState>>>,
) -> Result<HostSnapshot> {
    // Never parse a row or a JSON document cut in half by the local deadline.
    let (out, interrupted) = if timed_out {
        out.rsplit_once("\n===").unwrap_or(("", ""))
    } else {
        (out, "")
    };
    let sections = split_sections(out);
    // A banner, a shell error or a truncated core sample must never turn into
    // a valid-looking 0% CPU / 0-byte memory point.
    for key in ["CPU_START", "CPU_END"] {
        let valid = sections
            .get(key)
            .and_then(|s| s.lines().next())
            .is_some_and(|line| {
                let mut fields = line.split_whitespace();
                fields.next() == Some("cpu")
                    && fields.take(4).filter_map(|v| v.parse::<u64>().ok()).count() == 4
            });
        anyhow::ensure!(valid, "Missing or invalid {key}");
    }

    let mut collection_issues = Vec::new();
    let interrupted_tag = interrupted.split("===").next().unwrap_or_default();
    if timed_out && !matches!(interrupted_tag, "END" | "GPU_NVML" | "HARDWARE" | "ISSUE_HARDWARE") {
        // Subsequent stages have no readings either.
        collection_issues.push(CollectionIssue::Timeout(CollectionSource::Partial));
    }
    for (marker, source) in [
        ("ISSUE_TEMP", CollectionSource::Temperature),
        ("ISSUE_PROCS", CollectionSource::Processes),
        ("ISSUE_DF", CollectionSource::Mounts),
        ("ISSUE_LSBLK", CollectionSource::Disks),
        ("ISSUE_DISKSTATS", CollectionSource::DiskIo),
        ("ISSUE_NET", CollectionSource::Network),
        ("ISSUE_PORTS", CollectionSource::Ports),
        ("ISSUE_DOCKER", CollectionSource::Docker),
        ("ISSUE_GPU_NVML", CollectionSource::Gpu),
    ] {
        if marker.strip_prefix("ISSUE_") == Some(interrupted_tag) {
            collection_issues.push(CollectionIssue::Timeout(source));
        } else if let Some(reason) = sections.get(marker) {
            collection_issues.push(if reason == "timeout" {
                CollectionIssue::Timeout(source)
            } else {
                CollectionIssue::Failed(source)
            });
        }
    }

    let meta: Vec<&str> = sections
        .get("META")
        .map(|s| s.lines().collect())
        .unwrap_or_default();
    let hostname = meta
        .first()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or(&host.name)
        .to_string();
    let arch = meta
        .get(1)
        .map(|s| s.trim())
        .unwrap_or("x86_64")
        .to_string();
    let kernel = meta
        .get(2)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(String::from);
    let os_name = meta.get(3).map(|s| s.trim()).unwrap_or("Linux").to_string();
    let os_family = meta.get(4).map(|s| s.trim()).unwrap_or("linux").to_string();
    let uptime_s = meta.get(5).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    let cores = meta.get(6).and_then(|s| s.trim().parse().ok()).unwrap_or(1);
    let cpu_model = meta
        .get(7)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("Linux CPU")
        .to_string();
    let loads: Vec<f32> = meta
        .get(8)
        .map(|s| {
            s.split_whitespace()
                .take(3)
                .filter_map(|p| p.parse::<f32>().ok())
                .collect()
        })
        .unwrap_or_default();
    let machine_model = meta
        .get(9)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("To be filled by O.E.M."))
        .map(String::from);
    let freq_mhz = meta
        .get(10)
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|&v| v > 0);
    let physical_cores = meta
        .get(11)
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|&v| v > 0);

    let (cpu_pct, per_core) = parse_cpu_stat_block(
        sections.get("CPU_START").map(|s| s.as_str()).unwrap_or(""),
        sections.get("CPU_END").map(|s| s.as_str()).unwrap_or(""),
    );

    let sensors = sections.get("TEMP").map(String::as_str).unwrap_or("");
    let temperatures = lumen_collector::temperatures::parse(sensors);
    let temp_c = lumen_collector::temperatures::cpu_max(&temperatures);

    // Memory breakdown
    let mut mem_kb = HashMap::new();
    if let Some(mem_txt) = sections.get("MEM") {
        for line in mem_txt.lines() {
            if let Some((k, rest)) = line.split_once(':') {
                if let Some(val) = rest
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<u64>().ok())
                {
                    mem_kb.insert(k.trim(), val);
                }
            }
        }
    }
    let total_bytes = mem_kb.get("MemTotal").copied().unwrap_or(0) * 1024;
    anyhow::ensure!(total_bytes > 0, "Missing or invalid MemTotal");
    let buffers_bytes = mem_kb.get("Buffers").copied().unwrap_or(0) * 1024;
    let cached_bytes = (mem_kb.get("Cached").copied().unwrap_or(0)
        + mem_kb.get("SReclaimable").copied().unwrap_or(0))
        * 1024;
    let available_bytes = mem_kb
        .get("MemAvailable")
        .copied()
        .map(|v| v * 1024)
        .unwrap_or_else(|| {
            mem_kb.get("MemFree").copied().unwrap_or(0) * 1024 + buffers_bytes + cached_bytes
        });
    let used_bytes = total_bytes.saturating_sub(available_bytes);
    let used_pct = if total_bytes > 0 {
        (((used_bytes as f64 / total_bytes as f64) * 1000.0).round() / 10.0) as f32
    } else {
        0.0
    };
    let swap_total_bytes = mem_kb.get("SwapTotal").copied().unwrap_or(0) * 1024;
    let swap_free_bytes = mem_kb.get("SwapFree").copied().unwrap_or(0) * 1024;

    // htop processes
    let processes = parse_ps_lines(
        sections.get("PROCS").map(|s| s.as_str()).unwrap_or(""),
        cores,
    );
    if processes.is_empty()
        && sections.contains_key("PROCS")
        && !sections.contains_key("ISSUE_PROCS")
    {
        collection_issues.push(CollectionIssue::Failed(CollectionSource::Processes));
    }

    // Mounts + lsblk physical disk grouping
    let mut disks = parse_df_ptk_lines(sections.get("DF").map(|s| s.as_str()).unwrap_or(""));
    let physical_disks = parse_lsblk_and_attach_mounts(
        sections.get("LSBLK").map(|s| s.as_str()).unwrap_or(""),
        &mut disks,
    );

    // Per-host isolated Disk I/O
    let disk_io = if let Some(ds) = sections.get("DISKSTATS") {
        let mut map = host_states.lock().expect("ssh state lock");
        let st = map.entry(host.id.clone()).or_default();
        let dio = st.disk_io.get_or_insert_with(|| DiskIoCollector::new(None));
        dio.collect_from_str(ds, Instant::now())
    } else {
        DiskIoSnapshot::default()
    };

    // Full network details + listening ports
    let network = parse_linux_network(&host.id, &sections, host_states);

    // Rich Docker containers
    let docker = parse_docker_section(sections.get("DOCKER").map(|s| s.as_str()).unwrap_or(""));

    // Direct NVML GPU JSON + map container short IDs to actual container names!
    let cid_to_name: HashMap<String, String> = docker
        .items
        .iter()
        .map(|c| (c.short_id.clone(), c.name.clone()))
        .collect();
    let GpuProbe { mut gpus, fallback } = match sections.get("GPU_NVML").filter(|s| !s.is_empty()) {
        Some(json) => serde_json::from_str(json).unwrap_or_else(|_| {
            if !sections.contains_key("ISSUE_GPU_NVML") {
                collection_issues.push(CollectionIssue::Failed(CollectionSource::Gpu));
            }
            GpuProbe::default()
        }),
        None => GpuProbe::default(),
    };
    for g in &mut gpus {
        for p in &mut g.processes {
            if let Some(cid) = &p.container {
                if let Some(cname) = cid_to_name.get(cid) {
                    p.container = Some(cname.clone());
                }
            }
        }
    }

    let mut snapshot = HostSnapshot {
        host_id: host.id.clone(),
        hostname,
        os_name,
        os_family,
        collection_issues,
        temperatures,
        platform_gpus: lumen_collector::platform_gpu::parse(sensors),
        gpu_fallback: None,
        hardware: if interrupted_tag == "HARDWARE" || sections.contains_key("ISSUE_HARDWARE") {
            Some(Default::default())
        } else {
            sections.get("HARDWARE").map(|s| serde_json::from_str(s).unwrap_or_default())
        },
        boot_id: sections.get("BOOT_ID").cloned(),
        root_read_only: match sections.get("ROOT_MODE").map(String::as_str) {
            Some("ro") => Some(true),
            Some("rw") => Some(false),
            _ => None,
        },
        arch,
        kernel,
        machine_model,
        uptime_s,
        at_ms: Utc::now().timestamp_millis(),
        cpu: CpuSnapshot {
            usage_pct: cpu_pct,
            cores,
            physical_cores,
            model: cpu_model,
            freq_mhz,
            per_core,
            load1: loads.first().copied(),
            load5: loads.get(1).copied(),
            load15: loads.get(2).copied(),
            temp_c,
        },
        memory: MemorySnapshot {
            total_bytes,
            used_bytes,
            available_bytes,
            cached_bytes,
            buffers_bytes,
            used_pct,
            swap_total_bytes,
            swap_used_bytes: swap_total_bytes.saturating_sub(swap_free_bytes),
        },
        processes,
        disks,
        physical_disks,
        disk_io,
        network,
        gpus,
        docker,
        ai_servers: Vec::new(),
    };
    if let Some(fallback) = fallback {
        snapshot.set_gpu_fallback(fallback);
    }
    Ok(snapshot)
}

fn split_sections(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut current: Option<String> = None;
    let mut buf = String::new();
    for line in text.lines() {
        if let Some(tag) = line.strip_prefix("===").and_then(|s| s.strip_suffix("===")) {
            if let Some(prev) = current.take() {
                out.insert(prev, buf.trim().to_string());
                buf.clear();
            }
            if tag != "END" {
                current = Some(tag.to_string());
            }
        } else if current.is_some() {
            buf.push_str(line);
            buf.push('\n');
        }
    }
    if let Some(prev) = current {
        out.insert(prev, buf.trim().to_string());
    }
    out
}

fn parse_cpu_stat_block(start: &str, end: &str) -> (f32, Vec<f32>) {
    let parse_map = |txt: &str| -> HashMap<String, Vec<u64>> {
        let mut m = HashMap::new();
        for line in txt.lines() {
            let mut parts = line.split_whitespace();
            let Some(lbl) = parts.next() else { continue };
            if !lbl.starts_with("cpu") {
                continue;
            }
            let nums: Vec<u64> = parts.take(8).filter_map(|p| p.parse().ok()).collect();
            if nums.len() >= 4 {
                m.insert(lbl.to_string(), nums);
            }
        }
        m
    };
    let a = parse_map(start);
    let b = parse_map(end);
    let calc = |x: &[u64], y: &[u64]| -> f32 {
        let ta: u64 = x.iter().sum();
        let tb: u64 = y.iter().sum();
        let dt = tb.saturating_sub(ta);
        if dt == 0 {
            return 0.0;
        }
        let ia = x[3] + x.get(4).copied().unwrap_or(0);
        let ib = y[3] + y.get(4).copied().unwrap_or(0);
        let di = ib.saturating_sub(ia);
        let pct = (dt.saturating_sub(di) as f64 / dt as f64 * 100.0).clamp(0.0, 100.0);
        ((pct * 10.0).round() / 10.0) as f32
    };

    let global = match (a.get("cpu"), b.get("cpu")) {
        (Some(x), Some(y)) => calc(x, y),
        _ => 0.0,
    };

    let mut core_pairs: Vec<(u32, f32)> = Vec::new();
    for (k, y) in &b {
        if let Some(idx_s) = k.strip_prefix("cpu") {
            if let Ok(idx) = idx_s.parse::<u32>() {
                if let Some(x) = a.get(k) {
                    core_pairs.push((idx, calc(x, y)));
                }
            }
        }
    }
    core_pairs.sort_by_key(|(idx, _)| *idx);
    let per_core = core_pairs.into_iter().map(|(_, v)| v).collect();
    (global, per_core)
}

fn parse_ps_lines(text: &str, cores: u32) -> Vec<ProcessItem> {
    let mut by_pid: HashMap<u32, ProcessItem> = HashMap::new();
    let div = cores.max(1) as f32;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("---") {
            continue;
        }
        let mut iter = trimmed.split_whitespace().peekable();
        let Some(pid_s) = iter.next() else { continue };
        let Ok(pid) = pid_s.parse::<u32>() else {
            continue;
        };
        let Some(user) = iter.next() else { continue };
        let Ok(pcpu) = iter.next().unwrap_or("0").parse::<f32>() else {
            continue;
        };
        let Ok(pmem) = iter.next().unwrap_or("0").parse::<f32>() else {
            continue;
        };
        let Ok(rss_kb) = iter.next().unwrap_or("0").parse::<u64>() else {
            continue;
        };
        let state = iter.next().unwrap_or("").to_string();
        let elapsed_s = iter.peek().and_then(|s| s.parse::<u64>().ok());
        if elapsed_s.is_some() {
            iter.next();
        }
        let name = iter.next().unwrap_or("").to_string();
        let cmd: String = iter
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(160)
            .collect();

        by_pid.entry(pid).or_insert(ProcessItem {
            pid,
            elapsed_s,
            user: user.to_string(),
            cmd: if cmd.is_empty() { name.clone() } else { cmd },
            name,
            cpu_pct: ((pcpu / div) * 10.0).round() / 10.0,
            mem_pct: (pmem * 10.0).round() / 10.0,
            rss_bytes: rss_kb * 1024,
            state,
            disk_read_b_s: None,
            disk_write_b_s: None,
        });
    }
    let mut out: Vec<ProcessItem> = by_pid.into_values().collect();
    out.sort_by(|a, b| {
        (b.cpu_pct * 3.0 + b.mem_pct * 2.0)
            .partial_cmp(&(a.cpu_pct * 3.0 + a.mem_pct * 2.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out.truncate(40);
    out
}

fn parse_df_ptk_lines(text: &str) -> Vec<MountUsage> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in text.lines() {
        let p: Vec<&str> = line.split_whitespace().collect();
        if p.len() < 7 || p[0] == "Filesystem" {
            continue;
        }
        let device = p[0];
        let fs_type = p[1];
        let Ok(tot_kb) = p[2].parse::<u64>() else {
            continue;
        };
        let Ok(used_kb) = p[3].parse::<u64>() else {
            continue;
        };
        let mount = p[6];
        if tot_kb == 0 || !seen.insert(mount.to_string()) {
            continue;
        }
        let total_bytes = tot_kb * 1024;
        let used_bytes = used_kb * 1024;
        let used_pct = (((used_bytes as f64 / total_bytes as f64) * 1000.0).round() / 10.0) as f32;
        let is_virt = is_virtual_mount(mount, device, fs_type);
        out.push(MountUsage {
            mount: mount.to_string(),
            device: device.to_string(),
            fs_type: fs_type.to_string(),
            total_bytes,
            used_bytes,
            used_pct,
            is_virtual: is_virt,
            parent_disk: None,
        });
    }
    out.sort_by(|a, b| {
        a.is_virtual
            .cmp(&b.is_virtual)
            .then_with(|| a.mount.cmp(&b.mount))
    });
    out
}

fn parse_lsblk_and_attach_mounts(text: &str, mounts: &mut [MountUsage]) -> Vec<PhysicalDisk> {
    let mut disks: HashMap<String, PhysicalDisk> = HashMap::new();
    let mut dev_to_disk: HashMap<String, String> = HashMap::new();
    let mut mp_to_disk: HashMap<String, String> = HashMap::new();

    for line in text.lines() {
        let kv = parse_lsblk_pairs(line);
        let Some(name) = kv.get("NAME").cloned() else {
            continue;
        };
        let typ = kv.get("TYPE").map(|s| s.as_str()).unwrap_or("");
        let pkname = kv.get("PKNAME").cloned().unwrap_or_default();
        let mp = kv.get("MOUNTPOINT").cloned().unwrap_or_default();

        if typ == "disk" || typ.starts_with("raid") {
            let size_bytes = kv.get("SIZE").and_then(|s| s.parse().ok()).unwrap_or(0);
            let model = kv.get("MODEL").cloned().filter(|s| !s.is_empty());
            let transport = kv
                .get("TRAN")
                .cloned()
                .filter(|s| !s.is_empty())
                .or_else(|| typ.starts_with("raid").then(|| "raid".into()));
            let rotational = kv.get("ROTA").and_then(|s| match s.as_str() {
                "1" => Some(true),
                "0" => Some(false),
                _ => None,
            });
            let serial = kv.get("SERIAL").cloned().filter(|s| !s.is_empty());
            disks.entry(name.clone()).or_insert(PhysicalDisk {
                name: name.clone(),
                model,
                transport,
                rotational,
                size_bytes,
                temp_c: None,
                serial,
                mounts: Vec::new(),
            });
            dev_to_disk.insert(format!("/dev/{name}"), name.clone());
            if !mp.is_empty() {
                mp_to_disk.insert(mp, name.clone());
            }
        } else {
            let root_disk = if !pkname.is_empty() {
                dev_to_disk
                    .get(&format!("/dev/{pkname}"))
                    .cloned()
                    .unwrap_or(pkname)
            } else {
                name.clone()
            };
            dev_to_disk.insert(format!("/dev/{name}"), root_disk.clone());
            if !mp.is_empty() {
                mp_to_disk.insert(mp, root_disk);
            }
        }
    }

    for m in mounts.iter_mut() {
        if m.is_virtual {
            continue;
        }
        let parent = mp_to_disk
            .get(&m.mount)
            .or_else(|| dev_to_disk.get(&m.device))
            .cloned();
        if let Some(p) = parent {
            m.parent_disk = Some(p.clone());
            if let Some(disk) = disks.get_mut(&p) {
                if !disk.mounts.iter().any(|x| x.mount == m.mount) {
                    disk.mounts.push(m.clone());
                }
            }
        }
    }

    // Group any unmatched real mounts (e.g. FUSE/NTFS/NFS/RAID) under synthetic disk entry
    for m in mounts.iter() {
        if m.is_virtual || m.parent_disk.is_some() {
            continue;
        }
        let key = m.device.trim_start_matches("/dev/").to_string();
        let entry = disks.entry(key.clone()).or_insert(PhysicalDisk {
            name: key,
            model: (!m.fs_type.is_empty()).then(|| m.fs_type.clone()),
            transport: None,
            rotational: None,
            size_bytes: m.total_bytes,
            temp_c: None,
            serial: None,
            mounts: Vec::new(),
        });
        entry.mounts.push(m.clone());
    }

    let mut out: Vec<PhysicalDisk> = disks
        .into_values()
        .filter(|d| !d.mounts.is_empty() || d.size_bytes > 0)
        .collect();
    out.sort_by(|a, b| {
        b.mounts
            .len()
            .cmp(&a.mounts.len())
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

fn parse_lsblk_pairs(line: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let k_start = i;
        while i < bytes.len() && bytes[i] != b'=' {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let key = &line[k_start..i];
        i += 1; // skip '='
        if i < bytes.len() && bytes[i] == b'"' {
            i += 1;
            let v_start = i;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            let val = line[v_start..i].trim().to_string();
            map.insert(key.to_string(), val);
            if i < bytes.len() {
                i += 1;
            }
        }
    }
    map
}

fn parse_linux_network(
    host_id: &str,
    sections: &HashMap<String, String>,
    host_states: &Arc<Mutex<HashMap<String, PerHostState>>>,
) -> NetworkSnapshot {
    let mut ipv4_map: HashMap<String, Vec<String>> = HashMap::new();
    let mut ipv6_map: HashMap<String, Vec<String>> = HashMap::new();
    if let Some(ip_txt) = sections.get("NET_IP") {
        for line in ip_txt.lines() {
            let p: Vec<&str> = line.split_whitespace().collect();
            if p.len() < 4 {
                continue;
            }
            let iface = p[1].to_string();
            let fam = p[2];
            let addr = p[3].to_string();
            if fam == "inet" {
                ipv4_map.entry(iface).or_default().push(addr);
            } else if fam == "inet6" && !addr.starts_with("fe80:") {
                ipv6_map.entry(iface).or_default().push(addr);
            }
        }
    }

    let mut mac_map: HashMap<String, String> = HashMap::new();
    let mut mtu_map: HashMap<String, u32> = HashMap::new();
    let mut state_map: HashMap<String, String> = HashMap::new();
    if let Some(link_txt) = sections.get("NET_LINK") {
        for line in link_txt.lines() {
            let p: Vec<&str> = line.split_whitespace().collect();
            if p.len() < 3 {
                continue;
            }
            let iface = p[1]
                .trim_end_matches(':')
                .split('@')
                .next()
                .unwrap_or("")
                .to_string();
            for win in p.windows(2) {
                match win[0] {
                    "mtu" => {
                        if let Ok(m) = win[1].parse::<u32>() {
                            mtu_map.insert(iface.clone(), m);
                        }
                    }
                    "state" => {
                        state_map.insert(iface.clone(), win[1].to_ascii_lowercase());
                    }
                    "link/ether" => {
                        mac_map.insert(iface.clone(), win[1].to_string());
                    }
                    _ => {}
                }
            }
        }
    }

    let mut speed_map: HashMap<String, u32> = HashMap::new();
    if let Some(sp_txt) = sections.get("NET_SPEED") {
        for line in sp_txt.lines() {
            if let Some((k, v)) = line.split_once('=') {
                if let Ok(sp) = v.trim().parse::<i32>() {
                    if sp > 0 {
                        speed_map.insert(k.trim().to_string(), sp as u32);
                    }
                }
            }
        }
    }

    let mut gateway = None;
    let mut default_iface = None;
    if let Some(rt) = sections.get("NET_ROUTE") {
        if let Some(line) = rt.lines().next() {
            let p: Vec<&str> = line.split_whitespace().collect();
            for w in p.windows(2) {
                if w[0] == "via" && gateway.is_none() {
                    gateway = Some(w[1].to_string());
                } else if w[0] == "dev" && default_iface.is_none() {
                    default_iface = Some(w[1].to_string());
                }
            }
        }
    }

    let dns: Vec<String> = sections
        .get("NET_DNS")
        .map(|s| {
            s.lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let mut raw_counters = Vec::new();
    if let Some(net_txt) = sections.get("NET") {
        for line in net_txt.lines() {
            let Some((iface, rest)) = line.split_once(':') else {
                continue;
            };
            let name = iface.trim();
            if name == "lo" {
                continue;
            }
            let nums: Vec<u64> = rest
                .split_whitespace()
                .filter_map(|p| p.parse().ok())
                .collect();
            if nums.len() >= 9 {
                raw_counters.push((name.to_string(), nums[0], nums[8]));
            }
        }
    }

    let now = Instant::now();
    let mut map = host_states.lock().expect("ssh state lock");
    let st = map.entry(host_id.to_string()).or_default();

    let mut ifaces = Vec::new();
    let mut rx_total = 0.0_f64;
    let mut tx_total = 0.0_f64;

    for (name, rx_b, tx_b) in raw_counters {
        let (rx_rate, tx_rate) = if let Some((old_rx, old_tx, old_at)) =
            st.net_prev.insert(name.clone(), (rx_b, tx_b, now))
        {
            let dt = now.saturating_duration_since(old_at).as_secs_f64();
            if dt > 0.1 && rx_b >= old_rx && tx_b >= old_tx {
                (
                    (rx_b - old_rx) as f64 / 1_048_576.0 / dt,
                    (tx_b - old_tx) as f64 / 1_048_576.0 / dt,
                )
            } else {
                (0.0, 0.0)
            }
        } else {
            (0.0, 0.0)
        };

        let lower = name.to_ascii_lowercase();
        let is_virt =
            lower.starts_with("veth") || lower.starts_with("docker") || lower.starts_with("br-");
        if !is_virt {
            rx_total += rx_rate;
            tx_total += tx_rate;
        }
        let kind = if lower.starts_with("wl") || lower.contains("wlan") {
            "wifi"
        } else if lower.contains("tailscale")
            || lower.contains("easytier")
            || lower.starts_with("wg")
            || lower.starts_with("tun")
        {
            "vpn"
        } else if is_virt {
            "virtual"
        } else if lower.starts_with("en") || lower.starts_with("eth") {
            "ethernet"
        } else {
            "other"
        };

        ifaces.push(NetIface {
            ipv4: ipv4_map.remove(&name).unwrap_or_default(),
            ipv6: ipv6_map.remove(&name).unwrap_or_default(),
            mac: mac_map.remove(&name),
            mtu: mtu_map.remove(&name),
            state: state_map.remove(&name).unwrap_or_else(|| "unknown".into()),
            speed_mbps: speed_map.remove(&name),
            kind: kind.to_string(),
            name,
            rx_mb_s: ((rx_rate * 1000.0).round() / 1000.0) as f32,
            tx_mb_s: ((tx_rate * 1000.0).round() / 1000.0) as f32,
            total_rx_bytes: rx_b,
            total_tx_bytes: tx_b,
        });
    }

    ifaces.sort_by(|a, b| {
        let a_pri = default_iface.as_deref() == Some(a.name.as_str());
        let b_pri = default_iface.as_deref() == Some(b.name.as_str());
        let a_up = a.state == "up" && !a.ipv4.is_empty();
        let b_up = b.state == "up" && !b.ipv4.is_empty();
        b_pri
            .cmp(&a_pri)
            .then_with(|| b_up.cmp(&a_up))
            .then_with(|| {
                (b.rx_mb_s + b.tx_mb_s)
                    .partial_cmp(&(a.rx_mb_s + a.tx_mb_s))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });

    let primary_iface = default_iface.or_else(|| ifaces.first().map(|i| i.name.clone()));
    let primary_ip = primary_iface
        .as_deref()
        .and_then(|n| ifaces.iter().find(|i| i.name == n))
        .and_then(|i| i.ipv4.first())
        .or_else(|| ifaces.iter().find_map(|i| i.ipv4.first()))
        .map(|s| s.split('/').next().unwrap_or(s).to_string());

    let listening_ports = parse_ss_ports(sections.get("PORTS").map(|s| s.as_str()).unwrap_or(""));

    NetworkSnapshot {
        rx_mb_s: ((rx_total * 1000.0).round() / 1000.0) as f32,
        tx_mb_s: ((tx_total * 1000.0).round() / 1000.0) as f32,
        primary_iface,
        primary_ip,
        gateway,
        dns,
        ifaces,
        listening_ports,
    }
}

fn parse_ss_ports(text: &str) -> Vec<ListeningPort> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for line in text.lines() {
        let p: Vec<&str> = line.split_whitespace().collect();
        if p.len() < 5 {
            continue;
        }
        let proto = p[0].to_ascii_lowercase();
        let local = p[4];
        let Some((addr, port_s)) = local.rsplit_once(':') else {
            continue;
        };
        let Ok(port) = port_s.parse::<u16>() else {
            continue;
        };
        if !seen.insert((proto.clone(), addr.to_string(), port)) {
            continue;
        }
        let mut process = None;
        let mut pid = None;
        if let Some(rest) = p.get(6) {
            if let Some(q1) = rest.find('"') {
                if let Some(q2) = rest[q1 + 1..].find('"') {
                    process = Some(rest[q1 + 1..q1 + 1 + q2].to_string());
                }
            }
            if let Some(pos) = rest.find("pid=") {
                let digits: String = rest[pos + 4..]
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                pid = digits.parse().ok();
            }
        }
        out.push(ListeningPort {
            proto,
            address: addr.trim_matches(|c| c == '[' || c == ']').to_string(),
            port,
            process,
            pid,
        });
    }
    out.sort_by_key(|p| (p.port, p.proto.clone()));
    out
}

fn parse_openwrt_network(
    host_id: &str,
    devices_json: &str,
    ifaces_json: &str,
    host_states: &Arc<Mutex<HashMap<String, PerHostState>>>,
) -> NetworkSnapshot {
    let mut ipv4_map: HashMap<String, Vec<String>> = HashMap::new();
    let mut ipv6_map: HashMap<String, Vec<String>> = HashMap::new();
    let mut dns = Vec::new();
    let mut gateway = None;
    let mut primary_iface = None;

    if let Ok(v) = serde_json::from_str::<Value>(ifaces_json) {
        if let Some(list) = v["interface"].as_array() {
            for iface in list {
                let Some(dev) = iface["l3_device"]
                    .as_str()
                    .or_else(|| iface["device"].as_str())
                else {
                    continue;
                };
                if !iface["up"].as_bool().unwrap_or(false) {
                    continue;
                }
                if let Some(arr) = iface["ipv4-address"].as_array() {
                    for a in arr {
                        if let Some(ip) = a["address"].as_str() {
                            let m = a["mask"]
                                .as_u64()
                                .map(|x| format!("/{x}"))
                                .unwrap_or_default();
                            ipv4_map
                                .entry(dev.to_string())
                                .or_default()
                                .push(format!("{ip}{m}"));
                        }
                    }
                }
                if let Some(arr) = iface["ipv6-address"].as_array() {
                    for a in arr {
                        if let Some(ip) = a["address"].as_str() {
                            ipv6_map
                                .entry(dev.to_string())
                                .or_default()
                                .push(ip.to_string());
                        }
                    }
                }
                if let Some(arr) = iface["dns-server"].as_array() {
                    for s in arr.iter().filter_map(|x| x.as_str()) {
                        if !dns.contains(&s.to_string()) {
                            dns.push(s.to_string());
                        }
                    }
                }
                if let Some(routes) = iface["route"].as_array() {
                    for r in routes {
                        if r["target"].as_str() == Some("0.0.0.0") && r["mask"].as_u64() == Some(0)
                        {
                            primary_iface = Some(dev.to_string());
                            gateway = r["nexthop"].as_str().map(String::from);
                        }
                    }
                }
            }
        }
    }

    let now = Instant::now();
    let mut map = host_states.lock().expect("ssh state lock");
    let st = map.entry(host_id.to_string()).or_default();

    let mut ifaces = Vec::new();
    let mut rx_total = 0.0_f64;
    let mut tx_total = 0.0_f64;

    if let Ok(v) = serde_json::from_str::<Value>(devices_json) {
        if let Some(obj) = v.as_object() {
            for (name, val) in obj {
                if name == "lo" {
                    continue;
                }
                let stats = &val["statistics"];
                let rx_b = stats["rx_bytes"].as_u64().unwrap_or(0);
                let tx_b = stats["tx_bytes"].as_u64().unwrap_or(0);
                let (rx_rate, tx_rate) = if let Some((old_rx, old_tx, old_at)) =
                    st.net_prev.insert(name.clone(), (rx_b, tx_b, now))
                {
                    let dt = now.saturating_duration_since(old_at).as_secs_f64();
                    if dt > 0.1 && rx_b >= old_rx && tx_b >= old_tx {
                        (
                            (rx_b - old_rx) as f64 / 1_048_576.0 / dt,
                            (tx_b - old_tx) as f64 / 1_048_576.0 / dt,
                        )
                    } else {
                        (0.0, 0.0)
                    }
                } else {
                    (0.0, 0.0)
                };
                if !name.starts_with("br-") {
                    rx_total += rx_rate;
                    tx_total += tx_rate;
                }
                let speed_mbps = val["speed"]
                    .as_str()
                    .and_then(|s| {
                        s.chars()
                            .take_while(|c| c.is_ascii_digit())
                            .collect::<String>()
                            .parse::<u32>()
                            .ok()
                    })
                    .filter(|&v| v > 0);
                let up =
                    val["up"].as_bool().unwrap_or(false) && val["carrier"].as_bool() != Some(false);
                ifaces.push(NetIface {
                    ipv4: ipv4_map.remove(name).unwrap_or_default(),
                    ipv6: ipv6_map.remove(name).unwrap_or_default(),
                    mac: val["macaddr"].as_str().map(String::from),
                    mtu: val["mtu"].as_u64().map(|m| m as u32),
                    state: if up { "up".into() } else { "down".into() },
                    speed_mbps,
                    kind: if name.starts_with("wlan") || name.starts_with("phy") {
                        "wifi".into()
                    } else if name.starts_with("br-") {
                        "virtual".into()
                    } else {
                        "ethernet".into()
                    },
                    name: name.clone(),
                    rx_mb_s: ((rx_rate * 1000.0).round() / 1000.0) as f32,
                    tx_mb_s: ((tx_rate * 1000.0).round() / 1000.0) as f32,
                    total_rx_bytes: rx_b,
                    total_tx_bytes: tx_b,
                });
            }
        }
    }

    let primary_ip = primary_iface
        .as_deref()
        .and_then(|n| ifaces.iter().find(|i| i.name == n))
        .and_then(|i| i.ipv4.first())
        .or_else(|| ifaces.iter().find_map(|i| i.ipv4.first()))
        .map(|s| s.split('/').next().unwrap_or(s).to_string());

    NetworkSnapshot {
        rx_mb_s: ((rx_total * 1000.0).round() / 1000.0) as f32,
        tx_mb_s: ((tx_total * 1000.0).round() / 1000.0) as f32,
        primary_iface,
        primary_ip,
        gateway,
        dns,
        ifaces,
        listening_ports: Vec::new(),
    }
}

fn parse_docker_section(text: &str) -> DockerSnapshot {
    if text.trim().is_empty() {
        return DockerSnapshot::default();
    }
    let mut server_version = None;
    let mut ps_rows: Vec<&str> = Vec::new();
    let mut inspect_by_id: HashMap<
        String,
        (
            i64,
            Option<String>,
            Option<String>,
            Option<i64>,
            Option<u32>,
            Option<String>,
            Option<String>,
        ),
    > = HashMap::new();
    let mut metrics_by_id: HashMap<String, (Option<f32>, Option<u64>, Option<u64>)> =
        HashMap::new();

    for line in text.lines() {
        if let Some(v) = line.strip_prefix("VER:") {
            if !v.trim().is_empty() {
                server_version = Some(v.trim().to_string());
            }
        } else if let Some(rest) = line.strip_prefix("PS:") {
            ps_rows.push(rest);
        } else if let Some(rest) = line.strip_prefix("INS:") {
            let p: Vec<&str> = rest.split('|').collect();
            if p.len() >= 7 {
                let id = p[0].trim().to_string();
                let created = chrono::DateTime::parse_from_rfc3339(p[1].trim())
                    .map(|d| d.timestamp())
                    .unwrap_or(0);
                let started_at = clean_docker_ts(p[2]);
                let finished_at = clean_docker_ts(p[3]);
                let exit_code = p[4].trim().parse::<i64>().ok();
                let restart_count = p[5].trim().parse::<u32>().ok();
                let restart_policy = (!p[6].trim().is_empty()).then(|| p[6].trim().to_string());
                let ip_address = p
                    .get(7)
                    .and_then(|s| s.split_whitespace().next())
                    .map(String::from);
                inspect_by_id.insert(
                    id,
                    (
                        created,
                        started_at,
                        finished_at,
                        exit_code,
                        restart_count,
                        restart_policy,
                        ip_address,
                    ),
                );
            }
        } else if let Some(rest) = line.strip_prefix("MET:") {
            let p: Vec<&str> = rest.split('|').collect();
            if p.len() >= 3 {
                let cpu = p[1].trim().trim_end_matches('%').parse::<f32>().ok();
                let (used, lim) = parse_docker_mem_usage(p[2]);
                metrics_by_id.insert(p[0].trim().to_string(), (cpu, used, lim));
            }
        }
    }

    let mut running = 0_u32;
    let mut stopped = 0_u32;
    let mut unhealthy = 0_u32;
    let mut items = Vec::with_capacity(ps_rows.len());

    for row in ps_rows {
        let p: Vec<&str> = row.splitn(6, '|').collect();
        if p.len() < 5 {
            continue;
        }
        let id = p[0].trim().to_string();
        let short_id: String = id.chars().take(12).collect();
        let name = p[1].trim().trim_start_matches('/').to_string();
        let image = p[2].trim().to_string();
        let state = p[3].trim().to_string();
        let status = p[4].trim().to_string();
        let lower_st = status.to_ascii_lowercase();
        let health = if lower_st.contains("(unhealthy)") {
            Some("unhealthy".into())
        } else if lower_st.contains("(healthy)") {
            Some("healthy".into())
        } else if lower_st.contains("starting") {
            Some("starting".into())
        } else {
            None
        };
        let ports = p
            .get(5)
            .map(|s| {
                s.split(',')
                    .map(str::trim)
                    .filter(|x| !x.is_empty())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();

        let (
            created,
            started_at,
            finished_at,
            exit_code,
            restart_count,
            restart_policy,
            ip_address,
        ) = inspect_by_id
            .remove(&id)
            .unwrap_or((0, None, None, None, None, None, None));
        let (cpu_pct, mem_used_bytes, mem_limit_bytes) = metrics_by_id
            .get(&id)
            .copied()
            .unwrap_or((None, None, None));

        if state.eq_ignore_ascii_case("running") {
            running += 1;
        } else {
            stopped += 1;
        }
        if matches!(health.as_deref(), Some("unhealthy")) {
            unhealthy += 1;
        }

        items.push(ContainerItem {
            id,
            short_id,
            name,
            image,
            state,
            status,
            health,
            created,
            started_at,
            finished_at,
            exit_code,
            restart_count,
            restart_policy,
            cpu_pct,
            mem_used_bytes,
            mem_limit_bytes,
            ip_address,
            ports,
        });
    }

    items.sort_by(|a, b| {
        let a_run = a.state.eq_ignore_ascii_case("running");
        let b_run = b.state.eq_ignore_ascii_case("running");
        b_run.cmp(&a_run).then_with(|| a.name.cmp(&b.name))
    });

    DockerSnapshot {
        available: server_version.is_some() || !items.is_empty(),
        server_version,
        running,
        stopped,
        unhealthy,
        items,
    }
}

fn clean_docker_ts(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s.starts_with("0001-01-01") {
        None
    } else {
        Some(s.to_string())
    }
}

fn parse_docker_mem_usage(raw: &str) -> (Option<u64>, Option<u64>) {
    let Some((a, b)) = raw.split_once('/') else {
        return (None, None);
    };
    (parse_human_bytes(a.trim()), parse_human_bytes(b.trim()))
}

fn parse_human_bytes(s: &str) -> Option<u64> {
    let num_end = s
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(s.len());
    let val: f64 = s[..num_end].parse().ok()?;
    let unit = s[num_end..].trim().to_ascii_lowercase();
    let mult: f64 = match unit.as_str() {
        "b" | "" => 1.0,
        "kib" | "kb" => 1024.0,
        "mib" | "mb" => 1024.0 * 1024.0,
        "gib" | "gb" => 1024.0 * 1024.0 * 1024.0,
        "tib" | "tb" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((val * mult) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CORE_SAMPLE: &str = "===META===\nnode\nx86_64\n6.8\nLinux\nlinux\n123\n2\n\
        ===CPU_START===\ncpu 10 0 0 10\n===CPU_END===\ncpu 11 0 0 13\n\
        ===MEM===\nMemTotal: 1024 kB\nMemAvailable: 256 kB\n";

    fn ssh_host() -> HostRecord {
        HostRecord {
            id: "node".into(),
            name: "Node".into(),
            mode: HostMode::Ssh,
            address: Some("node".into()),
            ssh_key_path: None,
            os_family: None,
            tags: vec![],
            created_at: 0,
        }
    }

    fn parse_sample(text: &str, timed_out: bool) -> Result<HostSnapshot> {
        parse_linux_snapshot(&ssh_host(), text, timed_out, &Default::default())
    }

    #[test]
    fn ssh_detection_uses_the_same_classifier_as_polling() {
        let detect = |s: &str| connection_result(Ok((format!("HOST=board\n{s}\n"), 3))).has_gpu;
        assert!(detect("HAS_GPU=1"));
        assert!(detect("sysgpu|render|adreno|qcom,adreno|"));
        assert!(detect("sysgpu|0000:02:00.0|xe||8086:1234"));
        assert!(!detect("sysgpu|display|msm|qcom,mdss|"));
        assert!(!detect("sysgpu|display|mali-dp|arm,mali-dp550|"));
    }

    #[test]
    fn mixed_sysfs_and_nvml_host_has_distinct_devices_and_stable_inventory() -> Result<()> {
        use crate::{hardware::Monitor, storage::Storage};
        let dir = std::env::temp_dir().join(format!("lumen-mixed-{}", uuid::Uuid::new_v4()));
        let db = Storage::open(&dir)?;
        let mut monitor = Monitor::default();
        let nvml = serde_json::json!({"gpus": [{
            "name": "A800", "index": 0, "uuid": "GPU-A", "util_pct": 20.,
            "vram_used_mb": 1024., "vram_total_mb": 81920., "processes": [], "throttle_reasons": []
        }]});
        let scan = serde_json::json!({"groups": {"gpu": [
            {"id":"0000:01:00.0", "name":"AMD", "fields":{"driver":"amdgpu","model":"Radeon"}},
            {"id":"0000:02:00.0", "name":"A800", "fields":{"driver":"nvidia"}}
        ]}});
        let sample = format!("{CORE_SAMPLE}===TEMP===\n\
            sysgpu|engine|adreno|qcom,adreno-650.2 qcom,adreno||state=active\n\
            sysgpu|0000:01:00.0|amdgpu||1002:7480|state=active|busy=49|used=0|total=8589934592\n\
            ===GPU_NVML===\n{nvml}\n===HARDWARE===\n{scan}\n===END===\n");
        let mut s = parse_sample(&sample, false)?;
        let summary = s.to_summary("node", HostMode::Ssh, true);
        assert_eq!(summary.gpu_count, 3);
        assert_eq!(summary.gpu_util_max, Some(49.));
        assert_eq!(s.to_gpu_points().len(), 1);
        assert_eq!(s.to_metric_point().gpu_util_max, Some(20.));
        assert!(s.temperatures.is_empty());
        assert!(monitor.observe(&db, &s)?.is_empty());
        let report = monitor.report(&db, "node")?;
        let cards = &report["baseline"]["groups"]["gpu"];
        assert_eq!(cards.as_object().unwrap().len(), 3);
        assert_eq!(cards["platform:engine"]["fields"]["vendor"], "Qualcomm");
        assert_eq!(cards["0000:01:00.0"]["name"], "Radeon");
        let writes = db.meta.lock().unwrap().total_changes();
        s.platform_gpus[1].util_pct = Some(0.);
        s.platform_gpus[1].vram_used_bytes = Some(100);
        assert!(monitor.observe(&db, &s)?.is_empty());
        assert_eq!(db.meta.lock().unwrap().total_changes(), writes);
        drop(db);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn mali_telemetry_is_separate_from_nvml_and_only_inventory_changes_persist() -> Result<()> {
        use crate::{hardware::Monitor, storage::Storage};
        let dir = std::env::temp_dir().join(format!("lumen-mali-{}", uuid::Uuid::new_v4()));
        let db = Storage::open(&dir)?;
        let mut monitor = Monitor::default();
        let sample = format!("{CORE_SAMPLE}===TEMP===\nzone|cpu-thermal|cpu-thermal|57000|\n\
            mali|d00c0000.gpu|arm,mali-450|lima|suspended|248|102270518|125000000|125000000|744000000|125000000 744000000|simple_ondemand\n\
            ===HARDWARE===\n{{\"groups\":{{\"gpu\":[]}}}}\n===END===\n");
        let mut s = parse_sample(&sample, false)?;
        let gpu = &s.platform_gpus[0];
        assert_eq!(gpu.name, "Arm Mali-450");
        assert_eq!(gpu.current_hz, Some(125000000));
        assert_eq!(gpu.max_hz, Some(744000000));
        assert_eq!(gpu.runtime_status.as_deref(), Some("suspended"));
        assert_eq!(gpu.active_ms, Some(248));
        assert_eq!(s.temperatures.len(), 1);
        assert_eq!(s.temperatures[0].id, "soc:SoC");
        assert!(s.gpus.is_empty() && s.gpu_fallback.is_none());
        assert!(s.to_gpu_points().is_empty());
        let summary = s.to_summary("N1", HostMode::Ssh, true);
        assert_eq!(summary.gpu_count, 1);
        assert!(summary.gpu_util_max.is_none());
        assert!(s.to_metric_point().vram_total_mb.is_none());
        assert!(monitor.observe(&db, &s)?.is_empty());
        let writes = db.meta.lock().unwrap().total_changes();
        s.platform_gpus[0].current_hz = Some(744000000);
        s.platform_gpus[0].runtime_status = Some("active".into());
        assert!(monitor.observe(&db, &s)?.is_empty());
        s.platform_gpus.clear();
        s.collection_issues.push(CollectionIssue::Timeout(CollectionSource::Temperature));
        for _ in 0..2 {
            assert!(monitor.observe(&db, &s)?.is_empty());
        }
        assert_eq!(db.meta.lock().unwrap().total_changes(), writes);
        let report = monitor.report(&db, "node")?;
        let baseline = &report["baseline"];
        assert_eq!(baseline["groups"]["gpu"]["platform:d00c0000.gpu"]["fields"]["driver"], "lima");
        assert!(baseline["system"].get("nvidia_driver").is_none());
        assert!(baseline["system"].get("telemetry").is_none());
        drop(db);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn socket_counters_reset_after_loss_or_reboot() -> Result<()> {
        let state = crate::ring::RingStore::new();
        state.ensure_host(&ssh_host());
        let record = |at_ms: i64, boot: &str, count: u64| -> Result<u64> {
            let mut snap = parse_sample(
                &format!("{CORE_SAMPLE}===BOOT_ID===\n{boot}\n===TEMP===\ncount|1|{count}\n\
                    coretemp|coretemp.0|Package id 0|47000|79000\n\
                    coretemp|coretemp.1|Package id 1|62000|95000\n===END===\n"),
                false,
            )?;
            assert_eq!(snap.cpu.temp_c, Some(62.));
            snap.at_ms = at_ms;
            let points = state.record_temperatures(&mut snap);
            state.push_snapshot(snap, HostMode::Ssh);
            Ok(points.iter().find(|p| p.id == "cpu:1").unwrap().events)
        };
        assert_eq!(record(1000, "a", 900)?, 0);
        assert_eq!(record(9000, "a", 903)?, 3);
        assert_eq!(record(17000, "b", 1000)?, 0);
        assert_eq!(record(57000, "b", 1100)?, 0);
        assert_eq!(record(65000, "b", 1)?, 0);
        Ok(())
    }

    #[test]
    fn hardware_identical_scans_do_no_writes_even_after_restart() -> Result<()> {
        use crate::{hardware::Monitor, storage::Storage};
        use lumen_core::HardwareKind;
        let path = std::env::temp_dir().join(format!("lumen-hardware-{}", uuid::Uuid::new_v4()));
        let db = Storage::open(&path)?;
        let writes = || {
            db.meta
                .lock()
                .unwrap()
                .query_row("SELECT total_changes()", [], |r| r.get::<_, i64>(0))
                .unwrap()
        };
        let mut monitor = Monitor::default();
        let data = serde_json::json!({
            "system":{"cuda":"/usr/lib/libcuda.so.595.91.07"},
            "groups":{"network":[
                {"id":"a","name":"eth0","fields":{"state":"up","speed_mbps":"1000","version":"1"}},
                {"id":"b","name":"eth1","fields":{"state":"down"}}
            ]}
        });
        let mut s = parse_sample(
            &format!("{CORE_SAMPLE}===HARDWARE===\n{data}\n===END===\n"),
            false,
        )?;
        // Local collectors deliver the first inventory asynchronously.
        monitor.observe(&db, &parse_sample(CORE_SAMPLE, false)?)?;
        monitor.observe(&db, &s)?;
        let original = writes();
        for i in 0..50 {
            s.at_ms += 60000;
            s.cpu.usage_pct = i as f32;
            s.hardware
                .as_mut()
                .unwrap()
                .groups
                .get_mut(&HardwareKind::Network)
                .unwrap()
                .reverse();
            assert!(monitor.observe(&db, &s)?.is_empty());
        }
        monitor = Monitor::load(&db.meta.lock().unwrap())?;
        monitor.observe(&db, &s)?;
        assert_eq!(writes(), original);
        assert_eq!(
            monitor.report(&db, "node")?["history"],
            serde_json::json!([])
        );
        let rows = s
            .hardware
            .as_mut()
            .unwrap()
            .groups
            .get_mut(&HardwareKind::Network)
            .unwrap();
        rows[0].fields.insert("version".into(), "2".into());
        assert!(monitor.observe(&db, &s)?.is_empty());
        let after = writes();
        monitor.observe(&db, &s)?;
        let result = monitor.report(&db, "node")?;
        assert_eq!(result["history"].as_array().unwrap().len(), 1);
        assert_eq!(result["history"][0]["before"]["version"], "1");
        assert_eq!(result["history"][0]["after"]["version"], "2");
        assert_eq!(writes(), after);
        let truncated = parse_sample(&format!("{CORE_SAMPLE}===HARDWARE===\n{{"), true)?;
        assert!(truncated.collection_issues.is_empty());
        monitor.observe(&db, &truncated)?;
        assert_eq!(writes(), after);
        drop(db);
        std::fs::remove_dir_all(path)?;
        Ok(())
    }

    #[test]
    fn windows_software_displays_do_not_create_inventory_changes_or_missing_alerts() -> Result<()> {
        use crate::{hardware::Monitor, storage::Storage};
        use lumen_core::{HardwareKind, HardwareScan};
        use serde_json::json;

        let path = std::env::temp_dir().join(format!("lumen-displays-{}", uuid::Uuid::new_v4()));
        let db = Storage::open(&path)?;
        let mut s = parse_sample(CORE_SAMPLE, false)?;
        let physical = |id: &str| json!({"id":id,"name":"RTX 3090","fields":{}});
        let one = physical(r"PCI\VEN_10DE&DEV_2204\1");
        let two = physical(r"PCI\VEN_10DE&DEV_2204\2");
        let virtual_id = r"ROOT\DISPLAY\0000";
        let output = json!({"id":virtual_id,"name":"Software output","fields":{}});
        let software = json!({"id":r"sWd\Remote\1","name":"Remote display","fields":{}});
        let scan: HardwareScan = serde_json::from_value(json!({"groups":{
            "gpu":[one, two, output, software],
            "network":[{"id":r"ROOT\NET\0000","name":"Network","fields":{}}]
        }}))?;
        assert_eq!(scan.groups[&HardwareKind::Gpu].len(), 2);
        assert_eq!(scan.groups[&HardwareKind::Network].len(), 1);
        s.hardware = Some(scan);
        let mut monitor = Monitor::default();
        monitor.observe(&db, &s)?;

        // Seed an older database containing an output and its previous driver change.
        let mut saved = monitor.report(&db, "node")?["baseline"].take();
        saved["groups"]["gpu"][virtual_id] = output.clone();
        {
            let conn = db.meta.lock().unwrap();
            conn.execute("UPDATE hardware_state SET data=? WHERE host_id='node'", [saved.to_string()])?;
            for id in [virtual_id, one["id"].as_str().unwrap()] {
                let change = json!({"group":"gpu","device_id":id,"action":"changed"});
                conn.execute("INSERT INTO hardware_changes(host_id,data) VALUES('node',?)", [change.to_string()])?;
            }
            monitor = Monitor::load(&conn)?;
        }
        let writes = db.meta.lock().unwrap().total_changes();
        for _ in 0..2 {
            assert!(monitor.observe(&db, &s)?.is_empty());
        }
        let report = monitor.report(&db, "node")?;
        assert_eq!(report["baseline"]["groups"]["gpu"].as_object().unwrap().len(), 2);
        assert_eq!(report["history"].as_array().unwrap().len(), 1);
        assert_eq!(report["history"][0]["device_id"], one["id"]);
        assert_eq!(db.meta.lock().unwrap().total_changes(), writes);

        // An inventory with only virtual outputs is a complete, empty GPU scan.
        s.hardware = Some(serde_json::from_value(json!({"groups":{"gpu":[output]}}))?);
        assert!(monitor.observe(&db, &s)?.is_empty());
        assert_eq!(monitor.observe(&db, &s)?.len(), 2);
        drop(db);
        std::fs::remove_dir_all(path)?;
        Ok(())
    }

    #[test]
    fn hardware_fault_confirmation_ignores_partial_reads_and_keeps_good_driver() -> Result<()> {
        use crate::{alerts::AlertEngine, storage::Storage};
        use serde_json::json;
        let path = std::env::temp_dir().join(format!("lumen-driver-{}", uuid::Uuid::new_v4()));
        let db = Arc::new(Storage::open(&path)?);
        let engine = AlertEngine::new(db.clone())?;
        let rules: Vec<_> = db
            .list_alert_rules()?
            .into_iter()
            .filter(|r| r.metric == "hardware_fault")
            .collect();
        let mut s = parse_sample(CORE_SAMPLE, false)?;
        let disk = json!({"id":"nvme-a","name":"SSD","fields":{"firmware":"01"}});
        let mut observe = |scan: Value| {
            s.at_ms += 1;
            s.hardware = serde_json::from_value(scan).unwrap();
            engine.evaluate(&s, &rules)
        };
        let ok = json!({"groups":{"disk":[disk]}});
        let missing = json!({"groups":{"disk":[]}});
        for input in [
            ok.clone(),
            missing.clone(),
            json!({}),
            missing.clone(),
            Value::Null,
        ] {
            assert!(observe(input).is_empty());
        }
        let events = observe(missing.clone());
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].subject, "SSD");
        assert!(observe(missing).is_empty());
        assert!(observe(ok).is_empty());
        assert_eq!(
            engine.hardware("node")?["history"][0]["action"],
            "recovered"
        );
        s.at_ms += 1;
        s.gpus.push(serde_json::from_value(
            json!({"index":0,"name":"A800","uuid":"GPU-A",
            "driver_version":"595.91.07","vram_used_mb":1,"vram_total_mb":81920,
            "processes":[],"throttle_reasons":[]}),
        )?);
        s.hardware = Some(serde_json::from_value(
            json!({"system":{"default_nvml":"595.91.07"}}),
        )?);
        engine.evaluate(&s, &rules);
        let mut healthy = s.clone();
        s.at_ms += 1;
        s.hardware = None;
        s.gpus.clear();
        s.set_gpu_fallback(serde_json::from_value(json!({"kind":"driver_mismatch",
            "kernel_version":"595.91.07","library_version":"595.112.07","devices":[]}))?);
        engine.evaluate(&s, &rules);
        let result = engine.hardware("node")?;
        assert_eq!(result["baseline"]["good_system"]["telemetry"], "native");
        assert_eq!(
            result["baseline"]["good_system"]["default_nvml"],
            "595.91.07"
        );
        assert_eq!(result["baseline"]["system"]["default_nvml"], "595.112.07");
        assert_eq!(
            result["history"][0]["after"]["telemetry"],
            "driver_mismatch"
        );
        s.at_ms += 1;
        engine.evaluate(&s, &rules);
        assert_eq!(engine.hardware("node")?["history"], result["history"]);
        healthy.at_ms = s.at_ms + 1;
        engine.evaluate(&healthy, &rules);
        let recovered = engine.hardware("node")?;
        assert_eq!(recovered["history"][0]["after"]["telemetry"], "native");
        assert_eq!(recovered["baseline"]["system"]["default_nvml"], "595.91.07");
        engine.clear(None, Some("node"))?;
        assert_eq!(engine.hardware("node")?, Value::Null);
        drop(engine);
        drop(db);
        std::fs::remove_dir_all(path)?;
        Ok(())
    }

    #[test]
    fn hardware_link_recovery_and_history_retention() -> Result<()> {
        use crate::{hardware::Monitor, storage::Storage};
        use serde_json::json;
        let path = std::env::temp_dir().join(format!("lumen-link-{}", uuid::Uuid::new_v4()));
        let db = Storage::open(&path)?;
        let mut monitor = Monitor::default();
        let mut s = parse_sample(CORE_SAMPLE, false)?;
        let mut scan = |fields: Value| {
            s.at_ms += 300_000;
            s.hardware = Some(
                serde_json::from_value(json!({"groups":{"network":[
                    {"id":"pci0","name":"eth0","fields":fields}
                ]}}))
                .unwrap(),
            );
            monitor.observe(&db, &s)
        };
        let fast = json!({"speed_mbps":"1000","state":"up","driver":"igb"});
        let slow = json!({"speed_mbps":"100","state":"up","driver":"igb"});
        assert!(scan(fast.clone())?.is_empty());
        assert!(scan(slow.clone())?.is_empty());
        assert!(scan(json!({"state":"up"}))?.is_empty());
        assert!(scan(slow.clone())?.is_empty());
        assert_eq!(scan(slow.clone())?.len(), 1);
        assert!(scan(slow)?.is_empty());
        assert!(scan(json!({"driver":"igb"}))?.is_empty());
        assert!(scan(fast)?.is_empty());
        let events = monitor.report(&db, "node")?;
        assert_eq!(events["history"].as_array().unwrap().len(), 2);
        assert_eq!(events["history"][0]["action"], "recovered");
        assert_eq!(events["history"][1]["issue"], "link_slower");
        for n in 0..205 {
            s.kernel = Some(format!("6.{n}"));
            assert!(monitor.observe(&db, &s)?.is_empty());
        }
        let count: i64 = db.meta.lock().unwrap().query_row(
            "SELECT count(*) FROM hardware_changes",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(count, 200);
        assert_eq!(
            monitor.report(&db, "node")?["history"][0]["after"]["kernel"],
            "6.204"
        );
        drop(db);
        std::fs::remove_dir_all(path)?;
        Ok(())
    }

    #[test]
    fn gpu_inventory_is_visible_without_fabricating_metrics() -> Result<()> {
        let sample = format!(
            "{CORE_SAMPLE}===GPU_NVML===\n{}\n===END===\n",
            serde_json::json!({
                "gpus": [],
                "fallback": {
                    "kind": "driver_mismatch", "kernel_version": "595.91.07",
                    "library_version": "595.112.07",
                    "devices": [{"name": "A800", "pci_bus_id": "0000:50:00.0",
                                 "uuid": "GPU-A", "minor": 3}]
                }
            })
        );
        let snap = parse_sample(&sample, false)?;
        let summary = snap.to_summary("node", HostMode::Ssh, true);
        assert_eq!(summary.gpu_count, 1);
        assert!(summary.capabilities.gpu);
        assert_eq!(
            summary.gpu_fallback_kind,
            Some(lumen_core::GpuFallbackKind::DriverMismatch)
        );
        assert_eq!(
            summary.collection_issues,
            [CollectionIssue::Failed(CollectionSource::Gpu)]
        );
        assert_eq!(summary.cpu_pct, Some(25.));
        assert!(summary.vram_used_mb.is_none() && summary.vram_total_mb.is_none());
        assert!(summary.gpu_util_max.is_none() && snap.to_metric_point().gpu_temp_max.is_none());
        assert!(snap.to_gpu_points().is_empty() && snap.to_gpu_proc_points().is_empty());
        let unavailable =
            parse_sample(&sample.replace("driver_mismatch", "nvml_unavailable"), false)?;
        assert_eq!(unavailable.collection_issues, summary.collection_issues);
        Ok(())
    }

    #[test]
    fn driver_warning_survives_fallback_restart_and_partial_samples() -> Result<()> {
        use crate::{alerts::AlertEngine, storage::Storage};
        let path = std::env::temp_dir().join(format!("lumen-nvml-{}", uuid::Uuid::new_v4()));
        let db = Arc::new(Storage::open(&path)?);
        let mut rules = db.rules_for("node")?;
        rules.retain(|r| matches!(r.metric.as_str(), "gpu_driver" | "gpu_missing" | "gpu_temp_c"));
        for r in rules.iter_mut().filter(|r| r.metric == "gpu_temp_c") {
            r.enabled = true;
            r.duration_s = 0;
        }
        let sample = serde_json::json!({
            "gpus":[{"index":0,"name":"A800","uuid":"GPU-A","vram_used_mb":1,
                "vram_total_mb":81920,"temp_c":90,"throttle_reasons":[],"processes":[]}],
            "fallback":{"kind":"matched_nvml","kernel_version":"595.91.07",
                "library_version":"595.112.07","devices":[]}
        });
        let snap = parse_sample(&format!("{CORE_SAMPLE}===GPU_NVML===\n{sample}\n===END===\n"), false)?;
        let engine = AlertEngine::new(db.clone())?;
        let events = engine.evaluate(&snap, &rules);
        assert_eq!(events.len(), 2);
        assert!(events.iter().any(|e| e.rule_id == "builtin-gpu_driver" && e.severity == "warn"
            && e.message.contains("兼容 NVML") && e.message.contains("595.112.07") && !e.one_shot));
        assert!(events.iter().any(|e| e.rule_id == "builtin-gpu_temp_c"));
        drop(engine);
        let engine = AlertEngine::new(db.clone())?;
        let mut native = snap.clone();
        native.gpu_fallback = None;
        let mut lost = snap.clone();
        lost.gpus.clear();
        lost.gpu_fallback.as_mut().unwrap().kind = lumen_core::GpuFallbackKind::DriverMismatch;
        lost.collection_issues.push(CollectionIssue::Failed(CollectionSource::Gpu));
        let mut empty = native.clone();
        empty.gpus.clear();
        let mut partial = native.clone();
        partial.collection_issues.push(CollectionIssue::Timeout(CollectionSource::Partial));
        let mut time = snap.at_ms;
        for mut s in [lost, snap.clone(), native.clone(), partial, native.clone(), snap] {
            time += 8000;
            s.at_ms = time;
            assert!(engine.evaluate(&s, &rules).is_empty());
        }
        rules.retain(|r| r.metric == "gpu_driver");
        for mut s in [empty, native.clone()] {
            time += 8000;
            s.at_ms = time;
            assert!(engine.evaluate(&s, &rules).is_empty());
        }
        assert_eq!(db.list_alert_events(true)?.len(), 2);
        native.at_ms = time + 8000;
        let resolved = engine.evaluate(&native, &rules);
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].severity, "resolved");
        assert_eq!(resolved[0].rule_id, "builtin-gpu_driver");
        assert_eq!(db.list_alert_events(true)?[0].rule_id, "builtin-gpu_temp_c");
        drop(engine);
        drop(db);
        std::fs::remove_dir_all(path)?;
        Ok(())
    }

    #[test]
    fn matched_nvml_preserves_telemetry_and_ordinary_samples_clear_fallback() -> Result<()> {
        let mut probe = serde_json::json!({
            "gpus": [{"name": "A800", "index": 0, "uuid": "GPU-A", "util_pct": 98.,
                "temp_c": 63., "memory_temp_c": 72., "vram_used_mb": 60747.3, "vram_total_mb": 81920.,
                "throttle_reasons": [], "processes": []}],
            "fallback": {"kind": "matched_nvml", "source": "private", "kernel_version": "595.91.07",
                         "library_version": "595.112.07", "devices": []}
        });
        for matched in [true, false] {
            if !matched {
                probe["fallback"] = Value::Null;
            }
            let snap = parse_sample(
                &format!("{CORE_SAMPLE}===GPU_NVML===\n{probe}\n===END===\n"),
                false,
            )?;
            assert!(snap.collection_issues.is_empty());
            assert_eq!(snap.gpu_fallback.is_some(), matched);
            if matched {
                assert_eq!(
                    snap.gpu_fallback.as_ref().unwrap().source,
                    Some(lumen_core::NvmlSource::Private)
                );
            }
            assert_eq!(snap.gpus[0].memory_temp_c, Some(72.));
            let point = &snap.to_gpu_points()[0];
            assert_eq!(point.util_pct, Some(98.));
            assert_eq!(point.temp_c, Some(63.));
            assert_eq!(point.vram_used_mb, 60747.3);
        }
        Ok(())
    }

    #[test]
    fn hardware_and_workload_transitions_survive_restart() -> Result<()> {
        use crate::{alerts::AlertEngine, storage::Storage};
        use serde_json::json;
        let path = std::env::temp_dir().join(format!("lumen-obs-{}", uuid::Uuid::new_v4()));
        let db = Arc::new(Storage::open(&path)?);
        let engine = AlertEngine::new(db.clone())?;
        let mut rules = db.list_alert_rules()?;
        rules.retain(|r| {
            matches!(
                r.metric.as_str(),
                "first_online" | "reboot" | "gpu_missing" | "root_readonly" | "docker_exit"
            )
        });
        for rule in &mut rules {
            rule.enabled = true;
            rule.duration_s = 0;
        }
        let mut s = parse_sample(CORE_SAMPLE, false)?;
        s.collection_issues.clear();
        s.boot_id = Some(uuid::Uuid::new_v4().to_string());
        s.root_read_only = Some(false);
        s.gpus.push(serde_json::from_value(json!({
            "index":0,"name":"Test","uuid":"GPU-A","vram_used_mb":0.0,
            "vram_total_mb":8192.0,"throttle_reasons":[],"processes":[]
        }))?);
        s.docker.available = true;
        s.docker.items.push(serde_json::from_value(json!({
            "id":"abc","short_id":"abc","name":"trainer","image":"python",
            "state":"running","status":"Up","created":0,"ports":[]
        }))?);
        let initial = engine.evaluate(&s, &rules);
        assert_eq!(initial.len(), 1);
        assert_eq!(initial[0].rule_id, "builtin-first_online");
        assert!(initial[0].one_shot);
        drop(engine);
        let engine = AlertEngine::new(db.clone())?;
        s.at_ms += 1;
        assert!(engine.evaluate(&s, &rules).is_empty());
        s.at_ms += 1;
        s.boot_id = Some(uuid::Uuid::new_v4().to_string());
        s.root_read_only = Some(true);
        s.gpus.clear();
        s.set_gpu_fallback(serde_json::from_value(json!({
            "kind":"driver_mismatch", "devices":[{"name":"Test","pci_bus_id":"0000:50:00.0",
                "minor":1,"uuid":"GPU-B"}]
        }))?);
        s.docker.items[0].state = "exited".into();
        s.docker.items[0].exit_code = Some(137);
        let changes = engine.evaluate(&s, &rules);
        assert_eq!(changes.len(), 3);
        assert!(
            changes
                .iter()
                .any(|e| e.one_shot && e.rule_id == "builtin-reboot")
        );
        assert!(
            changes
                .iter()
                .any(|e| e.one_shot && e.message.contains("137"))
        );
        assert_eq!(
            db.list_alert_events(true)?[0].rule_id,
            "builtin-root_readonly"
        );
        s.at_ms += 1;
        s.collection_issues.clear();
        s.gpu_fallback = None;
        s.root_read_only = None;
        let missing = engine.evaluate(&s, &rules);
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].subject, "GPU-A");
        engine.retire_missing_gpu(missing[0].id)?;
        assert_eq!(db.list_alert_events(true)?.len(), 1);
        s.root_read_only = Some(false);
        s.at_ms += 1;
        assert!(engine.evaluate(&s, &rules).is_empty());
        assert!(engine.evaluate(&s, &rules).is_empty());
        s.at_ms += 1;
        let resolved = engine.evaluate(&s, &rules);
        assert_eq!(resolved.len(), 1);
        assert_eq!(resolved[0].severity, "resolved");
        assert!(db.list_alert_events(true)?.is_empty());
        drop(engine);
        drop(db);
        std::fs::remove_dir_all(path)?;
        Ok(())
    }

    #[test]
    fn boot_and_root_mode_are_optional_and_separate() {
        let snap = parse_sample(CORE_SAMPLE, false).unwrap();
        assert!(snap.root_read_only.is_none() && snap.boot_id.is_none());
        let sample = format!(
            "{CORE_SAMPLE}===BOOT_ID===\na34b1486-b843-4ae6-8b24-4c84fb44fc41\n===ROOT_MODE===\nro\n===END===\n"
        );
        let snap = parse_sample(&sample, false).unwrap();
        assert_eq!(snap.root_read_only, Some(true));
        assert_eq!(
            snap.boot_id.unwrap(),
            "a34b1486-b843-4ae6-8b24-4c84fb44fc41"
        );
    }

    #[test]
    fn optional_failures_preserve_live_metrics_and_identify_each_source() {
        let out = format!(
            "{CORE_SAMPLE}===DF===\n===ISSUE_DF===\ntimeout\n\
            ===PORTS===\ntcp LISTEN 0 128 127.0.0.1:80 *:*\n\
            ===DOCKER===\n===ISSUE_DOCKER===\nfailed\n\
            ===GPU_NVML===\n===ISSUE_GPU_NVML===\ntimeout\n===END===\n"
        );
        let snap = parse_sample(&out, false).unwrap();
        assert_eq!(snap.cpu.usage_pct, 25.0);
        assert_eq!(snap.memory.used_pct, 75.0);
        assert_eq!(snap.network.listening_ports[0].port, 80);
        assert_eq!(snap.to_metric_point().gpu_util_max, None);
        let ring = crate::ring::RingStore::new();
        let now = snap.at_ms;
        ring.push_snapshot(snap, HostMode::Ssh);
        let fleet = ring.fleet_summaries(now);
        let node = fleet.iter().find(|h| h.id == "node").unwrap();
        assert!(node.online);
        assert_eq!(node.cpu_pct, Some(25.0));
        assert_eq!(
            serde_json::to_value(&node.collection_issues).unwrap(),
            serde_json::json!([
                {"source": "mounts", "kind": "timeout"},
                {"source": "docker", "kind": "failed"},
                {"source": "gpu", "kind": "timeout"}
            ])
        );
    }

    #[test]
    fn deadline_keeps_only_complete_sections_and_rejects_broken_core() {
        let out = format!(
            "{CORE_SAMPLE}===DF===\n/dev/root ext4 1024 512 512 50% /\n\
            ===GPU_NVML===\n[{{\"index\":"
        );
        let snap = parse_sample(&out, true).unwrap();
        assert_eq!(snap.disks.len(), 1);
        assert_eq!(
            snap.collection_issues,
            [CollectionIssue::Timeout(CollectionSource::Gpu)]
        );
        let snap = parse_sample(&out, false).unwrap();
        assert_eq!(
            snap.collection_issues,
            [CollectionIssue::Failed(CollectionSource::Gpu)]
        );
        let cut = format!("{CORE_SAMPLE}===DF===\n/dev/root ext4 1024 512 512 50% /par");
        let snap = parse_sample(&cut, true).unwrap();
        assert!(snap.disks.is_empty());
        assert_eq!(
            snap.collection_issues,
            [
                CollectionIssue::Timeout(CollectionSource::Partial),
                CollectionIssue::Timeout(CollectionSource::Mounts),
            ]
        );
        assert!(parse_sample("login banner", false).is_err());
        assert!(parse_sample(CORE_SAMPLE, true).is_err());
        assert!(parse_sample(&CORE_SAMPLE.replace("MemTotal", "invalid"), false).is_err());
        assert!(
            parse_sample(&format!("{CORE_SAMPLE}===GPU_NVML===\n===END==="), false)
                .unwrap()
                .collection_issues
                .is_empty()
        );
    }

    #[test]
    fn ssh_heartbeat_expires_without_creating_fake_history_and_recovers() {
        let ring = crate::ring::RingStore::new();
        ring.ensure_host(&ssh_host());
        let status = |now| {
            ring.fleet_summaries(now)
                .into_iter()
                .find(|h| h.id == "node")
                .unwrap()
        };
        let issue = CollectionIssue::Failed(CollectionSource::System);
        assert!(!status(1_000).online);
        ring.record_ssh_contact("node", 1_000, issue);
        assert!(status(1_000).online);
        assert!(ring.latest("node").is_none());
        let mut snap = parse_sample(CORE_SAMPLE, false).unwrap();
        snap.at_ms = 2_000;
        ring.push_snapshot(snap.clone(), HostMode::Ssh);
        assert!(status(2_000).collection_issues.is_empty());
        ring.record_ssh_contact("node", 20_000, issue);
        let current = status(40_000);
        assert!(current.online);
        assert_eq!(current.last_seen_ms, 20_000);
        assert_eq!(current.collection_issues, [issue]);
        assert_eq!(current.cpu_pct, None);
        assert_eq!(ring.latest("node").unwrap().at_ms, 2_000);
        assert_eq!(ring.hot_points_since("node", 0).0.len(), 1);
        assert!(!status(50_001).online);
        snap.at_ms = 51_000;
        ring.push_snapshot(snap, HostMode::Ssh);
        assert!(status(51_000).collection_issues.is_empty());
        assert_eq!(status(51_000).cpu_pct, Some(25.0));
    }

    #[test]
    fn ps_elapsed_preserves_commands_and_handles_older_ps() {
        let rows = parse_ps_lines(
            "42 user 66.0 1.2 2048 Sl  90061 python python train.py\n\
             ---MEMPROCS---\n\
             42 user 66.0 1.2 2048 Sl  90062 python python train.py\n\
             23 root 0.0 0.0 192 S 0 sh sh -c true\n\
             17 root 0.1 0.1 1024 S sshd /usr/sbin/sshd -D",
            4,
        );
        assert_eq!(rows.len(), 3);
        let row = |pid| rows.iter().find(|p| p.pid == pid).unwrap();
        assert_eq!(row(42).elapsed_s, Some(90061));
        assert_eq!(row(42).cmd, "python train.py");
        assert_eq!(row(23).elapsed_s, Some(0));
        assert_eq!(row(17).elapsed_s, None);
        assert_eq!(row(17).name, "sshd");
    }

    #[test]
    fn ssh_target_parser_handles_ports_and_at_in_username() {
        let a = parse_ssh_target("root@192.168.1.1").unwrap();
        assert_eq!(a.destination, "root@192.168.1.1");
        assert_eq!(a.port, None);

        let b = parse_ssh_target("admin@corp.local@10.0.0.5:2222").unwrap();
        assert_eq!(b.destination, "admin@corp.local@10.0.0.5");
        assert_eq!(b.port, Some(2222));

        assert!(parse_ssh_target("root@1.2.3.4; rm -rf /").is_err());
    }

    #[test]
    fn lsblk_groups_partitions_under_physical_disks() {
        let lsblk = r#"NAME="nvme0n1" TYPE="disk" SIZE="2000398934016" MODEL="Samsung 990 PRO" TRAN="nvme" ROTA="0" SERIAL="S123" MOUNTPOINT="" PKNAME=""
NAME="nvme0n1p2" TYPE="part" SIZE="1999000000000" MODEL="" TRAN="" ROTA="0" SERIAL="" MOUNTPOINT="/" PKNAME="nvme0n1"
NAME="sda" TYPE="disk" SIZE="16000900661248" MODEL="WDC WD160EDGZ" TRAN="sata" ROTA="1" SERIAL="W456" MOUNTPOINT="" PKNAME=""
NAME="sda1" TYPE="part" SIZE="16000000000000" MODEL="" TRAN="" ROTA="1" SERIAL="" MOUNTPOINT="/home/zr/data16t" PKNAME="sda""#;
        let df = "/dev/nvme0n1p2 ext4 1900000000 460000000 1440000000 25% /\n\
                  tmpfs tmpfs 25000000 4000 24996000 1% /run\n\
                  /dev/sda1 ext4 15000000000 6000000000 9000000000 40% /home/zr/data16t\n";
        let mut mounts = parse_df_ptk_lines(df);
        let phys = parse_lsblk_and_attach_mounts(lsblk, &mut mounts);
        assert_eq!(phys.len(), 2);
        let nvme = phys.iter().find(|d| d.name == "nvme0n1").unwrap();
        assert_eq!(nvme.model.as_deref(), Some("Samsung 990 PRO"));
        assert_eq!(nvme.rotational, Some(false));
        assert_eq!(nvme.mounts.len(), 1);
        assert_eq!(nvme.mounts[0].mount, "/");
    }
}
