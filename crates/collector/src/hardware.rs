use lumen_core::{HARDWARE_INTERVAL_SECS, HardwareScan};
use std::time::{Duration, Instant};
use tokio::process::Command;
use tokio::sync::oneshot;

pub const LINUX_HARDWARE: &str = include_str!("hardware_linux.py");

/// The relatively slow OS queries never hold up normal telemetry. Deliver the
/// result once, so consecutive ordinary samples cannot confirm a disappearance.
#[derive(Default)]
pub(crate) struct Scanner {
    next: Option<Instant>,
    pending: Option<oneshot::Receiver<HardwareScan>>,
}

impl Scanner {
    pub fn poll(&mut self) -> Option<HardwareScan> {
        if let Some(rx) = &mut self.pending {
            let result = match rx.try_recv() {
                Err(oneshot::error::TryRecvError::Empty) => return None,
                result => result.unwrap_or_default(),
            };
            self.pending = None;
            return Some(result);
        }
        if self.next.is_some_and(|t| t > Instant::now()) {
            return None;
        }
        let mut cmd = if cfg!(target_os = "linux") {
            let mut c = Command::new("python3");
            c.args(["-I", "-B", "-c", LINUX_HARDWARE]);
            c
        } else if cfg!(windows) {
            let mut c = Command::new("powershell.exe");
            c.args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                include_str!("hardware_windows.ps1"),
            ]);
            #[cfg(windows)]
            c.creation_flags(0x08000000);
            c
        } else {
            return None;
        };
        self.next = Some(Instant::now() + Duration::from_secs(HARDWARE_INTERVAL_SECS));
        let (tx, rx) = oneshot::channel();
        self.pending = Some(rx);
        tokio::spawn(async move {
            let output =
                tokio::time::timeout(Duration::from_secs(20), cmd.kill_on_drop(true).output())
                    .await;
            let scan = output
                .ok()
                .and_then(Result::ok)
                .filter(|o| o.status.success())
                .and_then(|o| serde_json::from_slice(&o.stdout).ok())
                .unwrap_or_default();
            let _ = tx.send(scan);
        });
        None
    }
}
