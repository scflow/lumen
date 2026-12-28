"""Read-only inventory shared by Linux SSH, Hub and Agent. No GPU contexts."""
import json
import os
from pathlib import Path
import re
import subprocess
import time

SYS = Path("/sys")


def read(path):
    try:
        return path.read_text(errors="replace").strip()[:240]
    except OSError:
        return ""


def command(deadline, *args):
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        return ""
    try:
        return subprocess.check_output(args, stderr=subprocess.DEVNULL,
                                       env=dict(os.environ, LC_ALL="C"),
                                       timeout=min(remaining, 0.6)).decode(errors="replace")
    except (OSError, subprocess.SubprocessError):
        return ""


def fields(**values):
    return {k: v.strip()[:240] for k, v in values.items() if v and v.strip()}


def system(deadline):
    info = {}
    try:
        installed = sorted(p.name for p in Path("/lib/modules").iterdir()
                           if p.is_dir() and (p / "kernel").is_dir())
        if installed:
            info["installed_kernels"] = ", ".join(installed)[-512:]
    except OSError:
        pass
    info.update(fields(rocm=read(Path("/opt/rocm/.info/version"))))
    libraries = {"libnvidia-ml.so.1": "nvml", "libcuda.so.1": "cuda",
                 "libamdhip64.so": "hip", "libze_intel_gpu.so.1": "level_zero"}
    for line in command(deadline, "ldconfig", "-p").splitlines():
        spec, sep, path = line.strip().partition(" => ")
        key = libraries.get(spec.split(" ", 1)[0])
        if not sep or not key or key in info or not path.startswith("/"):
            continue
        target = os.path.realpath(path)
        if os.path.isfile(target):
            info[key] = target[:512]
            if key == "nvml":
                version = re.fullmatch(r"libnvidia-ml\.so\.(\d+(?:\.\d+){1,3})", os.path.basename(target))
                if version:
                    info["default_nvml"] = version.group(1)
    return info


def driver(path):
    link = path / "driver"
    try:
        link.lstat()
    except FileNotFoundError:
        return {}
    return fields(driver=link.resolve(strict=True).name,
                  version=read(link / "module/version"),
                  module_srcversion=read(link / "module/srcversion"))


def device(identity, name, data):
    return dict(id=identity, name=name, fields=data)


def pci_devices(deadline):
    if not (SYS / "bus/pci").exists() and (SYS / "bus/platform/devices").is_dir():
        # The Hub merges platform GPUs separately on boards built without PCI.
        return [], []
    labels = {}
    for line in command(deadline, "lspci", "-D").splitlines():
        address, _, label = line.partition(" ")
        labels[address] = label.partition(": ")[2][:160]
    displays, controllers = [], []
    for path in sorted((SYS / "bus/pci/devices").iterdir()):
        code = (path / "class").read_text().strip()
        if not code.startswith(("0x03", "0x01")):
            continue
        display = code.startswith("0x03")
        address = path.name
        vendor = read(path / "vendor")
        brand = {"0x10de": "NVIDIA", "0x1002": "AMD", "0x8086": "Intel"}.get(vendor, vendor)
        model = read(path / "device")
        data = driver(path)
        data.update(fields(pci=address, vendor=brand, device_id=model))
        if not data.get("driver"):
            data["driver"] = "unbound"
        name = " ".join([brand, model]).strip() or address
        data.update(fields(model=labels.get(address)))
        if display:
            lines = read(Path("/proc/driver/nvidia/gpus") / address / "information")
            params = {k.strip(): v.strip() for k, _, v in (s.partition(":") for s in lines.splitlines())}
            data.update(fields(model=params.get("Model"), uuid=params.get("GPU UUID"),
                               vbios=params.get("Video BIOS") or read(path / "vbios_version")))
        else:
            for host in path.glob("host*/scsi_host/host*"):
                fw = read(host / "fw_version") or read(host / "version_fw") or read(host / "fwrev")
                if fw:
                    data["firmware"] = fw
                    break
        (displays if display else controllers).append(device(address, name, data))
    return displays, controllers


def network(deadline):
    result = []
    for path in sorted((SYS / "class/net").iterdir()):
        if not (path / "device").is_symlink():
            continue
        parent = (path / "device").resolve(strict=True)
        data = driver(parent)
        details = command(deadline, "ethtool", "-i", path.name)
        params = {k: v.strip() for k, _, v in (s.partition(":") for s in details.splitlines())}
        # Wireless rates fluctuate with signal strength, even on a stable link.
        speed = "" if (path / "wireless").exists() else read(path / "speed")
        state = read(path / "operstate")
        data.update(fields(mac=read(path / "address"), pci=parent.name,
                           state=state if state in ("up", "down") else "",
                           speed_mbps=speed if speed.isdigit() and int(speed) > 0 else "",
                           firmware=params.get("firmware-version"),
                           version=data.get("version") or params.get("version"),
                           driver=data.get("driver") or params.get("driver")))
        port = read(path / "phys_port_name") or read(path / "dev_port") or path.name
        result.append(device(parent.name + "/" + port, path.name, data))
    return result


def disks():
    result = []
    for path in sorted((SYS / "block").iterdir()):
        if not (path / "device").is_symlink() or path.name.startswith(("sr", "fd")):
            continue
        parent = (path / "device").resolve(strict=True)
        serial = read(parent / "serial")
        model = read(parent / "model")
        wwid = read(path / "wwid") or read(parent / "wwid")
        state = read(parent / "state")
        data = driver(parent)
        data.update(fields(serial=serial, wwid=wwid, node=path.name, state=state,
                           firmware=read(parent / "firmware_rev") or read(parent / "rev")))
        result.append(device(wwid or serial or path.name, model or path.name, data))
    return result


def scan():
    deadline = time.monotonic() + 2.0
    info, groups = system(deadline), {}
    # Do not turn a failed directory read into an empty device list.
    try:
        groups["gpu"], groups["controller"] = pci_devices(deadline)
    except OSError:
        pass
    for kind, collect in (("network", lambda: network(deadline)), ("disk", disks)):
        try:
            groups[kind] = collect()
        except OSError:
            pass
    return dict(system=info, groups=groups)


if __name__ == "__main__":
    print(json.dumps(scan()))
