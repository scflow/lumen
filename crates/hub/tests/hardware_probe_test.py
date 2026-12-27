"""Exercise the inventory used by SSH and the Linux collector without a driver."""
import importlib.util
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch


path = Path(__file__).resolve().parents[2] / "collector/src/hardware_linux.py"
spec = importlib.util.spec_from_file_location("hardware_linux", path)
hw = importlib.util.module_from_spec(spec)
spec.loader.exec_module(hw)


class Inventory(unittest.TestCase):
    def test_optional_tools_and_unreadable_groups(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(hw, "SYS", Path(tmp)), \
                patch.object(hw, "command", return_value=""):
            (hw.SYS / "class/net").mkdir(parents=True)
            display = hw.SYS / "bus/pci/devices/slot-a"
            display.mkdir(parents=True)
            for name, value in {"class": "0x030000", "vendor": "0x1002",
                                "device": "0x1234", "vbios_version": "v1"}.items():
                (display / name).write_text(value)
            groups = hw.scan()["groups"]
            self.assertEqual(groups["network"], [])
            self.assertNotIn("disk", groups)
            self.assertEqual(groups["gpu"][0]["fields"]["vendor"], "AMD")
            self.assertEqual(groups["gpu"][0]["fields"]["vbios"], "v1")
            self.assertEqual(groups["gpu"][0]["fields"]["driver"], "unbound")
            # A disappearing PCI node mid-read invalidates the enumeration.
            (display / "class").unlink()
            groups = hw.scan()["groups"]
            self.assertNotIn("gpu", groups)
            self.assertNotIn("controller", groups)

    def test_versioned_library_requires_a_real_version(self):
        cache = "libnvidia-ml.so.1 (libc6,x86-64) => /lib/libnvidia-ml.so.1"
        with patch.object(hw, "command", return_value=cache), \
                patch.object(os.path, "isfile", return_value=True), \
                patch.object(os.path, "realpath") as resolve:
            resolve.return_value = "/lib/libnvidia-ml.so.1"
            self.assertNotIn("default_nvml", hw.system(0))
            resolve.return_value = "/lib/libnvidia-ml.so.595.91.07"
            self.assertEqual(hw.system(0)["default_nvml"], "595.91.07")


if __name__ == "__main__":
    unittest.main()
