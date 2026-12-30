//! An opt-in, long-lived sh channel for the built-in probes only.
//! Interactive actions and streams keep using their own SSH channels.
use super::{
    DETECT_SCRIPT, LINUX_PROBE_SCRIPT, OPENWRT_PROBE_SCRIPT, PerHostState, run_ssh_into, spawn_ssh,
    ssh_command,
};
use anyhow::{Result, anyhow, ensure};
use lumen_core::HostRecord;
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::task::JoinHandle;
use tokio::time::timeout;

type Hosts = Arc<Mutex<HashMap<String, PerHostState>>>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Probe {
    Detect,
    Linux,
    LinuxKernel,
    LinuxHardware,
    LinuxKernelHardware,
    OpenWrt,
}

impl Probe {
    fn script(self) -> &'static str {
        static LINUX: OnceLock<String> = OnceLock::new();
        static WITH_KERNEL: OnceLock<String> = OnceLock::new();
        static WITH_HARDWARE: OnceLock<String> = OnceLock::new();
        static WITH_BOTH: OnceLock<String> = OnceLock::new();
        let with_hardware = |script: &str| {
            script.replace("# HARDWARE_PROBE", &format!(
                "echo '===HARDWARE==='\nprobe HARDWARE 3 python3 -I -B - <<'LUMEN_HARDWARE'\n{}\nLUMEN_HARDWARE",
                lumen_collector::LINUX_HARDWARE
            ))
        };
        match self {
            Self::Detect => DETECT_SCRIPT,
            Self::OpenWrt => OPENWRT_PROBE_SCRIPT,
            Self::Linux => LINUX.get_or_init(|| {
                // Only these literal arguments can reach the remote shell.
                let mode = match std::env::var("LUMEN_SSH_NVML_CACHE").as_deref() {
                    Ok("0" | "false") => "off",
                    Ok("1" | "true") => "always",
                    _ => "auto",
                };
                LINUX_PROBE_SCRIPT.replace("NVML_CACHE_MODE", mode)
            }),
            Self::LinuxHardware => WITH_HARDWARE.get_or_init(|| with_hardware(Self::Linux.script())),
            Self::LinuxKernelHardware => WITH_BOTH.get_or_init(|| with_hardware(Self::LinuxKernel.script())),
            Self::LinuxKernel => WITH_KERNEL.get_or_init(|| {
                Self::Linux.script().replace(
                    "# KERNEL_PROBE",
                    concat!(
                        "echo '===KERNEL==='\nprobe KERNEL 2 python3 - <<'LUMEN_KERNEL'\n",
                        include_str!("../kernel_probe.py"),
                        "\nLUMEN_KERNEL\n"
                    ),
                )
            }),
        }
    }
}

pub(super) async fn capture(
    host: &HostRecord,
    states: &Hosts,
    probe: Probe,
    seconds: u64,
) -> Result<(String, u32)> {
    let start = Instant::now();
    let mut out = Vec::new();
    timeout(
        Duration::from_secs(seconds),
        run(host, states, probe, &mut out),
    )
    .await
    .map_err(|e| anyhow!(e).context(format!("SSH timed out after {seconds}s")))??;
    Ok((
        String::from_utf8_lossy(&out).into_owned(),
        start.elapsed().as_millis() as u32,
    ))
}

pub(super) async fn run(
    host: &HostRecord,
    states: &Hosts,
    probe: Probe,
    out: &mut Vec<u8>,
) -> Result<()> {
    let address = host
        .address
        .as_deref()
        .ok_or_else(|| anyhow!("Missing SSH address"))?;
    let key = host.ssh_key_path.as_deref();
    if !matches!(
        std::env::var("LUMEN_SSH_PERSISTENT").as_deref(),
        Ok("1" | "true")
    ) {
        run_ssh_into(address, key, "sh -s", probe.script(), out).await?;
        return Ok(());
    }

    // At most one poll runs per host. Check the channel out for the duration
    // of this request. On cancellation, timeout, or a framing error the child
    // is dropped, so late output can never be consumed as the next sample.
    let cached = states
        .lock()
        .unwrap()
        .entry(host.id.clone())
        .or_default()
        .session
        .take();
    let mut channel = match cached {
        Some(mut s) if s.address == address && s.key.as_deref() == key => {
            if s.child.try_wait()?.is_none() {
                s
            } else {
                Session::connect(address, key)?
            }
        }
        _ => Session::connect(address, key)?,
    };
    channel.execute(probe, probe.script(), out).await?;
    if let Some(state) = states.lock().unwrap().get_mut(&host.id) {
        state.session = Some(channel);
    }
    Ok(())
}

pub(super) struct Session {
    address: String,
    key: Option<String>,
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    errors: JoinHandle<String>,
    loaded: Option<Probe>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.errors.abort();
        // spawn_ssh uses kill_on_drop, including while a remote probe is hung.
    }
}

impl Session {
    fn connect(address: &str, key: Option<&str>) -> Result<Self> {
        let mut cmd = ssh_command(address, key, true)?;
        cmd.arg("sh -s");
        Self::start(cmd, address, key)
    }

    fn start(mut cmd: Command, address: &str, key: Option<&str>) -> Result<Self> {
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = spawn_ssh(cmd)?;
        let mut stderr = child.stderr.take().unwrap();
        let errors = tokio::spawn(async move {
            // Preserve OpenSSH's authentication errors for the existing backoff
            // policy. Continue draining even after the diagnostic buffer fills.
            let mut first = Vec::new();
            let _ = (&mut stderr).take(8192).read_to_end(&mut first).await;
            let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
            String::from_utf8_lossy(&first).trim().to_owned()
        });
        Ok(Self {
            address: address.to_owned(),
            key: key.map(str::to_owned),
            input: child.stdin.take().unwrap(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
            errors,
            loaded: None,
        })
    }

    async fn execute(&mut self, probe: Probe, script: &str, out: &mut Vec<u8>) -> Result<()> {
        // Only fixed scripts from the executable are sent. A subshell isolates
        // exit, variables and functions. Redirect stdin so tools cannot eat
        // shell commands intended for the following poll.
        if self.loaded != Some(probe) {
            let definition = format!("lumen_poll() (\n{}\n)\n", script.replace("\r\n", "\n"));
            self.input.write_all(definition.as_bytes()).await?;
            self.loaded = Some(probe);
        }
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let command = format!(
            "printf '\\n{tag}:begin\\n'; lumen_poll </dev/null; printf '\\n{tag}:%s\\n' \"$?\"\n"
        );
        self.input.write_all(command.as_bytes()).await?;
        let mut stream = (&mut self.output).take(32 * 1024 * 1024);
        let mut started = false;
        loop {
            let offset = out.len();
            if stream.read_until(b'\n', out).await? == 0 {
                ensure!(stream.limit() > 0, "SSH sample exceeded 32 MiB");
                let detail = timeout(Duration::from_millis(300), &mut self.errors)
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or_default();
                return Err(anyhow!("SSH probe channel closed: {detail}"));
            }
            let suffix = out[offset..].strip_prefix(tag.as_bytes());
            if !started {
                started = suffix == Some(b":begin\n");
                out.clear();
            } else if let Some(status) = suffix {
                ensure!(status == b":0\n", "SSH probe failed");
                // Remove the separator newline, preserving the exact payload.
                out.truncate(offset.saturating_sub(1));
                return Ok(());
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn shell() -> Result<Session> {
        let mut cmd = Command::new("sh");
        cmd.arg("-s");
        Session::start(cmd, "local", None)
    }

    #[tokio::test]
    async fn one_shell_isolates_samples_and_loads_each_probe_once() -> Result<()> {
        timeout(Duration::from_secs(6), async {
            let mut s = shell()?;
            let pid = s.child.id();
            let mut out = vec![];
            s.input.write_all(b"echo 'welcome banner'\n").await?;
            let script = "cat <<'END'\n===META===\nEND\nprintf 'no newline'; exit 0";
            s.execute(Probe::Detect, script, &mut out).await?;
            assert_eq!(out, b"===META===\nno newline");
            out.clear();
            s.execute(Probe::Detect, "exit 2", &mut out).await?;
            assert_eq!(out, b"===META===\nno newline");
            out.clear();
            s.execute(Probe::OpenWrt, "echo '{\"ok\":1}'", &mut out)
                .await?;
            assert_eq!(out, b"{\"ok\":1}\n");
            assert_eq!(s.child.id(), pid);
            assert!(s.child.try_wait()?.is_none());
            Ok::<_, anyhow::Error>(())
        })
        .await?
    }

    #[tokio::test]
    async fn rejects_failures_and_retains_partial_data_until_deadline() -> Result<()> {
        let mut s = shell()?;
        let mut out = vec![];
        assert!(
            timeout(
                Duration::from_secs(3),
                s.execute(Probe::Detect, "exit 7", &mut out)
            )
            .await?
            .is_err()
        );
        drop(s);
        let mut s = shell()?;
        out.clear();
        let slow = "echo '===CPU_START==='; echo 'cpu 1 2 3 4'; sleep 1";
        assert!(
            timeout(
                Duration::from_millis(300),
                s.execute(Probe::Linux, slow, &mut out)
            )
            .await
            .is_err()
        );
        assert_eq!(out, b"===CPU_START===\ncpu 1 2 3 4\n");
        drop(s);
        let mut next = shell()?;
        out.clear();
        timeout(
            Duration::from_secs(3),
            next.execute(Probe::Linux, "echo fresh", &mut out),
        )
        .await??;
        assert_eq!(out, b"fresh\n");
        Ok(())
    }

    #[tokio::test]
    async fn probe_definitions_are_valid_posix_shell() -> Result<()> {
        for probe in [
            Probe::Detect,
            Probe::Linux,
            Probe::LinuxKernel,
            Probe::LinuxHardware,
            Probe::LinuxKernelHardware,
            Probe::OpenWrt,
        ] {
            let mut s = shell()?;
            let definition = format!(
                "test_probe() (\n{}\n)\n",
                probe.script().replace("\r\n", "\n")
            );
            s.input.write_all(definition.as_bytes()).await?;
            let mut out = vec![];
            timeout(
                Duration::from_secs(4),
                s.execute(probe, "command -v test_probe", &mut out),
            )
            .await??;
            assert_eq!(out, b"test_probe\n");
        }
        Ok(())
    }
}
