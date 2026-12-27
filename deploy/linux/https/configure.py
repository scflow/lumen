"""Pin the private listeners at install time and renew certificates on the box."""
import ipaddress
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

ROOT = Path("/etc/lumen/https")
RENEW_SECONDS = 14 * 86400


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def update(name, data):
    target = ROOT / name
    if target.exists() and target.read_bytes() == data:
        return False
    tmp = ROOT / (name + ".new")
    tmp.write_bytes(data)
    tmp.replace(target)
    return True


def current_addresses():
    wifi = json.loads(output("ip", "-j", "-4", "addr", "show", "dev", "wlan0"))[0]
    addr = next(a for a in wifi["addr_info"] if a["scope"] == "global")
    lan = ipaddress.IPv4Interface((addr["local"], addr["prefixlen"]))
    if not any(lan.network.subnet_of(ipaddress.ip_network(net)) for net in
               ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")):
        raise ValueError("WiFi must be on a private IPv4 subnet")
    tail = ipaddress.IPv4Address(output("tailscale", "ip", "-4"))
    domain = json.loads(output("tailscale", "status", "--json"))["Self"]["DNSName"].rstrip(".")
    if tail not in ipaddress.ip_network("100.64.0.0/10") or not re.fullmatch(
        r"[a-z0-9-]+\.[a-z0-9-]+\.ts\.net", domain
    ):
        raise ValueError("Unexpected Tailscale address or DNS name")
    return dict(wifi=str(lan.ip), subnet=str(lan.network), tailnet=str(tail), domain=domain)


def valid(stem, *checks):
    if not Path(stem + ".key").is_file() or not Path(stem + ".crt").is_file():
        return False
    base = ["openssl", "x509", "-in", stem + ".crt", "-noout"]
    if subprocess.run(base + ["-checkend", str(RENEW_SECONDS)], stdout=subprocess.DEVNULL).returncode:
        return False
    return all("does match" in output(*base, option, value) for option, value in checks)


def configure(cfg, tmp):
    wifi, tail, domain = cfg["wifi"], cfg["tailnet"], cfg["domain"]
    short = domain.split(".")[0]
    changed = False
    if not valid("ip", ("-checkip", wifi), ("-checkip", tail), ("-checkhost", short)):
        subprocess.run([
            "openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
            "-noenc", "-days", "365", "-subj", "/CN=Lumen private dashboard",
            "-addext", "basicConstraints=critical,CA:FALSE", "-addext", "extendedKeyUsage=serverAuth",
            "-addext", f"subjectAltName=IP:{wifi},IP:{tail},DNS:{short}",
            "-keyout", tmp / "ip.key", "-out", tmp / "ip.crt",
        ], check=True)
        for name in ("ip.key", "ip.crt"):
            changed |= update(name, (tmp / name).read_bytes())
    if not valid("tailnet", ("-checkhost", domain)):
        subprocess.run([
            "tailscale", "cert", "--min-validity=336h", f"--cert-file={tmp}/tailnet.crt",
            f"--key-file={tmp}/tailnet.key", domain,
        ], check=True, timeout=210)
        for name in ("tailnet.key", "tailnet.crt"):
            changed |= update(name, (tmp / name).read_bytes())
    for kind, network, redirect in (("wifi", cfg["subnet"], wifi), ("tailnet", "100.64.0.0/10", domain)):
        text = Path("nginx.conf").read_text()
        for token, value in dict(ADDRESS=cfg[kind], NETWORK=network, REDIRECT=redirect,
                                 DOMAIN=domain, SHORT=short).items():
            text = text.replace("@" + token + "@", value)
        changed |= update(kind + ".conf", text.encode())
    if changed:
        # systemd loads a private copy of each credential when an instance starts.
        subprocess.run(["systemctl", "try-restart", "lumen-https@wifi", "lumen-https@tailnet"], check=True)


if __name__ == "__main__":
    os.umask(0o077)
    os.chdir(ROOT)
    if sys.argv[1:] == ["--initialize"]:
        config = current_addresses()
        print(config)
        update("addresses.json", json.dumps(config).encode())
    else:
        config = json.loads(Path("addresses.json").read_text())
    with tempfile.TemporaryDirectory() as work:
        configure(config, Path(work))
