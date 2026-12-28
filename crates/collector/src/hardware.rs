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
    #[cfg(windows)]
    adapters: Vec<lumen_core::PlatformGpu>,
}

// Only known PCI display controllers enter the GPU panel. HardwareScan
// already excluded software outputs from the inventory.
#[cfg(any(windows, test))]
fn windows_adapter(item: &lumen_core::HardwareDevice) -> Option<lumen_core::PlatformGpu> {
    let id = item.id.to_ascii_uppercase();
    let vendor = match id.strip_prefix("PCI\\VEN_")?.split_once('&')?.0 {
        "8086" => "Intel",
        "1002" => "AMD",
        "10DE" => "NVIDIA",
        "5143" => "Qualcomm",
        _ => return None,
    };
    let driver = item.fields.get("driver");
    Some(lumen_core::PlatformGpu {
        id: item.id.clone(),
        name: item.name.clone(),
        vendor: vendor.into(),
        bus: lumen_core::GpuBus::Pci,
        driver: match item.fields.get("version") {
            Some(version) => Some(format!(
                "{} {version}",
                driver.map(String::as_str).unwrap_or(vendor)
            )),
            None => driver.cloned(),
        },
        ..Default::default()
    })
}

impl Scanner {
    #[cfg(windows)]
    pub fn windows_gpus(&self, nvml_devices: bool) -> Vec<lumen_core::PlatformGpu> {
        self.adapters
            .iter()
            .filter(|gpu| !nvml_devices || gpu.vendor != "NVIDIA")
            .cloned()
            .collect()
    }

    pub fn poll(&mut self) -> Option<HardwareScan> {
        if let Some(rx) = &mut self.pending {
            let result = match rx.try_recv() {
                Err(oneshot::error::TryRecvError::Empty) => return None,
                result => result.unwrap_or_default(),
            };
            self.pending = None;
            #[cfg(windows)]
            if let Some(items) = result.groups.get(&lumen_core::HardwareKind::Gpu) {
                self.adapters = items.iter().filter_map(windows_adapter).collect();
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_core::HardwareDevice;

    #[test]
    fn windows_inventory_ignores_virtual_outputs_and_never_guesses_memory() {
        let adapter = |id: &str| {
            windows_adapter(&HardwareDevice {
                id: id.into(),
                name: "Display controller".into(),
                fields: [("version".into(), "31.0.1".into())].into(),
            })
        };
        assert!(adapter(r"ROOT\DISPLAY\0001").is_none());
        assert!(adapter(r"SWD\REMOTE\0000").is_none());
        let intel = adapter(r"PCI\VEN_8086&DEV_1234\1").unwrap();
        assert_eq!(intel.driver.as_deref(), Some("Intel 31.0.1"));
        assert!(intel.vram_total_bytes.is_none() && intel.util_pct.is_none());
        assert_eq!(adapter(r"PCI\VEN_1002&DEV_1234\1").unwrap().vendor, "AMD");
        #[cfg(windows)]
        {
            let scan = Scanner {
                adapters: vec![intel, adapter(r"PCI\VEN_10DE&DEV_1234\1").unwrap()],
                ..Default::default()
            };
            assert_eq!(scan.windows_gpus(false).len(), 2);
            assert_eq!(scan.windows_gpus(true).len(), 1);
            assert_eq!(scan.windows_gpus(true)[0].vendor, "Intel");
        }
    }
}
