import { isTauri } from '@tauri-apps/api/core';
import { refreshSession, session } from './session.svelte';
import { version } from '../../package.json';
import { gpuServiceLabel } from './format';
import type {
  AiServerConfig,
  AlertEvent,
  AlertRule,
  ContainerItem,
  HistoryResponse,
  HostRecord,
  HostSnapshot,
  HostSummary,
  TabId,
  ThemeMode,
  TimeRange,
} from './types';

const VALID_TABS: TabId[] = [
  'overview',
  'compute',
  'storage',
  'diskio',
  'network',
  'gpu',
  'temperature',
  'hardware',
  'containers',
  'hosts',
  'settings',
];
export const ZOOM_STEPS = [0.5, 0.65, 0.75, 0.85, 0.9, 1.0, 1.1, 1.2, 1.3, 1.4, 1.5, 1.75, 2.0];
const VALID_RANGES: TimeRange[] = ['15m', '1h', '6h', '24h', '7d'];
export type SettingsSection = 'general' | 'rules' | 'notifications' | 'items' | 'channels' | 'deliveries';
type Location = {
  tab: TabId;
  section: SettingsSection;
  alerts: 'fleet' | 'events';
  profile: string;
  host: string;
};

class LumenStore {
  tab = $state<TabId>('overview');
  hostId = $state<string>('local');
  range = $state<TimeRange>('1h');
  themeMode = $state<ThemeMode>('system');
  theme = $state<'light' | 'dark'>('light');
  connected = $state<boolean>(false);
  version = $state<string>(version);

  fleet = $state<HostSummary[]>([]);
  hostRecords = $state<HostRecord[]>([]);
  sshAutoSync = $state(false);
  syncedIds = $state<string[]>([]);
  snapshots = $state<Record<string, HostSnapshot>>({});
  history = $state<HistoryResponse | null>(null);
  historyLoading = $state<boolean>(false);

  aiConfigs = $state<AiServerConfig[]>([]);
  alertRules = $state<AlertRule[]>([]);
  monitorHost = $state('*');
  monitorProfiles = $state<{ host_id:string; section:'rules'|'notifications'; custom:boolean }[]>([]);
  monitorOwner(section:'rules'|'notifications', id=this.monitorHost) {
    return this.monitorProfiles.some(p=>p.host_id===id && p.section===section && p.custom) ? id : '*';
  }
  setMonitorHost(id:string) {
    if(id!==this.monitorHost) this.visit({...this.location(),profile:id});
  }
  private updateFleet(hosts:HostSummary[]) {
    this.fleet=hosts;
    if(this.monitorHost!=='*' && !hosts.some(h=>h.id===this.monitorHost)) {
      this.monitorHost='*';
      this.syncUrl();
    }
  }
  alertEvents = $state<AlertEvent[]>([]);
  journalStatus = $state<Record<string,{status:'ok'|'unavailable'|'gap';checked:number}>>({});
  activeAlerts = $state<AlertEvent[]>([]);
  hasCriticalAlerts = $derived(this.activeAlerts.some(event => event.severity === 'crit'));
  alertSection = $state<'fleet' | 'events'>('fleet');
  settingsSection = $state<SettingsSection>('general');
  private past = $state.raw<Location[]>([]);
  private future = $state.raw<Location[]>([]);
  canBack = $derived(this.past.length>0);
  canForward = $derived(this.future.length>0);
  fromSettings = $derived(this.past.at(-1)?.tab==='settings');
  alertError = $state(false);
  private alertsRequest = 0;

  commandOpen = $state<boolean>(false);
  addHostOpen = $state<boolean>(false);
  addHostOrigin: DOMRect | undefined;
  addHostTab = $state<'config' | 'ssh' | 'agent'>('config');
  logContainer = $state<ContainerItem | null>(null);

  desktopZoomSupported = $state<boolean>(false);
  zoom = $state<number>(1.0);
  zoomToastVisible = $state<boolean>(false);

  openAddHost(tab: 'config' | 'ssh' | 'agent' = 'config', trigger?: HTMLElement) {
    this.addHostOrigin = trigger?.getBoundingClientRect();
    this.addHostTab = tab;
    this.addHostOpen = true;
  }

  private es: EventSource | null = null;
  private histAbort: AbortController | null = null;
  private reconnectTimer: number | null = null;
  private histTimer: number | null = null;
  private zoomToastTimer: number | null = null;
  private savedTheme = false;
  private colorScheme = window.matchMedia('(prefers-color-scheme: dark)');
  private onSchemeChange = () => this.applyTheme();
  private pendingWindowTheme: Promise<void> | null = null;

  snapshot = $derived<HostSnapshot | null>(this.snapshots[this.hostId] ?? null);
  currentHostSummary = $derived<HostSummary | null>(
    this.fleet.find((h) => h.id === this.hostId) ?? null,
  );

  constructor() {
    this.hydrateFromUrlAndStorage();
    if(this.tab==='settings'){
      const current=this.location();
      this.past=[{...current,tab:'overview'}];
      if(current.section!=='general') this.past.push({...current,section:'general'});
      if(['channels','items','deliveries'].includes(current.section)) this.past.push({...current,section:'notifications'});
    }
  }

  private hydrateFromUrlAndStorage() {
    if (typeof window === 'undefined') return;
    const params = new URLSearchParams(window.location.search);
    const t = params.get('tab');
    if (t === 'system') this.tab = 'compute';
    else if (t && VALID_TABS.includes(t as TabId)) this.tab = t as TabId;
    const section = params.get('section');
    if (this.tab === 'hosts' && section === 'events') this.alertSection = section;
    if ((this.tab === 'hosts' || this.tab === 'settings') &&
        (section === 'rules' || section === 'notifications' || section === 'items' ||
          section === 'channels' || section === 'deliveries')) {
      this.settingsSection = section;
      // Keep links to the previous Hosts & Alerts configuration tabs usable.
      if (this.tab === 'hosts') {
        this.tab = 'settings';
        const url = new URL(window.location.href);
        url.searchParams.set('tab', 'settings');
        window.history.replaceState({}, '', url);
      }
    }
    const h = params.get('host');
    if (h) this.hostId = h;
    this.monitorHost = params.get('profile') || '*';
    const r = params.get('range') as TimeRange | null;
    if (r && VALID_RANGES.includes(r)) this.range = r;

    try {
      const savedTheme = localStorage.getItem('lumen_theme') as ThemeMode | null;
      if (savedTheme === 'system' || savedTheme === 'light' || savedTheme === 'dark') {
        this.themeMode = savedTheme;
        this.savedTheme = true;
      }
    } catch {}
    this.applyTheme();
  }

  private syncUrl() {
    if (typeof window === 'undefined') return;
    const url = new URL(window.location.href);
    url.searchParams.set('tab', this.tab);
    if (this.tab === 'hosts') url.searchParams.set('section', this.alertSection);
    else if (this.tab === 'settings') url.searchParams.set('section', this.settingsSection);
    else url.searchParams.delete('section');
    url.searchParams.set('host', this.hostId);
    if(this.tab==='settings' && this.settingsSection!=='general' && this.monitorHost!=='*') url.searchParams.set('profile',this.monitorHost);
    else url.searchParams.delete('profile');
    url.searchParams.set('range', this.range);
    window.history.replaceState({}, '', url);
  }

  applyTheme() {
    this.theme = this.themeMode === 'system'
      ? (this.colorScheme.matches ? 'dark' : 'light')
      : this.themeMode;
    if (typeof document !== 'undefined') {
      document.documentElement.setAttribute('data-theme', this.theme);
    }
  }

  toggleTheme() {
    this.setTheme(this.theme === 'dark' ? 'light' : 'dark');
  }

  setTheme(theme: ThemeMode) {
    this.themeMode = theme;
    this.savedTheme = true;
    try {
      localStorage.setItem('lumen_theme', theme);
    } catch {}
    this.applyTheme();
    this.syncWindowTheme();
  }

  private syncWindowTheme() {
    if (!this.desktopZoomSupported || this.pendingWindowTheme) return;
    const theme = this.themeMode;
    this.pendingWindowTheme = fetch('/api/v1/desktop/theme', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ theme }),
    }).then(() => {}).catch(() => {}).finally(() => {
      this.pendingWindowTheme = null;
      if (this.themeMode !== theme) this.syncWindowTheme();
    });
  }

  private location():Location {
    return {tab:this.tab,section:this.settingsSection,alerts:this.alertSection,profile:this.monitorHost,host:this.hostId};
  }

  showAlerts(alerts: typeof this.alertSection) {
    this.visit({...this.location(),tab:'hosts',alerts});
  }

  showSettings(section: SettingsSection = 'general',profile=this.tab==='settings'?this.monitorHost:'*') {
    this.visit({...this.location(),tab:'settings',section,profile});
  }

  setTab(tab: TabId) {
    this.visit({...this.location(),tab});
  }

  back(){
    const last=this.past.at(-1);
    if(!last)return;
    this.future=[...this.future,this.location()];
    this.past=this.past.slice(0,-1);
    this.restore(last);
  }

  forward(){
    const next=this.future.at(-1);
    if(!next)return;
    this.past=[...this.past,this.location()];
    this.future=this.future.slice(0,-1);
    this.restore(next);
  }

  leaveSettings(){
    const previous=[...this.past].reverse().find(v=>v.tab!=='settings');
    this.visit(previous??{...this.location(),tab:'overview'});
  }

  private visit(next:Location){
    const current=this.location();
    if(current.tab===next.tab && current.section===next.section && current.alerts===next.alerts &&
        current.profile===next.profile && current.host===next.host) return;
    this.past=[...this.past.slice(-63),current];
    this.future=[];
    this.restore(next);
  }

  private restore(next:Location) {
    const {tab,section,alerts,profile,host}=next;
    const exists=(id:string)=>!this.fleet.length||this.fleet.some(h=>h.id===id);
    if(tab==='settings'||this.tab==='settings')document.querySelector('.workspace-main')?.scrollTo(0,0);
    this.settingsSection=section;
    this.alertSection=alerts;
    this.monitorHost=profile==='*'||exists(profile)?profile:'*';
    this.tab = tab;
    if(host!==this.hostId && exists(host))this.setHost(host);
    this.syncUrl();
    if (tab === 'settings') {
      this.fetchAlerts();
    } else if (tab === 'hosts') {
      this.fetchAlerts();
      this.fetchHostRecords();
    } else if (tab === 'gpu') {
      this.fetchAiConfigs();
    }
    if (tab !== 'temperature' && !this.history && !this.historyLoading) this.fetchHistory();
  }

  setHost(id: string) {
    if (this.hostId === id) return;
    this.hostId = id;
    this.history = null;
    this.syncUrl();
    this.fetchSnapshot(id);
    this.fetchHistory();
  }

  setRange(r: TimeRange) {
    if (this.range === r) return;
    this.range = r;
    this.syncUrl();
    this.fetchHistory();
  }

  start() {
    this.colorScheme.addEventListener('change', this.onSchemeChange);
    this.applyTheme();
    this.fetchDesktopZoom();
    this.fetchFleet();
    this.fetchHostRecords();
    this.fetchSnapshot(this.hostId);
    this.fetchHistory();
    this.fetchAiConfigs();
    this.fetchAlerts();
    this.connectStream();

    // Periodic history refresh only when tab is visible
    this.histTimer = window.setInterval(() => {
      if (document.visibilityState === 'visible') {
        this.fetchHistory(true);
      }
    }, 20_000);
  }

  stop() {
    this.colorScheme.removeEventListener('change', this.onSchemeChange);
    this.es?.close();
    this.es = null;
    this.histAbort?.abort();
    if (this.reconnectTimer) clearTimeout(this.reconnectTimer);
    if (this.histTimer) clearInterval(this.histTimer);
    if (this.zoomToastTimer) clearTimeout(this.zoomToastTimer);
  }

  async fetchDesktopZoom() {
    // A browser can visit the desktop Hub too. Leave browser zoom and theme local.
    if (!isTauri()) return;
    try {
      const r = await fetch('/api/v1/desktop/zoom');
      if (!r.ok) return;
      const j = (await r.json()) as { supported?: boolean; factor?: number; theme?: ThemeMode };
      this.desktopZoomSupported = Boolean(j.supported);
      if (typeof j.factor === 'number' && Number.isFinite(j.factor)) {
        this.zoom = j.factor;
      }
      if (j.supported && !this.savedTheme && j.theme) {
        this.themeMode = j.theme;
        this.applyTheme();
      }
      if (this.themeMode !== j.theme) this.syncWindowTheme();
    } catch {}
  }

  async setZoom(target: number, showToast = true) {
    if (!this.desktopZoomSupported) return;
    const clamped = Math.round(Math.min(2.0, Math.max(0.5, target)) * 100) / 100;
    this.zoom = clamped;
    if (showToast) {
      this.zoomToastVisible = true;
      if (this.zoomToastTimer) clearTimeout(this.zoomToastTimer);
      this.zoomToastTimer = window.setTimeout(() => {
        this.zoomToastVisible = false;
      }, 950);
    }
    try {
      const r = await fetch('/api/v1/desktop/zoom', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ factor: clamped }),
      });
      if (r.ok) {
        const j = (await r.json()) as { factor?: number };
        if (typeof j.factor === 'number' && Number.isFinite(j.factor)) {
          this.zoom = j.factor;
        }
      }
    } catch {}
  }

  zoomIn() {
    const next = ZOOM_STEPS.find((s) => s > this.zoom + 0.005) ?? 2.0;
    this.setZoom(next);
  }

  zoomOut() {
    const prev = [...ZOOM_STEPS].reverse().find((s) => s < this.zoom - 0.005) ?? 0.5;
    this.setZoom(prev);
  }

  resetZoom() {
    this.setZoom(1.0);
  }

  private connectStream() {
    this.es?.close();
    const es = new EventSource('/api/v1/stream');
    this.es = es;

    es.onopen = () => {
      this.connected = true;
      this.fetchAlerts();
    };

    es.onmessage = (e) => {
      try {
        const msg = JSON.parse(e.data) as
          | { type: 'snapshot'; data: HostSnapshot }
          | { type: 'fleet'; data: HostSummary[] }
          | { type: 'alert'; data: AlertEvent };

        if (msg.type === 'fleet') {
          if (msg.data.length !== this.fleet.length ||
              msg.data.some(h => !this.fleet.some(prev => prev.id === h.id && prev.name === h.name))) {
            void this.fetchHostRecords();
          }
          this.updateFleet(msg.data);
          if (!msg.data.some((h) => h.id === this.hostId)) {
            this.setHost('local');
          }
        } else if (msg.type === 'snapshot') {
          const snap = msg.data;
          this.snapshots = { ...this.snapshots, [snap.host_id]: snap };
          if (snap.host_id === this.hostId) {
            this.appendLiveTail(snap);
          }
        } else if (msg.type === 'alert') {
          this.fetchAlerts();
        }
      } catch {}
    };

    es.onerror = () => {
      if (session.current?.enabled) void refreshSession();
      this.connected = false;
      es.close();
      if (this.reconnectTimer) clearTimeout(this.reconnectTimer);
      this.reconnectTimer = window.setTimeout(() => this.connectStream(), 3000);
    };
  }

  private appendLiveTail(snap: HostSnapshot) {
    if (!this.history || this.history.host_id !== snap.host_id) return;
    const h = this.history;
    const ts = Math.floor(snap.at_ms / 1000);
    const bk = Math.max(1, h.bucket_sec);
    const bucket = Math.floor(ts / bk) * bk;
    const lastTs = h.timestamps.length > 0 ? h.timestamps[h.timestamps.length - 1] : 0;

    const gpuUtil = snap.gpus.length
      ? Math.max(...snap.gpus.map((g) => g.util_pct ?? 0))
      : null;
    const vramGb = snap.gpus.length
      ? Number((snap.gpus.reduce((s, g) => s + g.vram_used_mb, 0) / 1024).toFixed(2))
      : null;
    const gpuPower = snap.gpus.some((g) => g.power_w != null)
      ? Number(snap.gpus.reduce((s, g) => s + (g.power_w ?? 0), 0).toFixed(1))
      : null;
    const gpuTemp = snap.gpus.some((g) => g.temp_c != null)
      ? Math.max(...snap.gpus.map((g) => g.temp_c ?? 0))
      : null;

    // Per-GPU current values & per-service VRAM map
    const svcCurrent = new Map<string, number>();
    for (const g of snap.gpus) {
      for (const p of g.processes) {
        if (p.used_vram_mb <= 0) continue;
        const lbl = gpuServiceLabel(p);
        svcCurrent.set(lbl, (svcCurrent.get(lbl) ?? 0) + p.used_vram_mb / 1024);
      }
    }

    const oldLen = h.timestamps.length;
    const isReplace = bucket <= lastTs && oldLen > 0;
    const cap = 360;

    const patchArr = <T,>(arr: T[] | undefined, val: T, fill: T): T[] => {
      const base =
        arr && arr.length === oldLen
          ? arr.slice()
          : [...Array(Math.max(0, oldLen - (arr?.length ?? 0))).fill(fill), ...(arr ?? [])].slice(
              -oldLen,
            );
      if (isReplace) {
        base[base.length - 1] = val;
        return base;
      }
      base.push(val);
      return base.length > cap ? base.slice(base.length - cap) : base;
    };

    const nextTimestamps = isReplace
      ? h.timestamps
      : [...h.timestamps, bucket].slice(-cap);

    // Sync per-GPU series
    const gpuKeys = new Set<string>([
      ...Object.keys(h.gpu_series ?? {}),
      ...snap.gpus.map((g) => String(g.index)),
    ]);
    const gpuByKey = new Map(snap.gpus.map((g) => [String(g.index), g]));
    const nextGpuSeries: HistoryResponse['gpu_series'] = {};
    for (const k of gpuKeys) {
      const prev = h.gpu_series?.[k];
      const g = gpuByKey.get(k);
      nextGpuSeries[k] = {
        util_pct: patchArr(prev?.util_pct, g?.util_pct ?? null, null),
        vram_used_gb: patchArr(
          prev?.vram_used_gb,
          g ? Number((g.vram_used_mb / 1024).toFixed(2)) : null,
          null,
        ),
        temp_c: patchArr(prev?.temp_c, g?.temp_c ?? null, null),
        power_w: patchArr(prev?.power_w, g?.power_w ?? null, null),
        fan_pct: patchArr(prev?.fan_pct, g?.fan_pct ?? null, null),
        clock_mhz: patchArr(prev?.clock_mhz, g?.clock_mhz ?? null, null),
        throttled: patchArr(
          prev?.throttled,
          g ? g.throttle_reasons.length > 0 : false,
          false,
        ),
      };
    }

    // Sync per-service VRAM series (cap tracked services at 18)
    const prevSvcs = h.gpu_services ?? {};
    const svcKeys = new Set<string>(Object.keys(prevSvcs));
    for (const lbl of svcCurrent.keys()) {
      if (svcKeys.size < 18) svcKeys.add(lbl);
    }
    const nextGpuServices: Record<string, (number | null)[]> = {};
    for (const k of svcKeys) {
      const v = svcCurrent.get(k);
      nextGpuServices[k] = patchArr(
        prevSvcs[k],
        v != null ? Number(v.toFixed(2)) : null,
        null,
      );
    }

    // Sync per-device disk I/O series
    const diskKeys = new Set<string>([
      ...Object.keys(h.disk_devices ?? {}),
      ...snap.disk_io.devices.map((d) => d.device),
    ]);
    const diskByKey = new Map(snap.disk_io.devices.map((d) => [d.device, d]));
    const nextDiskDevices: HistoryResponse['disk_devices'] = {};
    for (const k of diskKeys) {
      const prev = h.disk_devices?.[k];
      const d = diskByKey.get(k);
      nextDiskDevices[k] = {
        read_mb_s: patchArr(prev?.read_mb_s, d?.read_mb_s ?? null, null),
        write_mb_s: patchArr(prev?.write_mb_s, d?.write_mb_s ?? null, null),
        util_pct: patchArr(prev?.util_pct, d?.util_pct ?? null, null),
      };
    }

    this.history = {
      ...h,
      timestamps: nextTimestamps,
      cpu: patchArr(h.cpu, snap.cpu.usage_pct, null),
      mem_pct: patchArr(h.mem_pct, snap.memory.used_pct, null),
      gpu_util: patchArr(h.gpu_util, gpuUtil, null),
      vram_used_gb: patchArr(h.vram_used_gb, vramGb, null),
      gpu_power: patchArr(h.gpu_power, gpuPower, null),
      gpu_temp: patchArr(h.gpu_temp, gpuTemp, null),
      disk_read: patchArr(h.disk_read, snap.disk_io.total_read_mb_s, null),
      disk_write: patchArr(h.disk_write, snap.disk_io.total_write_mb_s, null),
      net_rx: patchArr(h.net_rx, snap.network.rx_mb_s, null),
      net_tx: patchArr(h.net_tx, snap.network.tx_mb_s, null),
      gpu_series: nextGpuSeries,
      gpu_services: nextGpuServices,
      disk_devices: nextDiskDevices,
    };
  }

  async fetchFleet() {
    try {
      const r = await fetch('/api/v1/fleet');
      if (!r.ok) return;
      const j = await r.json();
      this.version = j.version ?? this.version;
      this.updateFleet(j.hosts ?? []);
    } catch {}
  }

  async fetchHostRecords() {
    try {
      const r = await fetch('/api/v1/hosts');
      if (!r.ok) return;
      const j = await r.json();
      this.hostRecords = j.hosts ?? [];
      this.sshAutoSync = j.ssh_auto_sync ?? false;
      this.syncedIds = j.synced_ids ?? [];
    } catch {}
  }

  async fetchSnapshot(id: string) {
    try {
      const r = await fetch(`/api/v1/hosts/${encodeURIComponent(id)}/snapshot`);
      if (!r.ok) return;
      const snap = (await r.json()) as HostSnapshot;
      this.snapshots = { ...this.snapshots, [id]: snap };
    } catch {}
  }

  async fetchHistory(silent = false) {
    this.histAbort?.abort();
    if (this.tab === 'temperature') {
      this.history = null;
      this.historyLoading = false;
      return;
    }
    const ctrl = new AbortController();
    this.histAbort = ctrl;
    const reqHost = this.hostId;
    const reqRange = this.range;
    if (!silent) this.historyLoading = true;
    try {
      const r = await fetch(
        `/api/v1/hosts/${encodeURIComponent(reqHost)}/history?range=${encodeURIComponent(reqRange)}`,
        { signal: ctrl.signal },
      );
      if (!r.ok) return;
      const data = (await r.json()) as HistoryResponse;
      if (this.hostId === reqHost && this.range === reqRange) {
        this.history = data;
      }
    } catch {
      // Aborted or network blip
    } finally {
      if (this.histAbort === ctrl) this.historyLoading = false;
    }
  }

  async fetchAiConfigs() {
    try {
      const r = await fetch('/api/v1/ai-servers');
      if (r.ok) {
        const j = await r.json();
        this.aiConfigs = j.servers ?? [];
      }
    } catch {}
  }

  async fetchAlerts() {
    const epoch = ++this.alertsRequest;
    try {
      const r = await fetch('/api/v1/alerts');
      if (!r.ok) throw new Error();
      const j = await r.json();
      if (epoch !== this.alertsRequest) return;
      this.alertRules = j.rules ?? [];
      this.monitorProfiles = j.profiles ?? [];
      this.alertEvents = j.events ?? [];
      this.journalStatus = j.journal ?? {};
      this.activeAlerts = j.active ?? [];
      this.alertError = false;
    } catch {
      if (epoch === this.alertsRequest) this.alertError = true;
    }
  }

  async containerAction(id: string, action: 'start' | 'stop' | 'restart', hostId = this.hostId) {
    const r = await fetch(
      `/api/v1/hosts/${encodeURIComponent(hostId)}/containers/${encodeURIComponent(id)}/${action}`,
      { method: 'POST' },
    );
    const j = await r.json().catch(() => ({ ok: r.ok }));
    if (!r.ok) {
      throw new Error(j.error || `Container ${action} failed`);
    }
    setTimeout(() => this.fetchSnapshot(hostId), 1200);
    return j;
  }
}

export const store = new LumenStore();
