use super::*;

#[test]
fn specific_compatible_and_reported_models_win_over_generic_entries() {
    let rows = [
        (
            "panthor|rockchip,rk3588-mali arm,mali-valhall-csf|",
            "Arm Mali-G610",
        ),
        (
            "panfrost|arm,mali-bifrost rockchip,rk3568-mali|",
            "Arm Mali-G52",
        ),
        (
            "mali_kbase|arm,mali-bifrost||model=Mali-G31 2 cores r0p1",
            "Arm Mali-G31",
        ),
        ("panfrost|arm,mali-valhall-jm|", "Arm Mali (Valhall)"),
        ("|arm,mali-g57|", "Arm Mali-G57"),
        ("msm|qcom,adreno-650.2 qcom,adreno|", "Qualcomm Adreno 650"),
        (
            "adreno|qcom,adreno-43050a01 qcom,adreno|",
            "Qualcomm Adreno",
        ),
        ("vc4_v3d||", "Broadcom VideoCore V3D"),
        ("|brcm,2712-v3d|", "Broadcom VideoCore V3D"),
        ("|img,img-rogue|", "Imagination PowerVR"),
        ("etnaviv-gpu||", "Vivante GC"),
        ("nvgpu|nvidia,ga10b|", "NVIDIA Tegra GA10B"),
    ];
    for (row, expected) in rows {
        let device = parse_line(&format!("sysgpu|node|{row}")).unwrap();
        assert_eq!(device.name, expected);
        assert_eq!(device.bus, GpuBus::Platform);
    }
}

#[test]
fn ignores_display_media_npu_and_duplicate_aliases() {
    let rows = "sysgpu|gpu|meson-drm|amlogic,meson-vpu|\n\
                    sysgpu|dp|mali-dp|arm,mali-dp500|\n\
                    sysgpu|dsi|vc4|brcm,bcm2711-vc5|\n\
                    sysgpu|display|msm|qcom,mdss|\n\
                    sysgpu|other|rknpu|rockchip,rk3588-rknpu|\n\
                    sysgpu|vpu|v4l2|arm,mali-v500|\n\
                    sysgpu|fb|simpledrm||\n\
                    sysgpu|card|nvidia||10DE:1234\n\
                    sysgpu|card|amdgpu||8086:1234\n\
                    sysgpu|core|v3d||\nsysgpu|core|v3d||";
    let devices = parse(rows);
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].vendor, "Broadcom");
}

#[test]
fn load_units_and_counters_are_driver_specific() {
    for (row, expected) in [
        (
            "mali_kbase|||state=active|rk_load=37@600000000Hz",
            Some(37.),
        ),
        ("panthor|||state=active|rk_load=37", None),
        ("panthor|||state=active|rk_load=101@600000000Hz", None),
        ("nvgpu|||state=active|tegra_load=375", Some(37.5)),
        ("nvgpu|||state=active|tegra_load=1001", None),
        ("nvgpu|||state=suspended|tegra_load=0", None),
        ("kgsl-3d0|||state=active|kgsl_busy=0 %", Some(0.)),
        ("adreno|||state=active|kgsl_busy=99", None),
        ("lima|||state=active|active=900|suspended=100|busy=90", None),
        ("amdgpu||1002:abcd|state=active|busy=100", Some(100.)),
    ] {
        assert_eq!(
            parse_line(&format!("sysgpu|node|{row}")).unwrap().util_pct,
            expected,
            "{row}"
        );
    }
    let invalid = parse_line("sysgpu|a|amdgpu||1002:7480|state=active|used=20|total=10").unwrap();
    assert_eq!(invalid.vram_used_bytes, None);
    assert_eq!(invalid.vram_total_bytes, Some(10));
}

#[cfg(unix)]
#[test]
fn shell_discovers_bus_and_class_aliases_once_and_skips_inactive_counters() {
    use std::{fs, os::unix::fs::symlink, process::Command};
    let root = std::env::temp_dir().join(format!("lumen-sysgpu-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let write = |path: &str, value: &str| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("{value}\n")).unwrap();
    };
    let alias = |path: &str, target: &str| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        symlink(root.join(target), path).unwrap();
    };
    let n1 = "bus/platform/devices/d00c0000.gpu";
    write(
        &format!("{n1}/uevent"),
        "DRIVER=lima\nOF_COMPATIBLE_0=amlogic,meson-gxl-mali\nOF_COMPATIBLE_1=arm,mali-450",
    );
    write(&format!("{n1}/power/runtime_status"), "suspended");
    write(&format!("{n1}/power/runtime_active_time"), "248");
    write(&format!("{n1}/devfreq/d00c0000.gpu/cur_freq"), "125000000");
    write(
        &format!("{n1}/devfreq/d00c0000.gpu/available_frequencies"),
        "125000000 744000000",
    );
    write(&format!("{n1}/devfreq/d00c0000.gpu/load"), "90@125000000Hz");
    alias("bus/platform/drivers/lima/d00c0000.gpu", n1);
    alias("class/drm/renderD130/device", n1);
    alias("class/devfreq/d00c0000.gpu/device", n1);
    write("bus/platform/devices/unrelated.gpu/uevent", "DRIVER=other");
    write(
        "bus/platform/drivers/mali_kbase/core0/uevent",
        "DRIVER=mali_kbase",
    );
    write(
        "bus/platform/drivers/mali_kbase/core0/gpuinfo",
        "Mali-G610 4 cores r0p0",
    );
    write(
        "bus/platform/drivers/mali_kbase/core0/power/runtime_status",
        "active",
    );
    write(
        "bus/platform/drivers/mali_kbase/core0/devfreq/clk/load",
        "15@300000000Hz",
    );
    write("devices/render-engine/uevent", "DRIVER=msm");
    write(
        "devices/render-engine/of_node/compatible",
        "qcom,adreno-650.2\0qcom,adreno\0",
    );
    alias("class/drm/renderD129/device", "devices/render-engine");
    write(
        "devices/compute/uevent",
        "DRIVER=nvgpu\nOF_COMPATIBLE_0=nvidia,ga10b",
    );
    write("devices/compute/power/runtime_status", "active");
    write("devices/compute/load", "345");
    write("class/devfreq/gpu-domain/cur_freq", "900000000");
    alias("class/devfreq/gpu-domain/device", "devices/compute");
    write(
        "devices/graphics/uevent",
        "DRIVER=kgsl-3d0\nOF_COMPATIBLE_0=qcom,kgsl-3d0",
    );
    write("devices/graphics/power/runtime_status", "active");
    write("class/kgsl/kgsl-3d0/gpu_model", "Adreno (TM) 740");
    write("class/kgsl/kgsl-3d0/gpuclk", "600000000");
    write("class/kgsl/kgsl-3d0/gpu_busy_percentage", "67 %");
    alias("class/kgsl/kgsl-3d0/device", "devices/graphics");
    write(
        "bus/platform/devices/unbound.gpu/uevent",
        "OF_COMPATIBLE_0=arm,mali-g52",
    );
    write("bus/platform/devices/unbound.gpu/devfreq/bus/cur_freq", "1");
    write(
        "bus/platform/devices/unbound.gpu/devfreq/core/cur_freq",
        "2",
    );
    for (driver, id, pci, state, attr, value) in [
        (
            "amdgpu",
            "0000:01:00.0",
            "1002:7480",
            "active",
            "gpu_busy_percent",
            "0",
        ),
        (
            "xe",
            "0000:02:00.0",
            "8086:abcd",
            "active",
            "tile0/gt0/freq0/act_freq",
            "1250",
        ),
        (
            "i915",
            "0000:03:00.0",
            "8086:abcd",
            "active",
            "drm/card3/gt_act_freq_mhz",
            "800",
        ),
        (
            "amdgpu",
            "0000:04:00.0",
            "1002:7480",
            "suspended",
            "gpu_busy_percent",
            "88",
        ),
        (
            "nvidia",
            "0000:05:00.0",
            "10DE:1234",
            "active",
            "gpu_busy_percent",
            "11",
        ),
    ] {
        let path = format!("bus/pci/drivers/{driver}/{id}");
        write(
            &format!("{path}/uevent"),
            &format!("DRIVER={driver}\nPCI_CLASS=30000\nPCI_ID={pci}"),
        );
        write(&format!("{path}/power/runtime_status"), state);
        write(&format!("{path}/{attr}"), value);
        alias(&format!("class/drm/renderD{id}/device"), &path);
    }
    write(
        "bus/pci/drivers/amdgpu/0000:01:00.0/mem_info_vram_total",
        "8589934592",
    );
    write(
        "bus/pci/drivers/amdgpu/0000:01:00.0/mem_info_vram_used",
        "0",
    );
    let script = include_str!("../platform_gpu.sh")
        .replace("/sys/", "./")
        .replace("\r\n", "\n");
    let run = |mode| {
        let out = Command::new("sh")
            .args(["-c", &script])
            .current_dir(&root)
            .env("lumen_detect_only", mode)
            .output()
            .unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let detection = run("1");
    let raw = run("0");
    fs::remove_dir_all(root).unwrap();
    assert!(!detection.contains('='));
    assert!(!raw.contains("busy=88") && !raw.contains("90@") && !raw.contains("nvidia|"));
    let gpus = parse(&raw);
    assert_eq!(gpus.len(), 10, "{raw}");
    assert_eq!(raw.lines().count(), gpus.len());
    assert_eq!(parse(&detection).len(), gpus.len());
    let find = |id: &str| gpus.iter().find(|g| g.id == id).unwrap();
    let gpu = find("d00c0000.gpu");
    assert_eq!(gpu.name, "Arm Mali-450");
    assert_eq!(gpu.runtime_status.as_deref(), Some("suspended"));
    assert_eq!(gpu.active_ms, Some(248));
    assert_eq!(gpu.current_hz, Some(125000000));
    assert_eq!(gpu.frequencies_hz, [125000000, 744000000]);
    assert_eq!(find("core0").name, "Arm Mali-G610");
    assert_eq!(find("core0").util_pct, Some(15.));
    assert_eq!(find("render-engine").name, "Qualcomm Adreno 650");
    assert_eq!(find("compute").util_pct, Some(34.5));
    assert_eq!(find("compute").current_hz, Some(900000000));
    assert_eq!(find("graphics").name, "Qualcomm Adreno 740");
    assert_eq!(find("graphics").util_pct, Some(67.));
    assert_eq!(find("graphics").current_hz, Some(600000000));
    assert!(find("unbound.gpu").current_hz.is_none());
    let amd = find("0000:01:00.0");
    assert_eq!(amd.bus, GpuBus::Pci);
    assert_eq!(amd.util_pct, Some(0.));
    assert_eq!(amd.vram_used_bytes, Some(0));
    assert_eq!(amd.vram_total_bytes, Some(8589934592));
    assert_eq!(find("0000:02:00.0").current_hz, Some(1_250_000_000));
    assert_eq!(find("0000:03:00.0").current_hz, Some(800_000_000));
}

#[test]
fn missing_optional_metrics_are_unknown_and_unrelated_devices_are_ignored() {
    let raw = "zone|cpu-thermal|cpu-thermal|56000|\n\
                   mali|d0100000.vpu||meson-drm|active|99|33|0|0|0||\n\
                   mali|gpu|arm,mali-t860|panfrost|active|0||0|||250000000 125000000 125000000|\n\
                   mali|alt.gpu|arm,mali-bifrost|||||||||\n\
                   mali|incomplete|arm,mali-450|lima";
    let devs = parse(raw);
    assert_eq!(devs.len(), 2);
    assert_eq!(devs[0].name, "Arm Mali-T860");
    assert_eq!(devs[0].active_ms, Some(0));
    assert_eq!(devs[0].suspended_ms, None);
    assert_eq!(devs[0].current_hz, None);
    assert_eq!(devs[0].frequencies_hz, [125000000, 250000000]);
    assert!(devs[1].driver.is_none());
}
