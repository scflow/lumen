<script lang="ts">
  import Sparkline from '../components/Sparkline.svelte';
  import { fmtBytes, fmtSpeed, fmtUptime, fmtVram, sevColor } from '../format';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';

  let snap = $derived(store.snapshot);
  let hist = $derived(store.history);

  let realDisks = $derived((snap?.disks ?? []).filter((d) => !d.is_virtual));
  let totalStorage = $derived(realDisks.reduce((s, d) => s + d.total_bytes, 0));
  let usedStorage = $derived(realDisks.reduce((s, d) => s + d.used_bytes, 0));
  let storagePct = $derived(totalStorage > 0 ? (usedStorage / totalStorage) * 100 : 0);

  let cachePct = $derived.by(() => {
    if (!snap || snap.memory.total_bytes === 0) return 0;
    const cb = (snap.memory.cached_bytes ?? 0) + (snap.memory.buffers_bytes ?? 0);
    return Math.min(100 - snap.memory.used_pct, (cb / snap.memory.total_bytes) * 100);
  });
</script>

{#if !snap}
  <div class="card flex h-56 items-center justify-center p-8 text-sm text-[var(--ink-muted)]">
    {i18n.t('common.collecting')}
  </div>
{:else}
  <div class="space-y-4">
    <!-- Row 0: Host Hardware & System Spec Sheet -->
    <section class="card overflow-hidden">
      <div class="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border)] px-5 py-3">
        <div class="flex items-center gap-2">
          <h2 class="text-[13.5px] font-semibold text-[var(--ink)]">
            {i18n.lang === 'zh' ? '主机配置与概览' : 'Host Hardware & Profile'}
          </h2>
          {#if snap.machine_model}
            <span class="tag tag-neutral">{snap.machine_model}</span>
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

      <div class="grid grid-cols-1 divide-y divide-[var(--border)] sm:grid-cols-2 lg:grid-cols-4 lg:divide-x lg:divide-y-0">
        <div class="px-5 py-3.5">
          <div class="text-[11px] text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '处理器型号' : 'Processor'}</div>
          <div class="mt-1 truncate text-[13px] font-medium text-[var(--ink)]" title={snap.cpu.model}>
            {snap.cpu.model}
          </div>
          <div class="num mt-1 text-xs text-[var(--ink-muted)]">
            {snap.cpu.physical_cores ? `${snap.cpu.physical_cores}C / ` : ''}{snap.cpu.cores}T
            {#if snap.cpu.freq_mhz} · {(snap.cpu.freq_mhz / 1000).toFixed(2)} GHz{/if}
            {#if snap.cpu.temp_c != null} · {snap.cpu.temp_c.toFixed(0)}°C{/if}
          </div>
        </div>

        <div class="px-5 py-3.5">
          <div class="text-[11px] text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '内存与交换分区' : 'Memory & Swap'}</div>
          <div class="num mt-1 text-[13px] font-medium text-[var(--ink)]">
            {fmtBytes(snap.memory.total_bytes)} RAM
            {#if snap.memory.swap_total_bytes > 0}
              <span class="text-xs font-normal text-[var(--ink-muted)]">
                + {fmtBytes(snap.memory.swap_total_bytes)} Swap
              </span>
            {/if}
          </div>
          <div class="num mt-1 text-xs text-[var(--ink-muted)]">
            {i18n.lang === 'zh' ? '已用' : 'Used'} {fmtBytes(snap.memory.used_bytes)}
            {#if snap.memory.cached_bytes + snap.memory.buffers_bytes > 0}
              · {i18n.lang === 'zh' ? '缓存' : 'Cache'} {fmtBytes(snap.memory.cached_bytes + snap.memory.buffers_bytes)}
            {/if}
          </div>
        </div>

        <div class="px-5 py-3.5">
          <div class="text-[11px] text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '系统与内核' : 'OS & Kernel'}</div>
          <div class="mt-1 truncate text-[13px] font-medium text-[var(--ink)]">{snap.os_name}</div>
          <div class="mono mt-1 truncate text-xs text-[var(--ink-muted)]">
            {snap.arch}{#if snap.kernel} · {snap.kernel}{/if}
          </div>
        </div>

        <button
          type="button"
          onclick={() => store.setTab('storage')}
          class="cursor-pointer px-5 py-3.5 text-left transition hover:bg-[var(--surface-muted)]"
        >
          <div class="text-[11px] text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '物理存储与负载' : 'Storage & Load'}</div>
          <div class="num mt-1 text-[13px] font-medium text-[var(--ink)]">
            {totalStorage > 0
              ? `${fmtBytes(usedStorage)} / ${fmtBytes(totalStorage)} (${storagePct.toFixed(0)}%)`
              : `${snap.physical_disks.length} disks`}
          </div>
          <div class="num mt-1 text-xs text-[var(--ink-muted)]">
            {#if snap.cpu.load1 != null}
              {i18n.t('common.load')} {snap.cpu.load1.toFixed(2)} / {(snap.cpu.load5 ?? 0).toFixed(2)} / {(snap.cpu.load15 ?? 0).toFixed(2)}
            {:else}
              {realDisks.length} {i18n.lang === 'zh' ? '个存储卷' : 'volumes'}
            {/if}
          </div>
        </button>
      </div>
    </section>

    <!-- Row 1: 4 Live Metric Strip Cards with Explicit Units -->
    <div class="grid grid-cols-1 gap-3.5 sm:grid-cols-2 xl:grid-cols-4">
      <!-- CPU -->
      <button
        type="button"
        onclick={() => store.setTab('compute')}
        class="card card-clickable flex flex-col justify-between p-4 text-left"
      >
        <div class="flex items-center justify-between text-xs text-[var(--ink-muted)]">
          <span class="font-medium">{i18n.t('overview.cpu')}</span>
          <span class="num">
            {snap.cpu.cores} {i18n.t('common.cores')}
            {#if snap.cpu.temp_c != null} · {snap.cpu.temp_c.toFixed(0)}°C{/if}
          </span>
        </div>
        <div class="mt-2 flex items-baseline justify-between gap-2">
          <span class="num text-[26px] font-semibold tracking-tight leading-none text-[var(--ink)]">
            {snap.cpu.usage_pct.toFixed(1)}<span class="ml-0.5 text-sm font-normal text-[var(--ink-muted)]">%</span>
          </span>
          {#if snap.cpu.load1 != null}
            <span class="num text-xs text-[var(--ink-muted)]">
              {i18n.t('common.load')} {snap.cpu.load1.toFixed(2)}
            </span>
          {/if}
        </div>
        <div class="mt-3">
          <Sparkline primary={hist?.cpu ?? []} colorA="var(--chart-1)" height={34} />
        </div>
      </button>

      <!-- Memory (htop stacked Used + Cache bar) -->
      <button
        type="button"
        onclick={() => store.setTab('compute')}
        class="card card-clickable flex flex-col justify-between p-4 text-left"
      >
        <div class="flex items-center justify-between text-xs text-[var(--ink-muted)]">
          <span class="font-medium">{i18n.t('overview.memory')}</span>
          <span class="num">{fmtBytes(snap.memory.available_bytes)} {i18n.t('common.free')}</span>
        </div>
        <div class="mt-2 flex items-baseline justify-between gap-2">
          <span class="num text-[26px] font-semibold tracking-tight leading-none text-[var(--ink)]">
            {snap.memory.used_pct.toFixed(1)}<span class="ml-0.5 text-sm font-normal text-[var(--ink-muted)]">%</span>
          </span>
          <span class="num text-xs text-[var(--ink-muted)]">
            {fmtBytes(snap.memory.used_bytes)} / {fmtBytes(snap.memory.total_bytes)}
          </span>
        </div>
        <div class="mt-3">
          <div class="mb-2 flex h-[5px] overflow-hidden rounded-full bg-[var(--surface-hover)]">
            <div
              class="h-full transition-all duration-500"
              style="width:{Math.min(100, snap.memory.used_pct)}%;background:{sevColor(snap.memory.used_pct)}"
            ></div>
            {#if cachePct > 0.5}
              <div
                class="h-full transition-all duration-500"
                style="width:{cachePct}%;background:var(--chart-2);opacity:0.45"
              ></div>
            {/if}
          </div>
          <Sparkline primary={hist?.mem_pct ?? []} colorA="var(--chart-2)" height={26} />
        </div>
      </button>

      <!-- Disk I/O with explicit speed units & IOPS -->
      <button
        type="button"
        onclick={() => store.setTab('diskio')}
        class="card card-clickable flex flex-col justify-between p-4 text-left"
      >
        <div class="flex items-center justify-between text-xs text-[var(--ink-muted)]">
          <span class="font-medium">{i18n.t('overview.disk_io')}</span>
          {#if snap.disk_io.total_read_iops + snap.disk_io.total_write_iops > 0}
            <span class="num mono text-[11px]">
              {Math.round(snap.disk_io.total_read_iops + snap.disk_io.total_write_iops)} IOPS
            </span>
          {/if}
        </div>
        <div class="mt-2 grid grid-cols-2 gap-3">
          <div>
            <span class="text-[11px] text-[var(--ink-muted)]">{i18n.t('common.read')}</span>
            <div class="num text-[17px] font-semibold tracking-tight leading-snug">
              {fmtSpeed(snap.disk_io.total_read_mb_s)}
            </div>
          </div>
          <div class="border-l border-[var(--border)] pl-3">
            <span class="text-[11px] text-[var(--ink-muted)]">{i18n.t('common.write')}</span>
            <div class="num text-[17px] font-semibold tracking-tight leading-snug">
              {fmtSpeed(snap.disk_io.total_write_mb_s)}
            </div>
          </div>
        </div>
        <div class="mt-3">
          <Sparkline
            primary={hist?.disk_read ?? []}
            secondary={hist?.disk_write ?? []}
            colorA="var(--chart-1)"
            colorB="var(--chart-4)"
            height={34}
          />
        </div>
      </button>

      <!-- Network with explicit speed units -->
      <button
        type="button"
        onclick={() => store.setTab('network')}
        class="card card-clickable flex flex-col justify-between p-4 text-left"
      >
        <div class="flex items-center justify-between text-xs text-[var(--ink-muted)]">
          <span class="font-medium">{i18n.t('overview.network')}</span>
          <span class="mono max-w-[120px] truncate text-[11px]">
            {snap.network.primary_iface ?? '—'}
          </span>
        </div>
        <div class="mt-2 grid grid-cols-2 gap-3">
          <div>
            <span class="text-[11px] text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '下载 RX' : 'RX'}</span>
            <div class="num text-[17px] font-semibold tracking-tight leading-snug">
              {fmtSpeed(snap.network.rx_mb_s)}
            </div>
          </div>
          <div class="border-l border-[var(--border)] pl-3">
            <span class="text-[11px] text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '上传 TX' : 'TX'}</span>
            <div class="num text-[17px] font-semibold tracking-tight leading-snug">
              {fmtSpeed(snap.network.tx_mb_s)}
            </div>
          </div>
        </div>
        <div class="mt-3">
          <Sparkline
            primary={hist?.net_rx ?? []}
            secondary={hist?.net_tx ?? []}
            colorA="var(--chart-3)"
            colorB="var(--chart-2)"
            height={34}
          />
        </div>
      </button>
    </div>

    <!-- Row 2: GPU Hardware Panel -->
    {#if snap.gpus.length > 0}
      <section class="card overflow-hidden">
        <div class="flex items-center justify-between border-b border-[var(--border)] px-5 py-3">
          <div class="flex items-center gap-2">
            <h2 class="text-[13.5px] font-semibold text-[var(--ink)]">{i18n.t('overview.gpus')}</h2>
            <span class="tag tag-neutral num">{snap.gpus.length}</span>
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
            <div class="grid grid-cols-1 items-center gap-4 px-5 py-3.5 md:grid-cols-12">
              <div class="md:col-span-4">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="mono text-xs font-medium text-[var(--ink-muted)]">#{g.index}</span>
                  <span class="font-medium text-[var(--ink)]">{g.name}</span>
                  {#if g.pstate}
                    <span class="tag tag-neutral mono">{g.pstate}</span>
                  {/if}
                  {#if g.processes.length > 0}
                    <span class="tag tag-ok num">
                      {g.processes.length} {i18n.lang === 'zh' ? '进程' : 'procs'}
                    </span>
                  {/if}
                </div>
                {#if g.pcie_gen && g.pcie_width}
                  <div class="mono mt-0.5 text-[11px] text-[var(--ink-muted)]">
                    PCIe Gen{g.pcie_gen} ×{g.pcie_width}
                    {#if g.clock_mhz} · {g.clock_mhz} MHz{/if}
                  </div>
                {/if}
              </div>

              <div class="md:col-span-4">
                <div class="num mb-1 flex items-center justify-between text-xs">
                  <span class="text-[var(--ink-muted)]">{i18n.t('gpu.vram')}</span>
                  <span class="font-medium text-[var(--ink)]">
                    {fmtVram(g.vram_used_mb)} / {fmtVram(g.vram_total_mb)}
                    <span class="text-[var(--ink-muted)]">({vramPct.toFixed(0)}%)</span>
                  </span>
                </div>
                <div class="h-[5px] overflow-hidden rounded-full bg-[var(--surface-hover)]">
                  <div
                    class="h-full rounded-full transition-all duration-500"
                    style="width:{Math.min(100, vramPct)}%;background:{sevColor(vramPct)}"
                  ></div>
                </div>
              </div>

              <div class="num grid grid-cols-4 gap-2 text-right text-xs md:col-span-4">
                <div>
                  <div class="text-[10.5px] text-[var(--ink-muted)]">{i18n.t('gpu.util')}</div>
                  <div class="font-semibold">{(g.util_pct ?? 0).toFixed(0)}%</div>
                </div>
                <div>
                  <div class="text-[10.5px] text-[var(--ink-muted)]">{i18n.t('gpu.temp')}</div>
                  <div class="font-semibold">{g.temp_c != null ? `${g.temp_c.toFixed(0)}°C` : '—'}</div>
                </div>
                <div>
                  <div class="text-[10.5px] text-[var(--ink-muted)]">{i18n.t('gpu.power')}</div>
                  <div class="font-semibold">{g.power_w != null ? `${g.power_w.toFixed(0)}W` : '—'}</div>
                </div>
                <div>
                  <div class="text-[10.5px] text-[var(--ink-muted)]">{i18n.t('gpu.fan')}</div>
                  <div class="font-semibold">{g.fan_pct != null ? `${g.fan_pct}%` : '—'}</div>
                </div>
              </div>
            </div>
          {/each}
        </div>
      </section>
    {/if}

    <!-- Row 3: Top Processes (htop preview) + Containers -->
    <div class="grid grid-cols-1 gap-4 lg:grid-cols-2">
      <!-- Top Processes -->
      <section class="card overflow-hidden">
        <div class="flex items-center justify-between border-b border-[var(--border)] px-5 py-3">
          <div class="flex items-center gap-2">
            <h2 class="text-[13.5px] font-semibold text-[var(--ink)]">
              {i18n.lang === 'zh' ? '活跃进程 Top' : 'Top Processes'}
            </h2>
            <span class="tag tag-neutral num">{snap.processes.length}</span>
          </div>
          <button
            type="button"
            onclick={() => store.setTab('compute')}
            class="cursor-pointer text-xs font-medium text-[var(--accent)] hover:underline"
          >
            {i18n.lang === 'zh' ? '完整 htop' : 'Full htop'}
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
                  <span class="mono ml-1.5 text-[10.5px] text-[var(--ink-muted)]">#{p.pid}</span>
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
        <div class="flex items-center justify-between border-b border-[var(--border)] px-5 py-3">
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
          <div class="px-5 py-8 text-center text-xs text-[var(--ink-muted)]">
            {i18n.t('containers.empty')}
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
