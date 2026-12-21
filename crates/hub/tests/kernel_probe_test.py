"""Feed the read-only SSH probe a synthetic journal. No system journal is read."""

import io
import json
import runpy
import subprocess
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import patch


PROBE = Path(__file__).resolve().parents[1] / "src" / "kernel_probe.py"


class KernelProbeTest(unittest.TestCase):
    def probe(self, records):
        raw = b"\n".join(
            json.dumps({"__REALTIME_TIMESTAMP": str(stamp), "MESSAGE": msg}).encode()
            for stamp, msg in records
        )
        out = io.StringIO()
        with patch("subprocess.run") as run, patch("time.time", return_value=2000), redirect_stdout(out):
            run.return_value = subprocess.CompletedProcess([], 0, stdout=raw)
            runpy.run_path(str(PROBE), run_name="__main__")
            self.assertEqual(run.call_count, 1)
            argv = run.call_args.args[0]
            self.assertEqual(argv[0], "journalctl")
            self.assertIn("_TRANSPORT=kernel", argv)
            self.assertEqual(argv[argv.index("-n") + 1], "256")
        self.assertNotIn("PRIVATE", out.getvalue())
        return json.loads(out.getvalue())

    def test_sends_only_recognized_codes_and_recent_times(self):
        messages = [
            ("nvme", "nvme nvme0: I/O 716 QID 7 timeout, aborting"),
            ("io", "blk_update_request: I/O error, dev nvme0n1, sector 12345"),
            ("fs", "EXT4-fs error (device dm-0): Aborting journal"),
            ("oom", "Out of memory: Killed process 1000"),
            ("xid", "NVRM: Xid (PCI:0000:02:00): 79, GPU has fallen off the bus"),
            ("pcie", "PCIe Bus Error: severity=Uncorrected (Fatal)"),
            ("lockup", "watchdog: BUG: soft lockup - CPU#3 stuck"),
            ("ecc", "EDAC MC0: 1 UE memory read error"),
        ]
        rows = [(1_900_000_000 + i, msg + " PRIVATE") for i, (_, msg) in enumerate(messages)]
        result = self.probe(rows + [
            (1, "kernel panic PRIVATE"),
            (2_000_000_001, "NVRM: Xid PRIVATE"),
            (1_900_000_008, "PCIe Bus Error: severity=Corrected PRIVATE"),
            (1_900_000_009, "nvme nvme0: 16/0/0 default/read/poll queues"),
            (1_900_000_010, [65, 66]),
        ])
        self.assertEqual(result["events"], [[stamp, code] for (stamp, _), (code, _) in zip(rows, messages)])
        self.assertEqual(set(result), {"now", "oldest", "full", "events"})

    def test_empty_journal_is_not_healthy(self):
        with self.assertRaises(RuntimeError):
            self.probe([])


if __name__ == "__main__":
    unittest.main()
