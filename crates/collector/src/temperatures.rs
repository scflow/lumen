//! Decode the small sysfs probe without assuming hwmon numbers are stable.
use lumen_core::TemperatureSensor;
use std::collections::BTreeMap;

fn millidegrees(raw: &str) -> Option<f32> {
    let t = raw.parse::<i32>().ok()?;
    (1..150_000)
        .contains(&t)
        .then(|| (t as f32 / 100.).round() / 10.)
}

pub fn parse(text: &str) -> Vec<TemperatureSensor> {
    let mut sensors = BTreeMap::<String, TemperatureSensor>::new();
    let mut counts = BTreeMap::new();
    for line in text.lines().take(1024) {
        let fields: Vec<_> = line.split('|').collect();
        if let ["count", package, count] = fields.as_slice() {
            if let Ok(n) = count.parse::<u64>() {
                counts.insert(format!("cpu:{package}"), n);
            }
            continue;
        }
        let [chip, dev, label, raw, crit] = fields.as_slice() else {
            continue;
        };
        let Some(celsius) = millidegrees(raw) else {
            continue;
        };
        let id = match *chip {
            "coretemp" if label.starts_with("Package id ") => format!("cpu:{}", &label[11..]),
            "coretemp" if label.starts_with("Core ") => {
                format!("core:{}", dev.trim_start_matches("coretemp."))
            }
            "coretemp" => continue,
            "k10temp" | "zenpower" if matches!(*label, "Tctl" | "Tdie" | "temp1") => {
                format!("cpu:{dev}")
            }
            "k10temp" | "zenpower" => continue,
            "nvme" if matches!(*label, "Composite" | "temp1") => format!("nvme:{dev}"),
            "nvme" => format!("aux:{dev} {label}"),
            // A thermal zone identifies the GPU area, not an NVML index.
            "zone"
                if matches!(
                    *dev,
                    "gpu-thermal" | "gpu_thermal" | "gpu-therm" | "GPU-therm"
                ) =>
            {
                format!("gpu_zone:{dev}")
            }
            "zone" | "cpu_thermal" | "soc_thermal" => "soc:SoC".into(),
            "scpi_sensors" if *label == "aml_thermal" => "soc:SoC".into(),
            "scpi_sensors" => continue,
            "acpitz" => format!("board:ACPI {dev}"),
            n if n.starts_with("pch_") => format!("board:{chip}"),
            n if n.starts_with("mt76") || n.starts_with("iwlwifi") => format!("wifi:{chip}"),
            _ => format!("nic:{dev}"),
        };
        // Keep one hottest core per socket, and collapse aliases of the same SoC sensor.
        if sensors.get(&id).is_some_and(|old| old.celsius >= celsius) {
            continue;
        }
        sensors.insert(
            id.clone(),
            TemperatureSensor {
                id,
                source: format!("{chip} / {label}"),
                celsius,
                critical_c: millidegrees(crit),
                throttle_count: None,
            },
        );
    }
    for (id, count) in counts {
        if let Some(sensor) = sensors.get_mut(&id) {
            sensor.throttle_count = Some(count);
        }
    }
    sensors.into_values().collect()
}

pub fn cpu_max(sensors: &[TemperatureSensor]) -> Option<f32> {
    sensors
        .iter()
        .filter(|s| s.id.starts_with("cpu:"))
        .map(|s| s.celsius)
        .reduce(f32::max)
}

#[cfg(target_os = "linux")]
pub async fn local_sensors()
-> Result<(Vec<TemperatureSensor>, Vec<lumen_core::PlatformGpu>), lumen_core::CollectionIssue> {
    use lumen_core::{CollectionIssue, CollectionSource};
    use std::process::Stdio;
    let probe = tokio::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(
            concat!(
                include_str!("temperatures.sh"),
                "\n",
                include_str!("platform_gpu.sh")
            )
            .replace("\r\n", "\n"),
        )
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(std::time::Duration::from_secs(2), probe).await {
        Ok(Ok(output)) if output.status.success() => {
            let raw = String::from_utf8_lossy(&output.stdout);
            Ok((parse(&raw), crate::platform_gpu::parse(&raw)))
        }
        Ok(_) => Err(CollectionIssue::Failed(CollectionSource::Temperature)),
        Err(_) => Err(CollectionIssue::Timeout(CollectionSource::Temperature)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hottest_socket_and_core_keep_their_own_limits() {
        let sensors = parse(
            "count|1|405
coretemp|coretemp.0|Package id 0|47000|79000
coretemp|coretemp.1|Package id 1|59000|95000
coretemp|coretemp.1|Core 0|44000|95000
coretemp|coretemp.1|Core 1|52000|95000
nvme|nvme0|Composite|34850|84500
nvme|nvme0|Sensor 1|-273150|",
        );
        assert_eq!(cpu_max(&sensors), Some(59.));
        assert_eq!(sensors.len(), 4);
        assert_eq!(sensors[0].celsius, 52.);
        assert_eq!(sensors[2].critical_c, Some(95.));
        assert_eq!(sensors[2].throttle_count, Some(405));
        assert_eq!(sensors[3].celsius, 34.9);
    }

    #[test]
    fn gpu_thermal_zones_do_not_replace_soc_or_cpu_readings() {
        let readings =
            parse("zone|gpu-thermal|gpu-thermal|48500|\nzone|soc-thermal|soc-thermal|55000|");
        assert_eq!(readings.len(), 2);
        assert_eq!(readings[0].id, "gpu_zone:gpu-thermal");
        assert_eq!(readings[0].celsius, 48.5);
        assert_eq!(readings[1].id, "soc:SoC");
        assert_eq!(cpu_max(&readings), None);
    }

    #[test]
    fn router_and_soc_are_not_cpu_packages() {
        let sensors = parse(
            "mt7615_phy1|pci|temp1|48000|
scpi_sensors|dev|aml_thermal|54000|
zone|cpu-thermal|cpu-thermal|54000|",
        );
        assert_eq!(cpu_max(&sensors), None);
        assert_eq!(sensors.len(), 2);
        assert_eq!(sensors[0].id, "soc:SoC");
        assert_eq!(sensors[1].id, "wifi:mt7615_phy1");
    }
}
