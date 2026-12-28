//! A shared classifier for SSH connection tests, Linux and OpenWrt samples.
//! A class symlink or a device name is only a discovery hint.
use lumen_core::{GpuBus, PlatformGpu};
use std::collections::BTreeMap;

fn text(raw: &str) -> Option<String> {
    (!raw.is_empty() && raw.len() <= 80 && !raw.contains(char::is_control)).then(|| raw.to_owned())
}

fn positive(raw: &str) -> Option<u64> {
    raw.parse().ok().filter(|&v| v > 0)
}

fn model_number(raw: &str) -> bool {
    (2..=4).contains(&raw.len()) && raw.bytes().all(|b| b.is_ascii_digit())
}

fn mali_model(raw: &str) -> Option<String> {
    let model = raw.to_ascii_uppercase();
    let digits = model.strip_prefix(['T', 'G']).unwrap_or(&model);
    model_number(digits).then(|| format!("Arm Mali-{model}"))
}

fn platform_identity(driver: &str, dt: &str, model: &str) -> Option<(&'static str, String)> {
    // Keep all compatible strings. A later generic architecture must not
    // overwrite a specific GPU model, and display-only nodes are not GPUs.
    let dt: Vec<_> = dt.split_ascii_whitespace().take(16).collect();
    let has = |s: &str| dt.contains(&s);
    let mali = dt
        .iter()
        .filter_map(|s| s.strip_prefix("arm,mali-"))
        .find_map(mali_model);
    let family = if has("arm,mali-bifrost") {
        Some("Bifrost")
    } else if has("arm,mali-valhall-csf") || has("arm,mali-valhall-jm") || has("arm,mali-valhall") {
        Some("Valhall")
    } else if has("arm,mali-midgard") {
        Some("Midgard")
    } else {
        None
    };
    if mali.is_some()
        || family.is_some()
        || matches!(
            driver,
            "lima" | "panfrost" | "panthor" | "mali" | "mali_kbase" | "mali-kbase" | "mali-utgard"
        )
        || dt.iter().any(|s| s.ends_with("-mali") && s.contains(','))
    {
        let reported = model
            .split_ascii_whitespace()
            .next()
            .and_then(|s| s.strip_prefix("Mali-"))
            .and_then(mali_model);
        let name = reported.or(mali).unwrap_or_else(|| {
            if has("rockchip,rk3588-mali") {
                "Arm Mali-G610".into()
            } else if has("rockchip,rk3568-mali") {
                "Arm Mali-G52".into()
            } else if let Some(family) = family {
                format!("Arm Mali ({family})")
            } else {
                "Arm Mali".into()
            }
        });
        return Some(("Arm", name));
    }

    // qcom,adreno-650.2 encodes a model and patch. Newer hexadecimal
    // chip IDs cannot be translated into product numbers this way.
    let adreno = dt.iter().find_map(|s| {
        let (num, patch) = s.strip_prefix("qcom,adreno-")?.split_once('.')?;
        (model_number(num) && patch.parse::<u16>().is_ok()).then_some(num)
    });
    if adreno.is_some()
        || has("qcom,adreno")
        || has("qcom,adreno-3xx")
        || has("qcom,kgsl-3d0")
        || matches!(driver, "adreno" | "kgsl-3d0" | "kgsl_3d0")
    {
        let reported = model
            .strip_prefix("Adreno (TM) ")
            .or_else(|| model.strip_prefix("Adreno "))
            .filter(|s| model_number(s));
        let name = reported.or(adreno).map_or_else(
            || "Qualcomm Adreno".into(),
            |num| format!("Qualcomm Adreno {num}"),
        );
        return Some(("Qualcomm", name));
    }
    if matches!(driver, "v3d" | "vc4_v3d")
        || dt
            .iter()
            .any(|s| s.starts_with("brcm,") && s.ends_with("-v3d"))
    {
        return Some(("Broadcom", "Broadcom VideoCore V3D".into()));
    }
    if matches!(driver, "powervr" | "pvr" | "pvrsrvkm")
        || has("img,img-rogue")
        || has("img,img-axe")
        || has("thead,th1520-gpu")
    {
        return Some(("Imagination", "Imagination PowerVR".into()));
    }
    if driver == "etnaviv-gpu" || has("vivante,gc") {
        return Some(("Vivante", "Vivante GC".into()));
    }
    let tegra = dt
        .iter()
        .filter_map(|s| s.strip_prefix("nvidia,"))
        .find(|s| matches!(*s, "ga10b" | "gv11b" | "gp10b" | "gm20b" | "gk20a"));
    if tegra.is_some()
        || driver == "nvgpu"
        || dt
            .iter()
            .any(|s| s.starts_with("nvidia,tegra") && s.ends_with("-gpu"))
    {
        let name = tegra.map_or_else(
            || "NVIDIA Tegra GPU".into(),
            |s| format!("NVIDIA Tegra {}", s.to_ascii_uppercase()),
        );
        return Some(("NVIDIA", name));
    }
    None
}

fn pci_identity(driver: &str, pci: &str) -> Option<(&'static str, String)> {
    let (vendor, device) = pci.split_once(':')?;
    if device.len() != 4 || !device.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let brand = match (vendor, driver) {
        ("1002", "amdgpu" | "radeon") => "AMD",
        ("8086", "i915" | "xe") => "Intel",
        ("10DE" | "10de", "nouveau") => "NVIDIA",
        _ => return None,
    };
    Some((
        brand,
        format!("{brand} GPU (0x{})", device.to_ascii_lowercase()),
    ))
}

fn utilization(vendor: &str, driver: &str, fields: &BTreeMap<&str, &str>) -> Option<f32> {
    let raw = match vendor {
        "Arm" => {
            // Rockchip BSP devfreq load_show: <percent>@<hz>Hz.
            let (pct, freq) = fields.get("rk_load")?.split_once('@')?;
            positive(freq.strip_suffix("Hz")?)?;
            pct
        }
        "Qualcomm" => fields.get("kgsl_busy")?.strip_suffix('%')?.trim(),
        "AMD" if driver == "amdgpu" => fields.get("busy")?,
        "NVIDIA" if driver != "nouveau" => {
            let load = fields.get("tegra_load")?.parse::<u16>().ok()?;
            return (load <= 1000).then_some(load as f32 / 10.);
        }
        _ => return None,
    };
    raw.parse::<u8>().ok().filter(|&v| v <= 100).map(f32::from)
}

fn parse_line(line: &str) -> Option<PlatformGpu> {
    let mut parts = line.split('|');
    let tag = parts.next()?;
    let id = text(parts.next()?)?;
    let (driver, dt, pci, fields) = match tag {
        "sysgpu" => {
            let driver = parts.next()?;
            let dt = parts.next()?;
            let pci = parts.next()?;
            let fields = parts
                .take(24)
                .filter_map(|s| s.split_once('='))
                .collect::<BTreeMap<_, _>>();
            (driver, dt, pci, fields)
        }
        "mali" => {
            let dt = parts.next()?;
            let driver = parts.next()?;
            let keys = [
                "state",
                "active",
                "suspended",
                "hz",
                "min",
                "max",
                "levels",
                "governor",
            ];
            let fields = keys.into_iter().zip(parts).collect::<BTreeMap<_, _>>();
            if fields.len() != keys.len() {
                return None;
            }
            (driver, dt, "", fields)
        }
        _ => return None,
    };
    let get = |key: &str| fields.get(key).copied().unwrap_or("").trim();
    let (bus, (vendor, name)) = if pci.is_empty() {
        (
            GpuBus::Platform,
            platform_identity(driver, dt, get("model"))?,
        )
    } else {
        (GpuBus::Pci, pci_identity(driver, pci)?)
    };
    let active = get("state") == "active";
    let clock = |hz: &str, mhz: &str| match bus {
        GpuBus::Platform => positive(get(hz)),
        GpuBus::Pci if active && vendor == "Intel" => positive(get(mhz))?.checked_mul(1_000_000),
        _ => None,
    };
    let mut frequencies_hz: Vec<_> = get("levels")
        .split_ascii_whitespace()
        .take(64)
        .filter_map(positive)
        .collect();
    frequencies_hz.sort_unstable();
    frequencies_hz.dedup();
    let vram_total_bytes = (active && driver == "amdgpu")
        .then(|| positive(get("total")))
        .flatten();
    Some(PlatformGpu {
        id,
        bus,
        name,
        vendor: vendor.into(),
        driver: text(driver),
        runtime_status: text(get("state")),
        active_ms: get("active").parse().ok(),
        suspended_ms: get("suspended").parse().ok(),
        current_hz: clock("hz", "mhz").or_else(|| {
            (active && vendor == "Qualcomm")
                .then(|| positive(get("kgsl_hz")))
                .flatten()
        }),
        min_hz: clock("min", "min_mhz"),
        max_hz: clock("max", "max_mhz"),
        frequencies_hz,
        governor: text(get("governor")),
        util_pct: active
            .then(|| utilization(vendor, driver, &fields))
            .flatten(),
        vram_total_bytes,
        vram_used_bytes: vram_total_bytes
            .and_then(|total| get("used").parse().ok().filter(|&used| used <= total)),
    })
}

pub fn parse(output: &str) -> Vec<PlatformGpu> {
    let mut devices = Vec::new();
    for gpu in output
        .lines()
        .filter(|s| s.starts_with("sysgpu|") || s.starts_with("mali|"))
        .filter_map(parse_line)
    {
        if !devices.iter().any(|d: &PlatformGpu| d.id == gpu.id) {
            devices.push(gpu);
            if devices.len() == 16 {
                break;
            }
        }
    }
    devices
}

#[cfg(test)]
mod tests;
