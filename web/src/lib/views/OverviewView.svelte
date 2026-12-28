<script lang="ts">
  import { Box, Cpu, HardDrive, MemoryStick, Network } from 'lucide-svelte';
  import Sparkline from '../components/Sparkline.svelte';
  import GpuFallbackPanel from '../components/GpuFallbackPanel.svelte';
  import PlatformGpuPanel from '../components/PlatformGpuPanel.svelte';
  import { fmtBytes, fmtSpeed, fmtUptime, fmtVram, sevColor } from '../format';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';

  let snap = $derived(store.snapshot);
  let hist = $derived(store.history);

  let realDisks = $derived((snap?.disks ?? []).filter((d) => !d.is_virtual));
  let totalStorage = $derived(realDisks.reduce((s, d) => s + d.total_bytes, 0));
  let usedStorage = $derived(realDisks.reduce((s, d) => s + d.used_bytes, 0));
  let storagePct = $derived(totalStorage > 0 ? (usedStorage / totalStorage) * 100 : 0);

  let cacheBytes = $derived((snap?.memory.cached_bytes ?? 0) + (snap?.memory.buffers_bytes ?? 0));
</script>

{#snippet rate(mb: number | null, label: string)}
  {@const [n, unit] = fmtSpeed(mb).split(' ')}
  <div class="rate">
    <span class="sr-only">{label}</span>
    {mb == null ? '—' : n}
    {#if mb != null}<small>{unit}</small>{/if}
  </div>
{/snippet}

{#if !snap}
  <div class="card flex h-56 items-center justify-center p-8 text-sm text-[var(--ink-muted)]">
    {i18n.t('common.collecting')}
  </div>
{:else}
  <div class="view-stack">
    <section class="card overflow-hidden">
      <div class="card-header">
        <div class="flex min-w-0 flex-wrap items-center gap-2">
          <h2>{i18n.lang === 'zh' ? '资源使用情况' : 'Resource usage'}</h2>
          {#if store.hostId !== 'local' && snap.hostname !== store.currentHostSummary?.name}
            <span class="truncate text-xs text-[var(--ink-muted)]">{snap.hostname}</span>
          {/if}
          {#if snap.machine_model}
            <span class="truncate text-[12px] text-[var(--ink-muted)]" title={snap.machine_model}>{snap.machine_model}</span>
          {/if}
        </div>
        <div class="num flex flex-wrap items-center gap-3 text-xs text-[var(--ink-muted)]">
          {#if snap.network.primary_ip}
            <span class="mono text-[var(--ink-secondary)]">IP {snap.network.primary_ip}</span>
          {/if}
          {#if snap.network.gateway}
            <span class="mono">GW {snap.network.gateway}</span>
          {/if}
          <span>{i18n.t('common.uptime')} {fmtUptime(snap.uptime_s)}</span>
        </div>
      </div>

      <div class="readout-grid">
        <button type="button" class="readout" style="--metric-color:var(--chart-1)" onclick={() => store.setTab('compute')}>
          <div class="metric-label"><Cpu size={16} />{i18n.t('overview.cpu')}</div>
          <div class="metric-value">{snap.cpu.usage_pct.toFixed(1)}<small>%</small></div>
          <Sparkline primary={hist?.cpu ?? []} colorA="var(--chart-1)" height={40} />
          <div class="metric-caption">
            {snap.cpu.cores} {i18n.t('common.cores')}
            {#if snap.cpu.freq_mhz} · {(snap.cpu.freq_mhz / 1000).toFixed(2)} GHz{/if}
            {#if snap.cpu.temp_c != null} · {snap.cpu.temp_c.toFixed(0)} °C{/if}
          </div>
        </button>
        <button type="button" class="readout" style="--metric-color:var(--chart-2)" onclick={() => store.setTab('compute')}>
          <div class="metric-label"><MemoryStick size={16} />{i18n.t('overview.memory')}</div>
          <div class="metric-value">{snap.memory.used_pct.toFixed(1)}<small>%</small></div>
          <Sparkline primary={hist?.mem_pct ?? []} colorA="var(--chart-2)" height={40} />
          <div class="metric-caption">{fmtBytes(snap.memory.used_bytes)} / {fmtBytes(snap.memory.total_bytes)}</div>
        </button>
        <button type="button" class="readout" style="--metric-color:var(--chart-4)" onclick={() => store.setTab('diskio')}>
          <div class="metric-label">
            <HardDrive size={16} />{i18n.t('overview.disk_io')}
            {#if snap.disk_io.total_read_iops + snap.disk_io.total_write_iops > 0}
              <span class="detail ml-auto text-xs text-[var(--ink-muted)]">
                {Math.round(snap.disk_io.total_read_iops + snap.disk_io.total_write_iops)} IOPS
              </span>
            {/if}
          </div>
          <div class="rate-pair">
            {@render rate(snap.disk_io.available ? snap.disk_io.total_read_mb_s : null, i18n.t('common.read'))}
            {@render rate(snap.disk_io.available ? snap.disk_io.total_write_mb_s : null, i18n.t('common.write'))}
          </div>
          <Sparkline primary={hist?.disk_read ?? []} secondary={hist?.disk_write ?? []}
            colorA="var(--chart-1)" colorB="var(--chart-4)" height={40} />
          <div class="metric-caption rate-key">
            <span style="--key:var(--chart-1)">{i18n.t('common.read')}</span>
            <span style="--key:var(--chart-4)">{i18n.t('common.write')}</span>
          </div>
        </button>
        <button type="button" class="readout" style="--metric-color:var(--chart-3)" onclick={() => store.setTab('network')}>
          <div class="metric-label">
            <Network size={16} />{i18n.t('overview.network')}
            <span class="detail ml-auto truncate text-xs text-[var(--ink-muted)]">{snap.network.primary_iface ?? ''}</span>
          </div>
          <div class="rate-pair">
            {@render rate(snap.network.rx_mb_s, 'RX')}
            {@render rate(snap.network.tx_mb_s, 'TX')}
          </div>
          <Sparkline primary={hist?.net_rx ?? []} secondary={hist?.net_tx ?? []}
            colorA="var(--chart-3)" colorB="var(--chart-2)" height={40} />
          <div class="metric-caption rate-key">
            <span style="--key:var(--chart-3)">{i18n.lang === 'zh' ? '接收' : 'RX'}</span>
            <span style="--key:var(--chart-2)">{i18n.lang === 'zh' ? '发送' : 'TX'}</span>
          </div>
        </button>
      </div>
      <div class="hardware num">
        <div>
          <strong title={snap.cpu.model}>{snap.cpu.model}</strong>
          {snap.cpu.physical_cores ? `${snap.cpu.physical_cores}C / ` : ''}{snap.cpu.cores}T
          {#if snap.cpu.load1 != null} · {i18n.t('common.load')} {snap.cpu.load1.toFixed(1)} / {(snap.cpu.load5 ?? 0).toFixed(1)} / {(snap.cpu.load15 ?? 0).toFixed(1)}{/if}
        </div>
        <div>
          <strong>{i18n.t('common.free')} {fmtBytes(snap.memory.available_bytes)}</strong>
          {#if cacheBytes > 0}{i18n.lang === 'zh' ? '缓存' : 'Cache'} {fmtBytes(cacheBytes)} · {/if}Swap {fmtBytes(snap.memory.swap_total_bytes)}
        </div>
        <button type="button" onclick={() => store.setTab('storage')}>
          <strong>{i18n.t('system.mounts')} · {totalStorage > 0 ? storagePct.toFixed(0) + '%' : '—'}</strong>
          {totalStorage > 0 ? `${fmtBytes(usedStorage)} / ${fmtBytes(totalStorage)}` : `${snap.physical_disks.length} disks`}
        </button>
        <div>
          <strong title={snap.os_name}>{snap.os_name}</strong>
          <span class="block truncate" title={snap.kernel ?? ''}>{snap.arch}{#if snap.kernel} · {snap.kernel}{/if}</span>
        </div>
      </div>
    </section>

    <!-- GPU Hardware Panel -->
    {#each snap.platform_gpus ?? [] as gpu (gpu.id)}
      <PlatformGpuPanel {gpu} compact />
    {/each}
    {#if snap.gpus.length > 0}
      <section class="card overflow-hidden">
        <div class="card-header">
          <div class="flex flex-wrap items-center gap-2">
            <h2 class="text-[13.5px] font-semibold text-[var(--ink)]">{i18n.t('overview.gpus')}</h2>
            <span class="tag tag-neutral num">{snap.gpus.length}</span>
            {#if snap.gpu_fallback?.kind === 'matched_nvml'}
              <span class="tag tag-warn">{i18n.t('gpu.compatible')}</span>
            {/if}
            {#if snap.gpus[0]?.driver_version}
              <span class="mono text-xs text-[var(--ink-muted)]">
                Driver {snap.gpus[0].driver_version}
              </span>
            {/if}
          </div>
          <div class="flex items-center gap-3">
            <span class="num text-xs text-[var(--ink-muted)]">
              {i18n.t('common.total')} {snap.gpus.reduce((a, g) => a + (g.power_w ?? 0), 0).toFixed(0)} W
            </span>
            <button
              type="button"
              onclick={() => store.setTab('gpu')}
              class="cursor-pointer text-xs font-medium text-[var(--accent)] hover:underline"
            >
              {i18n.t('overview.view_all')}
            </button>
          </div>
        </div>

        <div class="divide-y divide-[var(--border)]">
          {#each snap.gpus as g}
            {@const vramPct = g.vram_total_mb > 0 ? (g.vram_used_mb / g.vram_total_mb) * 100 : 0}
            <div class="gpu-summary">
              <div class="min-w-0">
                <div class="flex items-center gap-2">
                  <span class="shrink-0 font-semibold">GPU {g.index}</span>
                  <span class="truncate text-[13px] text-[var(--ink-secondary)]" title={g.name}>{g.name}</span>
                </div>
                <div class="num mt-1 flex flex-wrap gap-x-3 text-xs text-[var(--ink-muted)]">
                  {#if g.pstate}<span>{g.pstate}</span>{/if}
                  {#if g.pcie_gen && g.pcie_width}<span>PCIe Gen{g.pcie_gen} ×{g.pcie_width}</span>{/if}
                  {#if g.clock_mhz}<span>{g.clock_mhz} MHz</span>{/if}
                  <span>{g.processes.length} {i18n.lang === 'zh' ? '进程' : 'procs'}</span>
                </div>
              </div>
              <div>
                <div class="num mb-1 flex items-center justify-between text-xs">
                  <span class="text-[var(--ink-muted)]">{i18n.t('gpu.vram')}</span>
                  <span class="font-medium text-[var(--ink)]">
                    {fmtVram(g.vram_used_mb)} / {fmtVram(g.vram_total_mb)}
                    <span class="text-[var(--ink-muted)]">({vramPct.toFixed(0)}%)</span>
                  </span>
                </div>
                <div class="h-[5px] overflow-hidden rounded-full bg-[var(--surface-hover)]">
                  <div
                    class="h-full rounded-full transition-[width] duration-200"
                    style="width:{Math.min(100, vramPct)}%;background:{sevColor(vramPct)}"
                  ></div>
                </div>
              </div>

              <div class="num grid grid-cols-4 gap-2 text-right text-[13px]">
                <div>
                  <div class="text-[11.5px] text-[var(--ink-muted)]">{i18n.t('gpu.util')}</div>
                  <div class="font-semibold">{g.util_pct == null ? '—' : `${g.util_pct.toFixed(0)}%`}</div>
                </div>
                <div>
                  <div class="text-[11.5px] text-[var(--ink-muted)]">{i18n.t('gpu.temp')}</div>
                  <div class="font-semibold">{g.temp_c != null ? `${g.temp_c.toFixed(0)}°C` : '—'}</div>
                </div>
                <div>
                  <div class="text-[11.5px] text-[var(--ink-muted)]">{i18n.t('gpu.power')}</div>
                  <div class="font-semibold">{g.power_w != null ? `${g.power_w.toFixed(0)}W` : '—'}</div>
                </div>
                <div>
                  <div class="text-[11.5px] text-[var(--ink-muted)]">{i18n.t('gpu.fan')}</div>
                  <div class="font-semibold">{g.fan_pct != null ? `${g.fan_pct}%` : '—'}</div>
                </div>
              </div>
            </div>
          {/each}
        </div>
      </section>
    {:else if snap.gpu_fallback}
      <GpuFallbackPanel fallback={snap.gpu_fallback} />
    {/if}

    <!-- Row 3: Top Processes (htop preview) + Containers -->
    <div class="panel-grid">
      <!-- Top Processes -->
      <section class="card overflow-hidden">
        <div class="card-header">
          <div class="flex items-center gap-2">
            <h2 class="text-[13.5px] font-semibold text-[var(--ink)]">
              {i18n.lang === 'zh' ? '活跃进程' : 'Top Processes'}
            </h2>
            <span class="tag tag-neutral num">{snap.processes.length}</span>
          </div>
          <button
            type="button"
            onclick={() => store.setTab('compute')}
            class="cursor-pointer text-xs font-medium text-[var(--accent)] hover:underline"
          >
            {i18n.lang === 'zh' ? '查看全部' : 'View all'}
          </button>
        </div>

        {#if snap.processes.length === 0}
          <div class="px-5 py-8 text-center text-xs text-[var(--ink-muted)]">
            {i18n.lang === 'zh' ? '当前节点未上报进程列表' : 'No process telemetry'}
          </div>
        {:else}
          <div class="divide-y divide-[var(--border)]">
            {#each snap.processes.slice(0, 6) as p}
              <div class="grid grid-cols-12 items-center gap-2 px-5 py-2 text-xs">
                <div class="col-span-6 truncate">
                  <span class="font-medium text-[var(--ink)]">{p.name}</span>
                  <span class="mono ml-1.5 text-[11.5px] text-[var(--ink-muted)]">#{p.pid}</span>
                </div>
                <div class="num col-span-3 text-right font-medium">
                  CPU {p.cpu_pct.toFixed(1)}%
                </div>
                <div class="num col-span-3 text-right text-[var(--ink-secondary)]">
                  {fmtBytes(p.rss_bytes)}
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </section>

      <!-- Docker Containers -->
      <section class="card overflow-hidden">
        <div class="card-header">
          <div class="flex items-center gap-2">
            <h2 class="text-[13.5px] font-semibold text-[var(--ink)]">
              {i18n.t('overview.containers')}
            </h2>
            {#if snap.docker.available}
              <span class="tag tag-ok num">{snap.docker.running} {i18n.t('overview.running')}</span>
              {#if snap.docker.stopped > 0}
                <span class="tag tag-neutral num">{snap.docker.stopped} {i18n.t('overview.stopped')}</span>
              {/if}
            {/if}
          </div>
          <button
            type="button"
            onclick={() => store.setTab('containers')}
            class="cursor-pointer text-xs font-medium text-[var(--accent)] hover:underline"
          >
            {i18n.t('overview.view_all')}
          </button>
        </div>

        {#if !snap.docker.available || snap.docker.items.length === 0}
          <div class="flex min-h-36 flex-col items-center justify-center gap-2 px-5 text-center text-[13px] text-[var(--ink-muted)]">
            <Box size={25} strokeWidth={1.5} />
            {i18n.t(snap.collection_issues?.some(i => i.source === 'docker') ? 'probe.empty' : 'containers.empty')}
          </div>
        {:else}
          <div class="divide-y divide-[var(--border)]">
            {#each snap.docker.items.slice(0, 6) as ct}
              {@const running = ct.state === 'running'}
              <button
                type="button"
                onclick={() => {
                  store.setTab('containers');
                  store.logContainer = ct;
                }}
                class="flex w-full cursor-pointer items-center justify-between gap-3 px-5 py-2 text-left text-xs transition hover:bg-[var(--surface-muted)]"
              >
                <div class="flex items-center gap-2.5 truncate">
                  <span
                    class="h-2 w-2 shrink-0 rounded-full"
                    style="background:{ct.health === 'unhealthy'
                      ? 'var(--crit-dot)'
                      : running
                        ? 'var(--ok-dot)'
                        : 'var(--ink-muted)'}"
                  ></span>
                  <span class="truncate font-medium text-[var(--ink)]">{ct.name}</span>
                </div>
                <div class="num flex shrink-0 items-center gap-3 text-[11px] text-[var(--ink-muted)]">
                  {#if ct.mem_used_bytes}
                    <span>{fmtBytes(ct.mem_used_bytes)}</span>
                  {/if}
                  <span class="mono">{ct.status}</span>
                </div>
              </button>
            {/each}
          </div>
        {/if}
      </section>
    </div>
  </div>
{/if}

<style>
  .hardware, .gpu-summary {
    display: grid;
    align-items: center;
  }
  .hardware {
    grid-template-columns: repeat(4, minmax(0, 1fr));
    border-top: 1px solid var(--border);
    font-size: 12px;
    color: var(--ink-muted);
  }
  .hardware > * { padding: 15px var(--panel-inset); min-width: 0; }
  .hardware strong {
    display: block;
    color: var(--ink);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
    font-weight: 550;
    margin-bottom: 4px;
  }
  .hardware button, .readout { cursor: pointer; text-align: left; transition: background-color 140ms ease; }
  .hardware button:hover, .readout:hover { background: var(--surface-muted); }
  .hardware button:focus-visible, .readout:focus-visible { outline-offset: -4px; }
  .rate-pair, .rate-key { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px; }
  .rate-pair { min-height: clamp(28.3px, 2.36vw, 37.8px); align-items: center; }
  .rate { font-size: clamp(18px, 1.5vw, 26px); font-weight: 600; font-variant-numeric: tabular-nums; line-height: 1.2; }
  .rate small { font-weight: 500; color: var(--ink-muted); font-size: 12px; }
  .rate-key span { display: flex; align-items: center; gap: 6px; }
  .rate-key span::before { content: ''; width: 14px; border-top: 2px solid var(--key); }
  .rate-key span + span::before { border-top-style: dashed; }
  .gpu-summary {
    padding: 16px var(--panel-inset);
    gap: 14px 3%;
    grid-template-columns: minmax(0, 1.3fr) minmax(225px, 1fr) minmax(260px, 1.1fr);
  }
  @container workspace (max-width: 58rem) {
    .hardware { grid-template-columns: repeat(2, minmax(0, 1fr)); }
    .gpu-summary { grid-template-columns: repeat(2, minmax(0, 1fr)); }
    .gpu-summary > :last-child { grid-column: 1 / -1; text-align: left; }
  }
  @container workspace (max-width: 33rem) {
    .detail { display: none; }
    .rate { font-size: 16px; }
    .rate small { display: block; font-size: 10.5px; }
    .rate-key span { gap: 3px; }
    .rate-key span::before { width: 10px; }
    .gpu-summary { grid-template-columns: minmax(0, 1fr); }
  }
</style>
