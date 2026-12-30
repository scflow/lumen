"""Exercise the embedded probes without a GPU, driver or SSH connection."""
import importlib.util
import io
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch


def script(name):
    path = Path(__file__).resolve().parents[1] / "src" / (name + ".py")
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


gpu = script("gpu_probe")
cuda_memory = script("cuda_memory")


def nvml(driver, rc=0):
    lib = Mock()
    lib.nvmlInit_v2.return_value = rc
    lib.nvmlDeviceGetCount_v2.side_effect = lambda n: setattr(n._obj, "value", 4) or 0
    lib.nvmlSystemGetDriverVersion.side_effect = lambda buf, _: setattr(buf, "value", driver) or 0
    return lib


class GpuProbeTest(unittest.TestCase):
    def test_memory_temperature_checks_field_status_and_type(self):
        lib = Mock()
        def read(_, count, ptr):
            self.assertEqual((count, ptr._obj.field), (1, 82))
            ptr._obj.data.uint = 65
            ptr._obj.kind = 1
            ptr._obj.status = status
            return 0
        lib.nvmlDeviceGetFieldValues.side_effect = read
        status = 3
        self.assertIsNone(gpu.memory_temperature(lib, None))
        status = 0
        self.assertEqual(gpu.memory_temperature(lib, None), 65)
        self.assertIsNone(gpu.memory_temperature(object(), None))

    def test_compatible_library_prevents_repeated_init_errors_and_recovers(self):
        bad = nvml(b"595.112.07", gpu.MISMATCH)
        old = nvml(b"595.91.07")
        with patch.object(gpu, "kernel_version", return_value="595.91.07"), \
                patch.object(gpu.os, "geteuid", return_value=0, create=True), \
                patch.object(gpu, "loaded_version", side_effect=["595.112.07", "595.91.07"]), \
                patch.object(gpu, "load", side_effect=[bad, old, old]) as load:
            result, status = gpu.probe()
            self.assertEqual(result, (old, 4, "595.91.07"))
            self.assertEqual(status["kind"], "matched_nvml")
            self.assertEqual(load.call_args.args, ("libnvidia-ml.so.595.91.07",))
            bad.nvmlInit_v2.assert_not_called()
            self.assertIsNone(gpu.probe()[1])

    def test_mismatch_uses_only_observed_inventory(self):
        with tempfile.TemporaryDirectory() as tmp:
            card = Path(tmp) / "pci-slot"
            card.mkdir()
            (card / "information").write_text(
                "Model: NVIDIA A800\nGPU UUID: GPU-A\nDevice Minor: 3\nOther: PRIVATE\n"
            )
            with patch.object(gpu, "Path", return_value=Path(tmp)), \
                    patch.object(gpu, "load", return_value=nvml(b"595.112.07", gpu.MISMATCH)), \
                    patch.object(gpu, "kernel_version", return_value="595.91.07"), \
                    patch.object(gpu, "loaded_version", return_value=None), \
                    patch.object(gpu, "matching_nvml", return_value=None):
                result, status = gpu.probe()
                self.assertIsNone(result)
                self.assertEqual(status["kind"], "driver_mismatch")
                self.assertEqual(status["devices"], [
                    dict(name="NVIDIA A800", pci_bus_id=card.name, uuid="GPU-A", minor=3)
                ])

    def test_wrong_library_is_rejected_and_other_errors_stay_generic(self):
        wrong = nvml(b"595.112.07")
        self.assertIsNone(gpu.start_nvml(wrong, "595.91.07")[0])
        wrong.nvmlShutdown.assert_called_once()
        with patch.object(gpu, "kernel_version", return_value="595.91.07"), \
                patch.object(gpu, "loaded_version", return_value=None), \
                patch.object(gpu, "load", return_value=nvml(b"", 4)), \
                patch.object(gpu, "matching_nvml") as match, \
                patch.object(gpu, "inventory", return_value=[]):
            self.assertEqual(gpu.probe()[1]["kind"], "nvml_unavailable")
            match.assert_not_called()

    def test_privileged_probe_never_uses_a_user_process(self):
        with patch.object(gpu.os, "geteuid", return_value=0, create=True), \
                patch.object(gpu, "Path") as path:
            self.assertIsNone(gpu.active_nvitop_nvml("595.91.07"))
            path.assert_not_called()

    def test_workers_can_keep_a_private_mapping_alive_but_not_bypass_inode_checks(self):
        proc = Mock(name="proc")
        proc.name = "42"
        proc.stat.return_value.st_uid = 1000
        mapping = "100-200 r-xp 0 08:01 23 /tmp/nvitop-595.91.07.xyz/lib/libnvidia-ml.so.1\n"
        comm, maps = Mock(), Mock()
        comm.read_bytes.return_value = b"pt_data_worker\n"
        maps.open.side_effect = lambda **_: io.StringIO(mapping)
        proc.__truediv__ = Mock(side_effect=lambda name: comm if name == "comm" else maps)
        with patch.object(gpu, "Path") as path, \
                patch.object(gpu, "load", return_value=nvml(b"595.91.07")) as load, \
                patch.object(gpu.os, "geteuid", return_value=1000, create=True), \
                patch.object(gpu.os, "getuid", return_value=1000, create=True), \
                patch.object(gpu.os.path, "realpath", side_effect=lambda p: p), \
                patch.object(gpu.os, "major", return_value=8, create=True), \
                patch.object(gpu.os, "minor", return_value=1, create=True), \
                patch.object(gpu, "open_library") as opened, patch.object(gpu.os, "fstat") as stat:
            path.return_value.iterdir.return_value = [proc]
            folder = path.return_value.parents[1].stat.return_value
            path.return_value.parent.stat.return_value.st_uid = 1000
            folder.st_uid, folder.st_mode = 1000, 0o755
            self.assertIsNone(gpu.active_nvitop_nvml("595.91.07"))
            opened.assert_not_called()
            folder.st_mode = 0o700
            stat.return_value = Mock(st_mode=0o100644, st_uid=1000, st_nlink=1, st_ino=24)
            self.assertIsNone(gpu.active_nvitop_nvml("595.91.07"))
            stat.assert_called_once()
            load.assert_not_called()
            stat.return_value.st_ino = 23
            self.assertEqual(gpu.active_nvitop_nvml("595.91.07")[1], 4)
            load.assert_called_once()
            proc.stat.return_value.st_uid = 1001
            self.assertIsNone(gpu.active_nvitop_nvml("595.91.07"))
            load.assert_called_once()

    def test_cache_is_saved_once_then_no_process_is_needed(self):
        driver = "595.91.07"
        readings = [{"uuid": "GPU-A", "vram_total_mb": 81920}]
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(gpu, "user_id", return_value=1000), \
                patch.object(gpu, "kernel_version", return_value=driver), \
                patch.object(gpu, "private_path") as location, \
                patch.object(gpu, "mapped_files") as maps:
            target = Path(tmp) / ("libnvidia-ml.so." + driver)
            location.return_value = target
            original = Path(tmp) / "libnvidia-ml.so.1"
            original.write_bytes(b"driver-library")
            with original.open("rb") as f:
                maps.return_value = [f]
                self.assertTrue(gpu.cache_verified(driver, {"source":"temporary"}, readings, 1, "auto"))
            original.unlink()
            self.assertEqual(target.read_bytes(), b"driver-library")
            self.assertFalse(gpu.cache_verified(driver, None, readings, 1, "always"))
            maps.assert_called_once()
            with patch.object(gpu, "open_library", side_effect=lambda path, *_: path.open("rb")), \
                    patch.object(gpu, "load", side_effect=[None, nvml(driver.encode())]), \
                    patch.object(gpu, "active_nvitop_nvml") as scan:
                result, source = gpu.matching_nvml(driver)
                self.assertEqual(source, "private")
                self.assertEqual(result[1:], (4, driver))
                scan.assert_not_called()

    def test_existing_manual_library_is_never_replaced_even_during_publication(self):
        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp) / "manual"
            target.write_bytes(b"manual")
            source = Path(tmp) / "candidate"
            source.write_bytes(b"new")
            with source.open("rb") as f, self.assertRaises(FileExistsError):
                gpu.publish_library(f, target)
            self.assertEqual(target.read_bytes(), b"manual")
            self.assertEqual(set(Path(tmp).iterdir()), {target, source})

    def test_cache_requires_verified_complete_sample_and_writable_home(self):
        driver = "595.91.07"
        readings = [{"uuid":"GPU-A", "vram_total_mb":81920}]
        temporary = {"source":"temporary"}
        with patch.object(gpu, "user_id", return_value=1000), \
                patch.object(gpu, "kernel_version", return_value=driver), \
                patch.object(gpu, "private_path", side_effect=PermissionError()) as location:
            for version, source, data, count, mode in [
                    (driver, temporary, readings, 1, "off"),
                    (driver, None, readings, 1, "auto"),
                    (driver, temporary, readings, 2, "auto"),
                    ("555.1", temporary, readings, 1, "auto"),
                    (driver, temporary, [{"uuid": "GPU-A"}], 1, "auto"),
                    (driver, {"source":"private"}, readings, 1, "always")]:
                self.assertFalse(gpu.cache_verified(version, source, data, count, mode))
            location.assert_not_called()
            self.assertFalse(gpu.cache_verified(driver, temporary, readings, 1, "auto"))
            location.assert_called_once()

    def test_no_default_library_still_uses_a_matching_copy(self):
        driver = "595.91.07"
        with patch.object(gpu, "load", return_value=None), \
                patch.object(gpu, "kernel_version", return_value=driver), \
                patch.object(gpu, "loaded_version", return_value=None), \
                patch.object(gpu, "matching_nvml", return_value=((Mock(), 4, driver), "private")):
            result, status = gpu.probe()
            self.assertEqual(result[1:], (4, driver))
            self.assertEqual(status["source"], "private")

    def test_healthy_cache_requires_opt_in_and_uses_own_system_mapping(self):
        driver = "595.91.07"
        readings = [{"uuid": "GPU-A", "vram_total_mb": 81920}]
        with patch.object(gpu, "user_id", return_value=1000), \
                patch.object(gpu, "kernel_version", return_value=driver), \
                patch.object(gpu, "private_path", side_effect=[None, Path("target")]), \
                patch.object(gpu, "mapped_files", return_value=["source"]) as maps, \
                patch.object(gpu, "publish_library", return_value=True) as publish:
            self.assertFalse(gpu.cache_verified(driver, None, readings, 1, "auto"))
            maps.assert_not_called()
            self.assertTrue(gpu.cache_verified(driver, None, readings, 1, "always"))
            maps.assert_called_once_with(Path("/proc/self"), driver, system=True)
            publish.assert_called_once_with("source", Path("target"))

    def test_private_cache_rejects_foreign_or_writable_library_before_loading(self):
        with patch.object(gpu.os, "O_NOFOLLOW", 0, create=True), \
                patch.object(gpu.os, "O_NONBLOCK", 0, create=True), \
                patch.object(gpu.os, "open", return_value=42), \
                patch.object(gpu.os, "close") as close, \
                patch.object(gpu.os, "fstat") as fstat:
            for owner, mode in [(1001, 0o100600), (1000, 0o100664), (1000, 0o040700)]:
                fstat.return_value = Mock(st_uid=owner, st_mode=mode, st_size=2621336)
                with self.assertRaises(ValueError):
                    gpu.open_library("candidate", 1000, 0o022)
            self.assertEqual(close.call_count, 3)

    def test_cuda_memory_is_keyed_by_uuid_and_released_on_failure(self):
        cuda = Mock()
        cuda.cuInit.return_value = 0
        cuda.cuDeviceGetCount.side_effect = lambda n: setattr(n._obj, "value", 2) or 0
        cuda.cuDeviceGet.side_effect = lambda dev, i: setattr(dev._obj, "value", i) or 0
        cuda.cuDeviceGetUuid_v2.side_effect = lambda buf, dev: setattr(buf, "raw", bytes([dev.value + 1]) * 16) or 0
        cuda.cuDevicePrimaryCtxRetain.return_value = 0
        cuda.cuCtxSetCurrent.return_value = 0
        def memory(free, total):
            free._obj.value, total._obj.value = 4096, 8192
            return 1 if cuda.cuMemGetInfo_v2.call_count == 1 else 0

        cuda.cuMemGetInfo_v2.side_effect = memory
        samples = cuda_memory.sample(cuda)
        self.assertEqual(samples, {
            "GPU-02020202-0202-0202-0202-020202020202": dict(free_bytes=4096, total_bytes=8192)
        })
        self.assertEqual(cuda.cuDevicePrimaryCtxRelease_v2.call_count, 2)


if __name__ == "__main__":
    unittest.main()
