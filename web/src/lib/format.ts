export function fmtBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
  const exp = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const val = bytes / Math.pow(1024, exp);
  return `${val >= 100 ? val.toFixed(0) : val >= 10 ? val.toFixed(1) : val.toFixed(2)} ${units[exp]}`;
}

/** Auto-scaled throughput from MB/s into B/s, KB/s, MB/s, or GB/s with explicit unit. */
export function fmtSpeed(mbPerSec: number | null | undefined): string {
  const mb = mbPerSec ?? 0;
  if (!Number.isFinite(mb) || mb <= 0) return '0 B/s';
  const bytes = mb * 1_048_576;
  if (bytes < 1024) return `${Math.round(bytes)} B/s`;
  if (bytes < 1_048_576) {
    const kb = bytes / 1024;
    return `${kb >= 100 ? kb.toFixed(0) : kb.toFixed(1)} KB/s`;
  }
  if (mb < 1024) {
    return `${mb >= 100 ? mb.toFixed(0) : mb >= 10 ? mb.toFixed(1) : mb.toFixed(2)} MB/s`;
  }
  return `${(mb / 1024).toFixed(2)} GB/s`;
}

export function fmtBytesPerSec(bps: number | null | undefined): string {
  if (!bps || bps <= 0) return '—';
  return fmtSpeed(bps / 1_048_576);
}

export function fmtRate(mbps: number | null | undefined): string {
  const v = mbps ?? 0;
  if (v <= 0) return '0.0';
  if (v < 0.1) return v.toFixed(3);
  if (v < 10) return v.toFixed(2);
  return v.toFixed(1);
}

export function fmtVram(mb: number): string {
  if (mb >= 1024) return `${(mb / 1024).toFixed(1)} GB`;
  return `${Math.round(mb)} MB`;
}

export function fmtLinkSpeed(mbps: number | null | undefined): string {
  if (!mbps || mbps <= 0) return '—';
  if (mbps >= 1000) {
    const g = mbps / 1000;
    return Number.isInteger(g) ? `${g} Gbps` : `${g.toFixed(1)} Gbps`;
  }
  return `${mbps} Mbps`;
}

export function fmtElapsed(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) return '—';
  const days = Math.floor(seconds / 86400);
  const clock = [seconds / 3600 % 24, seconds / 60 % 60, seconds % 60]
    .map((part) => String(Math.floor(part)).padStart(2, '0'))
    .join(':');
  return days ? `${days}d ${clock}` : clock;
}

export function fmtUptime(seconds: number): string {
  if (!seconds || seconds < 0) return '—';
  const d = Math.floor(seconds / 86400);
  const h = Math.floor((seconds % 86400) / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  if (d > 0) return `${d}d ${h}h`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}

export function fmtIsoTime(iso: string | null | undefined): string {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

export function fmtElapsedSince(iso: string | null | undefined): string {
  if (!iso) return '—';
  const ms = Date.now() - new Date(iso).getTime();
  if (!Number.isFinite(ms) || ms < 0) return '—';
  return fmtUptime(Math.floor(ms / 1000));
}

export function fmtRelativeTime(tsSec: number): string {
  const diff = Math.max(0, Math.floor(Date.now() / 1000) - tsSec);
  if (diff < 60) return `${diff}s`;
  if (diff < 3600) return `${Math.floor(diff / 60)}m`;
  if (diff < 86400) return `${Math.floor(diff / 3600)}h`;
  return `${Math.floor(diff / 86400)}d`;
}

export function sevColor(pct: number): string {
  if (pct >= 88) return 'var(--crit)';
  if (pct >= 72) return 'var(--warn)';
  return 'var(--ok)';
}

/** Keep time axes on one line, including multi-day ranges and zoomed-in samples. */
export function timeTicks(values: number[]): string[] {
  const step = values.length > 1 ? values[1] - values[0] : 60;
  const pad = (n: number) => String(n).padStart(2, '0');
  return values.map((ts) => {
    const d = new Date(ts * 1000);
    const day = `${d.getMonth() + 1}/${d.getDate()}`;
    const time = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
    if (step >= 86400) return day;
    if (step >= 3600) return `${day} ${time}`;
    return step < 60 ? `${time}:${pad(d.getSeconds())}` : time;
  });
}

export function chartColor(styles: CSSStyleDeclaration, color: string): string {
  const token = /^var\((--[\w-]+)\)$/.exec(color)?.[1];
  return token ? styles.getPropertyValue(token).trim() : color;
}

/** Human-readable GPU workload label matching Rust `GpuProcess::service_label()`. */
export function gpuServiceLabel(p: {
  pid: number;
  name: string;
  container: string | null;
}): string {
  if (p.container && p.container.trim()) {
    return p.container.trim();
  }
  const firstTok = (p.name || '').trim().split(/\s+/)[0] || '';
  const base = firstTok.split(/[/\\]/).pop() || '';
  return `host:${base || `pid-${p.pid}`}`;
}
