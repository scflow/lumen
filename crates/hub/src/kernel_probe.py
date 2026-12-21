# Read-only SSH probe. Only timestamps and allowlisted codes leave the host.
import json
import re
import subprocess
import time

patterns = [
    ("nvme", r"\bnvme\S*[: ].*(?:timed?\s*out|reset(?:ting)? controller|controller is down|device not ready|removing after probe failure)"),
    ("io", r"(?:buffer |blk_update_request: )?I/O error,? dev\b|critical medium error"),
    ("fs", r"EXT4-fs (?:error|warning.*aborted)|XFS .*?(?:corruption|shutting down)|BTRFS.*error|remounting filesystem read-only|aborting journal"),
    ("oom", r"out of memory: killed process|oom-kill:|oom_kill_process|oom killer killed"),
    ("xid", r"\bNVRM: Xid\b"),
    ("pcie", r"(?:AER:|PCIe Bus Error:).*?(?:uncorrected|uncorrectable|severity=fatal)"),
    ("lockup", r"soft lockup|hard lockup|blocked for more than \d+ seconds|kernel panic|BUG: unable to handle"),
    ("ecc", r"EDAC.*(?:uncorrected|uncorrectable|\d+ UE\b)|Hardware Error.*(?:uncorrected|fatal)"),
]


def main():
    now = int(time.time() * 1000000)
    proc = subprocess.run(
        ["journalctl", "-n", "256", "--no-pager", "-o", "json", "_TRANSPORT=kernel"],
        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=1.5, check=True,
    )
    stamps = []
    events = []
    for line in proc.stdout.splitlines():
        row = json.loads(line)
        stamp = int(row["__REALTIME_TIMESTAMP"])
        stamps.append(stamp)
        message = row.get("MESSAGE")
        if not isinstance(message, str) or not now - 900000000 <= stamp <= now:
            continue
        for code, pattern in patterns:
            if re.search(pattern, message, re.I):
                events.append([stamp, code])
                break
    if not stamps:
        raise RuntimeError("No readable kernel records")
    print(json.dumps(dict(now=now, oldest=min(stamps), full=len(stamps)==256, events=events)))


if __name__ == "__main__":
    main()
