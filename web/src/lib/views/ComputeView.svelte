<script lang="ts">
  import { Search } from 'lucide-svelte';
  import SyncChart from '../components/SyncChart.svelte';
  import { fmtBytes, fmtBytesPerSec, sevColor } from '../format';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';

  let snap = $derived(store.snapshot);
  let hist = $derived(store.history);
  let ts = $derived(hist?.timestamps ?? []);

  let procSort = $state<'cpu' | 'mem' | 'io'>('cpu');
  let procSearch = $state('');

  let sortedProcs = $derived.by(() => {
    const list = snap?.processes ?? [];
    const q = procSearch.trim().toLowerCase();
    const filtered = q
      ? list.filter(
          (p) =>
            p.name.toLowerCase().includes(q) ||
            p.cmd.toLowerCase().includes(q) ||
            p.user.toLowerCase().includes(q) ||
            String(p.pid).includes(q),
        )
      : list.slice();

    filtered.sort((a, b) => {
      if (procSort === 'mem') return b.rss_bytes - a.rss_bytes;
      if (procSort === 'io') {
        const ai = (a.disk_read_b_s ?? 0) + (a.disk_write_b_s ?? 0);
        const bi = (b.disk_read_b_s ?? 0) + (b.disk_write_b_s ?? 0);
        return bi - ai;
      }
      return b.cpu_pct - a.cpu_pct;
    });
    return filtered;
  });

  let memBars = $derived.by(() => {
    if (!snap || snap.memory.total_bytes === 0) return { used: 0, cache: 0, swap: 0 };
    const tot = snap.memory.total_bytes;
    const used = snap.memory.used_pct;
    const cache = Math.min(
      100 - used,
      (((snap.memory.cached_bytes ?? 0) + (snap.memory.buffers_bytes ?? 0)) / tot) * 100,
    );
    const swap =
      snap.memory.swap_total_bytes > 0
        ? (snap.memory.swap_used_bytes / snap.memory.swap_total_bytes) * 100
        : 0;
    return { used, cache, swap };
  });
</script>

<div class="space-y-4">
  <SyncChart
    title={i18n.t('system.cpu_mem')}
    subtitle={i18n.t('system.sync_hint')}
    timestamps={ts}
    yMax={100}
    height={200}
    series={[
      {
        label: i18n.t('overview.cpu'),
        data: hist?.cpu ?? [],
        stroke: '#0071e3',
        fill: 'rgba(0, 113, 227, 0.09)',
        unit: '%',
      },
      {
        label: i18n.t('overview.memory'),
        data: hist?.mem_pct ?? [],
        stroke: '#8e8e93',
        fill: 'rgba(142, 142, 147, 0.07)',
        unit: '%',
      },
    ]}
  />

  {#if snap}
    <!-- Per-Core CPU & Memory Composition (htop header) -->
    <section class="card overflow-hidden">
      <div class="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border)] px-5 py-3">
        <div class="flex flex-wrap items-center gap-2">
          <h3 class="text-[13.5px] font-semibold">
            {i18n.lang === 'zh' ? '处理器核心与内存占用' : 'CPU Cores & Memory'}
          </h3>
          <span class="tag tag-neutral num">CPU {snap.cpu.usage_pct.toFixed(1)}%</span>
          <span class="tag tag-neutral num">RAM {snap.memory.used_pct.toFixed(1)}%</span>
        </div>
        <div class="num flex items-center gap-3 text-xs text-[var(--ink-muted)]">
          {#if snap.cpu.temp_c != null}<span>{snap.cpu.temp_c.toFixed(0)}°C</span>{/if}
          {#if snap.cpu.load1 != null}
            <span class="mono">
              Load {snap.cpu.load1.toFixed(2)} / {(snap.cpu.load5 ?? 0).toFixed(2)} / {(snap.cpu.load15 ?? 0).toFixed(2)}
            </span>
          {/if}
        </div>
      </div>

      {#if snap.cpu.per_core.length > 0}
        <div class="border-b border-[var(--border)] px-5 py-4">
          <div class="mb-2.5 flex items-center justify-between text-xs text-[var(--ink-muted)]">
            <span>{snap.cpu.model}</span>
            <span class="num">
              {snap.cpu.physical_cores ? `${snap.cpu.physical_cores}C / ` : ''}{snap.cpu.per_core.length}T
              {#if snap.cpu.freq_mhz} · {(snap.cpu.freq_mhz / 1000).toFixed(2)} GHz{/if}
            </span>
          </div>
          <div class="grid grid-cols-2 gap-x-4 gap-y-1.5 sm:grid-cols-4 lg:grid-cols-8">
            {#each snap.cpu.per_core as pct, idx}
              <div class="flex items-center gap-2 text-[11px]">
                <span class="mono w-6 text-[var(--ink-muted)]">C{idx}</span>
                <div class="h-[6px] flex-1 overflow-hidden rounded-full bg-[var(--surface-hover)]">
                  <div
                    class="h-full rounded-full transition-all duration-300"
                    style="width:{Math.min(100, pct)}%;background:{pct >= 85
                      ? 'var(--crit)'
                      : pct >= 55
                        ? 'var(--warn)'
                        : 'var(--accent)'}"
                  ></div>
                </div>
                <span class="num mono w-8 text-right text-[var(--ink-secondary)]">
                  {pct.toFixed(0)}%
                </span>
              </div>
            {/each}
          </div>
        </div>
      {/if}

      <div class="grid grid-cols-1 gap-4 px-5 py-4 md:grid-cols-2">
        <div>
          <div class="num mb-1.5 flex items-center justify-between text-xs">
            <span class="font-medium text-[var(--ink)]">{i18n.t('overview.memory')}</span>
            <span class="text-[var(--ink-secondary)]">
              {i18n.lang === 'zh' ? '活跃' : 'Used'} {fmtBytes(snap.memory.used_bytes)}
              {#if snap.memory.cached_bytes + snap.memory.buffers_bytes > 0}
                · {i18n.lang === 'zh' ? '缓存' : 'Cache'} {fmtBytes(snap.memory.cached_bytes + snap.memory.buffers_bytes)}
              {/if}
              · {i18n.t('common.total')} {fmtBytes(snap.memory.total_bytes)}
            </span>
          </div>
          <div class="flex h-[8px] overflow-hidden rounded-full bg-[var(--surface-hover)]">
            <div
              class="h-full transition-all duration-500"
              style="width:{Math.min(100, memBars.used)}%;background:{sevColor(memBars.used)}"
            ></div>
            {#if memBars.cache > 0.3}
              <div
                class="h-full transition-all duration-500"
                style="width:{memBars.cache}%;background:var(--chart-2);opacity:0.45"
              ></div>
            {/if}
          </div>
        </div>

        <div>
          <div class="num mb-1.5 flex items-center justify-between text-xs">
            <span class="font-medium text-[var(--ink)]">Swap</span>
            <span class="text-[var(--ink-secondary)]">
              {snap.memory.swap_total_bytes > 0
                ? `${fmtBytes(snap.memory.swap_used_bytes)} / ${fmtBytes(snap.memory.swap_total_bytes)} (${memBars.swap.toFixed(0)}%)`
                : i18n.lang === 'zh' ? '未启用' : 'Disabled'}
            </span>
          </div>
          <div class="h-[8px] overflow-hidden rounded-full bg-[var(--surface-hover)]">
            <div
              class="h-full rounded-full transition-all duration-500"
              style="width:{Math.min(100, memBars.swap)}%;background:var(--warn)"
            ></div>
          </div>
        </div>
      </div>
    </section>

    <!-- Sortable htop Process Table -->
    <section class="card overflow-hidden">
      <div class="flex flex-wrap items-center justify-between gap-2.5 border-b border-[var(--border)] px-5 py-3">
        <div class="flex items-center gap-3">
          <h3 class="text-[13.5px] font-semibold">
            {i18n.lang === 'zh' ? '实时进程列表' : 'Active Processes'}
          </h3>
          <div class="relative">
            <Search class="pointer-events-none absolute top-2 left-2.5 h-3.5 w-3.5 text-[var(--ink-muted)]" />
            <input
              bind:value={procSearch}
              placeholder={i18n.lang === 'zh' ? '过滤 PID / 用户 / 命令…' : 'Filter PID, user, command…'}
              class="field w-56 !py-1 !pl-8 !text-xs"
            />
          </div>
        </div>
        <div class="seg-track">
          <button type="button" class="seg-btn" data-active={procSort === 'cpu'} onclick={() => (procSort = 'cpu')}>
            CPU
          </button>
          <button type="button" class="seg-btn" data-active={procSort === 'mem'} onclick={() => (procSort = 'mem')}>
            {i18n.t('overview.memory')}
          </button>
          <button type="button" class="seg-btn" data-active={procSort === 'io'} onclick={() => (procSort = 'io')}>
            Disk I/O
          </button>
        </div>
      </div>

      {#if sortedProcs.length === 0}
        <p class="px-5 py-8 text-center text-xs text-[var(--ink-muted)]">
          {i18n.lang === 'zh' ? '暂无匹配进程' : 'No matching processes'}
        </p>
      {:else}
        <div class="max-h-[520px] overflow-auto">
          <table class="w-full border-collapse text-left text-xs">
            <thead class="sticky top-0 bg-[var(--surface-muted)]">
              <tr class="border-b border-[var(--border)] text-[11px] font-medium text-[var(--ink-muted)]">
                <th class="px-5 py-2.5">PID</th>
                <th class="px-3 py-2.5">{i18n.lang === 'zh' ? '用户' : 'User'}</th>
                <th class="px-3 py-2.5">{i18n.lang === 'zh' ? '进程 / 命令' : 'Command'}</th>
                <th class="px-3 py-2.5 text-right">CPU %</th>
                <th class="px-3 py-2.5 text-right">{i18n.lang === 'zh' ? '常驻内存' : 'RSS'}</th>
                <th class="px-5 py-2.5 text-right">Disk R / W</th>
              </tr>
            </thead>
            <tbody class="divide-y divide-[var(--border)]">
              {#each sortedProcs as p (p.pid)}
                <tr class="hover:bg-[var(--surface-muted)]">
                  <td class="mono px-5 py-2 text-[11px] text-[var(--ink-muted)]">{p.pid}</td>
                  <td class="px-3 py-2 text-[11.5px] text-[var(--ink-secondary)]">{p.user}</td>
                  <td class="max-w-[420px] truncate px-3 py-2">
                    <span class="font-medium text-[var(--ink)]">{p.name}</span>
                    {#if p.cmd && p.cmd !== p.name}
                      <span class="mono ml-1.5 text-[11px] text-[var(--ink-muted)]">{p.cmd}</span>
                    {/if}
                  </td>
                  <td class="num px-3 py-2 text-right font-semibold">{p.cpu_pct.toFixed(1)}%</td>
                  <td class="num px-3 py-2 text-right text-[var(--ink-secondary)]">
                    {fmtBytes(p.rss_bytes)}
                    <span class="ml-1 text-[10.5px] text-[var(--ink-muted)]">({p.mem_pct.toFixed(1)}%)</span>
                  </td>
                  <td class="num mono px-5 py-2 text-right text-[11px] text-[var(--ink-muted)]">
                    {fmtBytesPerSec(p.disk_read_b_s)} / {fmtBytesPerSec(p.disk_write_b_s)}
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    </section>
  {/if}
</div>
