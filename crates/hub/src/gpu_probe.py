"""Embedded Linux SSH probe. Never start a CUDA context during polling."""
import ctypes, json, os, re, stat, sys, time
from pathlib import Path

VERSION = re.compile(r"[0-9]+(?:\.[0-9]+){1,3}")
MISMATCH = 18  # NVML_ERROR_LIB_RM_VERSION_MISMATCH
MAX_LIBRARY_BYTES = 32 * 1024 * 1024

def kernel_version():
    try:
        version = Path("/sys/module/nvidia/version").read_text().strip()
        return version if VERSION.fullmatch(version) else None
    except (OSError, UnicodeError):
        return None

def loaded_version():
    # Use the library actually mapped by this probe, not a package version.
    try:
        with open("/proc/self/maps", errors="replace") as mappings:
            for line in mappings:
                version = line.strip().partition("/libnvidia-ml.so.")[2]
                if VERSION.fullmatch(version):
                    return version
    except OSError:
        pass
    return None

def inventory():
    devices = []
    try:
        paths = sorted(Path("/proc/driver/nvidia/gpus").iterdir())
    except OSError:
        return devices
    for path in paths:
        try:
            lines = (path / "information").read_text(errors="replace").splitlines()
        except OSError:
            continue
        fields = {k.strip(): v.strip() for k, _, v in (line.partition(":") for line in lines)}
        minor = fields.get("Device Minor", "")
        uuid = fields.get("GPU UUID", "")
        devices.append(dict(name=fields.get("Model") or "NVIDIA GPU", pci_bus_id=path.name,
                            minor=int(minor) if minor.isdecimal() else None,
                            uuid=uuid if uuid.startswith("GPU-") else None))
    return devices

def load(name):
    try:
        return ctypes.CDLL(name)
    except OSError:
        return None

def start_nvml(lib, expected=None):
    try:
        rc = lib.nvmlInit_v2()
        if rc:
            return None, rc
        count = ctypes.c_uint()
        rc = lib.nvmlDeviceGetCount_v2(ctypes.byref(count))
        buf = ctypes.create_string_buffer(80)
        driver = buf.value.decode("ascii", "replace") if lib.nvmlSystemGetDriverVersion(buf, 80) == 0 else None
        if rc or (expected and (driver != expected or not count.value)):
            lib.nvmlShutdown()
            return None, rc
        return (lib, count.value, driver), 0
    except (OSError, AttributeError):
        return None, None

def user_id():
    uid = os.geteuid()
    return uid if uid and uid == os.getuid() else None

def private_path(kernel, create=False):
    uid = user_id()
    home = os.environ.get("HOME", "")
    if not uid or not VERSION.fullmatch(kernel) or not home.startswith("/") or home == "/":
        return None
    folder = Path(home)
    if os.path.realpath(home) != str(folder):
        return None
    for part in ("", ".local", "share", "lumen", "nvml"):
        folder = folder / part
        try:
            info = folder.lstat()
        except FileNotFoundError:
            if not create or not part:
                return None
            folder.mkdir(mode=0o700, exist_ok=True)
            info = folder.lstat()
        if not stat.S_ISDIR(info.st_mode) or info.st_uid != uid or info.st_mode & 0o022:
            return None
    return folder / ("libnvidia-ml.so." + kernel)

def open_library(path, owner, writable_mask):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    try:
        info = os.fstat(fd)
        if (info.st_uid != owner or not stat.S_ISREG(info.st_mode)
                or info.st_mode & writable_mask or not 0 < info.st_size <= MAX_LIBRARY_BYTES):
            raise ValueError("Unsafe library")
        return os.fdopen(fd, "rb")
    except Exception:
        os.close(fd)
        raise

def mapped_files(process, kernel, system=False):
    # Match a live executable mapping, never a directory listing. Workers may
    # keep the library mapped long after the original nvitop process exits.
    uid = user_id()
    if not uid:
        return
    if system:
        pattern = re.compile(r"/(?:usr/)?lib/(?:[^/]+/)*libnvidia-ml\.so\." + re.escape(kernel))
    else:
        pattern = re.compile(r"/tmp/nvitop-" + re.escape(kernel)
                             + r"\.[a-zA-Z0-9_-]+/lib/libnvidia-ml\.so\.1")
    with (process / "maps").open(errors="replace") as mappings:
        for line in mappings:
            if "/libnvidia-ml.so." not in line:
                continue
            fields = line.split(None, 5)
            if len(fields) != 6 or "x" not in fields[1]:
                continue
            path = fields[5].strip()
            if not pattern.fullmatch(path) or os.path.realpath(path) != path:
                continue
            try:
                if not system:
                    directory = Path(path).parents[1].stat()
                    if directory.st_uid != uid or directory.st_mode & 0o077:
                        continue
                    if Path(path).parent.stat().st_uid != uid:
                        continue
                with open_library(path, 0 if system else uid, 0o022 if system else 0o002) as f:
                    info = os.fstat(f.fileno())
                    device = tuple(int(v, 16) for v in fields[3].split(":"))
                    if (info.st_nlink == 1 and info.st_ino == int(fields[4])
                            and (os.major(info.st_dev), os.minor(info.st_dev)) == device):
                        yield f
            except (OSError, ValueError):
                continue

def active_nvitop_nvml(kernel):
    uid = user_id()
    if not uid:
        return None
    deadline = time.monotonic() + 1.5
    for proc in Path("/proc").iterdir():
        if time.monotonic() >= deadline:
            break
        if not proc.name.isdecimal():
            continue
        try:
            if proc.stat().st_uid != uid:
                continue
            for f in mapped_files(proc, kernel):
                result, _ = start_nvml(load("/proc/self/fd/" + str(f.fileno())), kernel)
                if result:
                    return result
        except (OSError, ValueError):
            continue
    return None

def publish_library(source, target):
    # The target is also a supported manual install location. Never replace
    # anything there, even if another Hub saved a copy during this sample.
    import tempfile
    before = os.fstat(source.fileno())
    fd, tmp = tempfile.mkstemp(dir=target.parent, prefix=".nvml-")
    try:
        with os.fdopen(fd, "wb") as out:
            remaining = before.st_size
            while remaining:
                block = source.read(min(262144, remaining))
                if not block:
                    return False
                out.write(block)
                remaining -= len(block)
        after = os.fstat(source.fileno())
        if before.st_size != after.st_size or before.st_ctime_ns != after.st_ctime_ns:
            return False
        os.link(tmp, target)
    finally:
        os.unlink(tmp)
    return True

def cache_verified(driver, fallback, gpus, count, mode):
    # The fresh process must itself have read every device through this exact
    # library. Normal polling only saves temporary recoveries unless opted in.
    temporary = fallback is not None and fallback.get("source") == "temporary"
    if (mode == "off" or (not temporary and (fallback or mode != "always")) or not user_id()
            or not count or len(gpus) != count or not driver or driver != kernel_version()
            or not all(g.get("uuid") and g.get("vram_total_mb", 0) > 0 for g in gpus)):
        return False
    try:
        target = private_path(driver)
        if target and os.path.lexists(target):
            return False
        for source in mapped_files(Path("/proc/self"), driver, system=not temporary):
            target = private_path(driver, create=True)
            if not target:
                return False
            return publish_library(source, target)
    except (OSError, ValueError):
        pass  # A read-only home or quota failure must never discard telemetry.
    return False

def matching_nvml(kernel):
    soname = "libnvidia-ml.so." + kernel
    result, _ = start_nvml(load(soname), kernel)
    if result:
        return result, "system"
    try:
        path = private_path(kernel)
        if path:
            with open_library(path, user_id(), 0o022) as f:
                result, _ = start_nvml(load("/proc/self/fd/" + str(f.fileno())), kernel)
                if result:
                    return result, "private"
    except (OSError, ValueError):
        pass
    try:
        result = active_nvitop_nvml(kernel)
        return (result, "temporary") if result else None
    except OSError:
        return None

def probe():
    primary = load("libnvidia-ml.so.1") or load("libnvidia-ml.so")
    kernel = kernel_version()
    version = loaded_version() if kernel else None
    fallback = dict(kind="matched_nvml", kernel_version=kernel, library_version=version, devices=[])
    # Avoid logging a kernel API mismatch on every poll when a compatible
    # copy is available. A filename difference alone never proves failure.
    prefer_matched = kernel and version and kernel != version
    if prefer_matched:
        match = matching_nvml(kernel)
        if match:
            result, fallback["source"] = match
            return result, fallback
    result, rc = start_nvml(primary)
    if result:
        return result, None
    if kernel and (rc == MISMATCH or primary is None) and not prefer_matched:
        match = matching_nvml(kernel)
        if match:
            result, fallback["source"] = match
            return result, fallback
    fallback["kind"] = "driver_mismatch" if rc == MISMATCH else "nvml_unavailable"
    fallback["devices"] = inventory()
    return None, fallback

class Mem(ctypes.Structure):
    _fields_ = [("total", ctypes.c_ulonglong), ("free", ctypes.c_ulonglong), ("used", ctypes.c_ulonglong)]

class Util(ctypes.Structure):
    _fields_ = [("gpu", ctypes.c_uint), ("memory", ctypes.c_uint)]

class ProcV3(ctypes.Structure):
    _fields_ = [("pid", ctypes.c_uint), ("usedGpuMemory", ctypes.c_ulonglong),
                ("gpuInstanceId", ctypes.c_uint), ("computeInstanceId", ctypes.c_uint)]

class ProcV1(ctypes.Structure):
    _fields_ = [("pid", ctypes.c_uint), ("usedGpuMemory", ctypes.c_ulonglong)]

def proc_name(pid):
    try:
        with open(f"/proc/{pid}/cmdline", "rb") as f:
            parts = [p.decode("utf-8", "replace") for p in f.read().split(b"\0") if p]
        if parts:
            cmd = " ".join(parts)
            return cmd[:120]
    except Exception:
        pass
    try:
        with open(f"/proc/{pid}/comm", "r") as f:
            return f.read().strip()
    except Exception:
        return f"pid-{pid}"

def proc_elapsed(pid):
    try:
        # The command in field 2 can include spaces and closing parentheses.
        with open(f"/proc/{pid}/stat", "rb") as f:
            start_ticks = int(f.read().rsplit(b")", 1)[1].split()[19])
        with open("/proc/uptime") as f:
            uptime = float(f.read().split()[0])
        return max(0, int(uptime - start_ticks / os.sysconf("SC_CLK_TCK")))
    except (OSError, IndexError, ValueError, ZeroDivisionError):
        return None

def proc_container(pid):
    try:
        with open(f"/proc/{pid}/cgroup", "r") as f:
            txt = f.read()
        for tok in ("docker-", "/docker/"):
            idx = txt.find(tok)
            if idx != -1:
                rest = txt[idx + len(tok):]
                cid = rest.split(".")[0].split("/")[0].strip()
                if len(cid) >= 12:
                    return cid[:12]
    except Exception:
        pass
    return None

def get_procs(lib, dev, fn_base, kind):
    out = []
    for suffix, cls in (("_v3", ProcV3), ("_v2", ProcV3), ("", ProcV1)):
        fn = getattr(lib, fn_base + suffix, None)
        if fn is None:
            continue
        cnt = ctypes.c_uint(64)
        arr = (cls * 64)()
        rc = fn(dev, ctypes.byref(cnt), arr)
        if rc == 7 and cnt.value > 0:  # INSUFFICIENT_SIZE
            n = min(cnt.value, 256)
            arr = (cls * n)()
            cnt = ctypes.c_uint(n)
            rc = fn(dev, ctypes.byref(cnt), arr)
        if rc == 0:
            for i in range(cnt.value):
                mem_b = arr[i].usedGpuMemory
                mb = 0.0 if mem_b == 0xFFFFFFFFFFFFFFFF else round(mem_b / 1048576.0, 1)
                pid = int(arr[i].pid)
                out.append({"pid": pid, "name": proc_name(pid), "container": proc_container(pid),
                            "kind": kind, "used_vram_mb": mb, "elapsed_s": proc_elapsed(pid)})
            return out
    return out

def decode_throttle(mask):
    bits = [(0x0000000000000004, "power_cap"), (0x0000000000000008, "hw_slowdown"),
            (0x0000000000000020, "sw_thermal"), (0x0000000000000040, "hw_thermal"),
            (0x0000000000000080, "hw_power_brake")]
    return [name for bit, name in bits if mask & bit]

class FieldData(ctypes.Union):
    _fields_ = [("double", ctypes.c_double), ("uint", ctypes.c_uint), ("ulong", ctypes.c_ulong),
                ("ull", ctypes.c_ulonglong), ("ll", ctypes.c_longlong)]

class FieldValue(ctypes.Structure):
    _fields_ = [("field", ctypes.c_uint), ("scope", ctypes.c_uint),
                ("timestamp", ctypes.c_longlong), ("latency", ctypes.c_longlong),
                ("kind", ctypes.c_int), ("status", ctypes.c_int), ("data", FieldData)]

def memory_temperature(lib, dev):
    get_fields = getattr(lib, "nvmlDeviceGetFieldValues", None)
    field = FieldValue(field=82)  # NVML_FI_DEV_MEMORY_TEMP
    if not get_fields or get_fields(dev, 1, ctypes.byref(field)) != 0 or field.status != 0:
        return None
    if 0 <= field.kind < len(FieldData._fields_):
        value = getattr(field.data, FieldData._fields_[field.kind][0])
        if 0 < value < 150:
            return float(value)
    return None

def device_metrics(lib, idx, drv):
    dev = ctypes.c_void_p()
    if lib.nvmlDeviceGetHandleByIndex_v2(idx, ctypes.byref(dev)) != 0:
        return None
    nbuf = ctypes.create_string_buffer(96)
    name = nbuf.value.decode("utf-8", "replace") if lib.nvmlDeviceGetName(dev, nbuf, 96) == 0 else f"GPU {idx}"
    ubuf = ctypes.create_string_buffer(96)
    uuid = ubuf.value.decode("utf-8", "replace") if lib.nvmlDeviceGetUUID(dev, ubuf, 96) == 0 else ""

    pci_buf = ctypes.create_string_buffer(128)
    pci_bus = pci_buf.raw[:16].split(b"\0", 1)[0].decode("utf-8", "replace") if lib.nvmlDeviceGetPciInfo_v3(dev, pci_buf) == 0 else None

    mem = Mem()
    v_used, v_tot = (round(mem.used / 1048576.0, 1), round(mem.total / 1048576.0, 1)) if lib.nvmlDeviceGetMemoryInfo(dev, ctypes.byref(mem)) == 0 else (0.0, 0.0)

    ut = Util()
    g_u, m_u = (float(ut.gpu), float(ut.memory)) if lib.nvmlDeviceGetUtilizationRates(dev, ctypes.byref(ut)) == 0 else (None, None)

    v1, v2 = ctypes.c_uint(0), ctypes.c_uint(0)
    enc = float(v1.value) if lib.nvmlDeviceGetEncoderUtilization(dev, ctypes.byref(v1), ctypes.byref(v2)) == 0 else None
    dec = float(v1.value) if lib.nvmlDeviceGetDecoderUtilization(dev, ctypes.byref(v1), ctypes.byref(v2)) == 0 else None
    temp = float(v1.value) if lib.nvmlDeviceGetTemperature(dev, 0, ctypes.byref(v1)) == 0 else None
    pwr = round(v1.value / 1000.0, 1) if lib.nvmlDeviceGetPowerUsage(dev, ctypes.byref(v1)) == 0 else None
    plim = round(v1.value / 1000.0, 1) if lib.nvmlDeviceGetEnforcedPowerLimit(dev, ctypes.byref(v1)) == 0 else None
    fan = int(v1.value) if lib.nvmlDeviceGetFanSpeed(dev, ctypes.byref(v1)) == 0 else None
    clk = int(v1.value) if lib.nvmlDeviceGetClockInfo(dev, 0, ctypes.byref(v1)) == 0 else None
    mclk = int(v1.value) if lib.nvmlDeviceGetClockInfo(dev, 2, ctypes.byref(v1)) == 0 else None
    maxclk = int(v1.value) if lib.nvmlDeviceGetMaxClockInfo(dev, 0, ctypes.byref(v1)) == 0 else None
    pgen = int(v1.value) if lib.nvmlDeviceGetCurrPcieLinkGeneration(dev, ctypes.byref(v1)) == 0 else None
    pwid = int(v1.value) if lib.nvmlDeviceGetCurrPcieLinkWidth(dev, ctypes.byref(v1)) == 0 else None

    ps = ctypes.c_int(0)
    pstate = f"P{ps.value}" if lib.nvmlDeviceGetPerformanceState(dev, ctypes.byref(ps)) == 0 and 0 <= ps.value <= 15 else None

    thr = ctypes.c_ulonglong(0)
    throttles = decode_throttle(thr.value) if lib.nvmlDeviceGetCurrentClocksThrottleReasons(dev, ctypes.byref(thr)) == 0 else []

    pmap = {}
    for p in get_procs(lib, dev, "nvmlDeviceGetComputeRunningProcesses", "compute"):
        pmap[p["pid"]] = p
    for p in get_procs(lib, dev, "nvmlDeviceGetGraphicsRunningProcesses", "graphics"):
        if p["pid"] in pmap:
            pmap[p["pid"]]["used_vram_mb"] = max(pmap[p["pid"]]["used_vram_mb"], p["used_vram_mb"])
        elif p["used_vram_mb"] > 0:
            pmap[p["pid"]] = p
    procs = sorted(pmap.values(), key=lambda x: -x["used_vram_mb"])

    return {
        "index": idx, "name": name, "uuid": uuid, "driver_version": drv,
        "pci_bus_id": pci_bus, "pcie_gen": pgen, "pcie_width": pwid,
        "util_pct": g_u, "mem_util_pct": m_u, "encoder_util_pct": enc, "decoder_util_pct": dec,
        "vram_used_mb": v_used, "vram_total_mb": v_tot, "temp_c": temp,
        "memory_temp_c": memory_temperature(lib, dev),
        "power_w": pwr, "power_limit_w": plim, "fan_pct": fan,
        "clock_mhz": clk, "max_clock_mhz": maxclk, "mem_clock_mhz": mclk,
        "pstate": pstate, "throttle_reasons": throttles, "processes": procs,
    }

if __name__ == "__main__":
    result, fallback = probe()
    gpus, count = [], 0
    if result:
        lib, count, driver = result
        try:
            for idx in range(count):
                gpu = device_metrics(lib, idx, driver)
                if gpu:
                    gpus.append(gpu)
        finally:
            lib.nvmlShutdown()
        mode = sys.argv[1] if len(sys.argv) > 1 else "auto"
        cache_verified(driver, fallback, gpus, count, mode)
    print(json.dumps(dict(gpus=gpus, fallback=fallback)))
    if len(gpus) < count:
        raise SystemExit(1)
