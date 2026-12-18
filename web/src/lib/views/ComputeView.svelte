<script lang="ts">
  import { Cpu } from 'lucide-svelte';
  import SyncChart from '../components/SyncChart.svelte';
  import { fmtBytes, fmtBytesPerSec, fmtElapsed, sevColor } from '../format';
  import { i18n } from '../i18n.svelte';
  import GlassSegments from '../liquid-glass/GlassSegments.svelte';
  import GlassFilter from '../liquid-glass/GlassFilter.svelte';
  import { store } from '../store.svelte';

  let snap = $derived(store.snapshot);
  let hist = $derived(store.history);
  let ts = $derived(hist?.timestamps ?? []);

  let procSort = $state<'cpu' | 'mem' | 'io' | 'elapsed'>('cpu');
  let procSearch = $state('');
  let sortOptions = $derived([
    { value: 'cpu', label: 'CPU' },
    { value: 'mem', label: i18n.t('overview.memory') },
    { value: 'io', label: 'Disk I/O' },
    { value: 'elapsed', label: i18n.t('process.elapsed') },
  ] as const);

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
      if (procSort === 'elapsed') return (b.elapsed_s ?? -1) - (a.elapsed_s ?? -1);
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

<div class="view-stack">
  <SyncChart
    title={i18n.t('system.cpu_mem')}
    timestamps={ts}
    yMax={100}
    height={210}
    series={[
      {
        label: i18n.t('overview.cpu'),
        data: hist?.cpu ?? [],
        current: snap?.cpu.usage_pct,
        stroke: 'var(--chart-1)',
        fill: 'var(--chart-fill-1)',
        unit: '%',
      },
      {
        label: i18n.t('overview.memory'),
        data: hist?.mem_pct ?? [],
        current: snap?.memory.used_pct,
        stroke: 'var(--chart-2)',
        fill: 'var(--chart-fill-2)',
        unit: '%',
      },
    ]}
  />

  {#if snap}
    {@const cpu = snap.cpu}
    {@const mem = snap.memory}
    {@const cached = mem.cached_bytes + mem.buffers_bytes}
    <section class="card overflow-hidden">
      <div class="card-header">
        <div class="flex min-w-0 flex-wrap items-center gap-2.5">
          <Cpu size={16} class="shrink-0 text-[var(--ink-muted)]" aria-hidden="true" />
          <h3 class="min-w-0 wrap-anywhere">{cpu.model || i18n.t('overview.cpu')}</h3>
          <span class="num text-[12px] text-[var(--ink-muted)]">
            {cpu.physical_cores ? `${cpu.physical_cores}C / ` : ''}{cpu.cores}T
            {#if cpu.freq_mhz} · {(cpu.freq_mhz / 1000).toFixed(2)} GHz{/if}
            {#if cpu.temp_c != null} · {cpu.temp_c.toFixed(0)}°C{/if}
          </span>
        </div>
        {#if cpu.load1 != null}
          <span class="num text-[12px] text-[var(--ink-muted)]">
            {i18n.t('common.load')} {cpu.load1.toFixed(2)} / {cpu.load5?.toFixed(2) ?? '—'} / {cpu.load15?.toFixed(2) ?? '—'}
          </span>
        {/if}
      </div>

      <div class="resources num">
        {#if cpu.per_core.length}
          <ul class="cores" aria-label={i18n.lang === 'zh' ? '各核心占用率' : 'Per-core usage'}>
            {#each cpu.per_core as pct, idx}
              <li>
                <span class="text-[var(--ink-muted)]">C{idx}</span>
                <div class="meter" aria-hidden="true">
                  <div
                    style:background={pct >= 85 ? 'var(--crit-dot)' : pct >= 55 ? 'var(--warn-dot)' : 'var(--chart-1)'}
                    style:transform={`scaleX(${Math.min(100, pct) / 100})`}
                  ></div>
                </div>
                <span class="text-right">{pct.toFixed(0)}%</span>
              </li>
            {/each}
          </ul>
        {/if}

        <div class="memory">
          <div>
            <div class="memory-label">
              <strong>{i18n.t('overview.memory')}</strong>
              <span>{fmtBytes(mem.used_bytes)} / {fmtBytes(mem.total_bytes)}</span>
            </div>
            <div class="meter">
              <div style="width:{memBars.used}%;background:{memBars.used >= 72 ? sevColor(memBars.used) : 'var(--chart-2)'}"></div>
              {#if memBars.cache > 0}
                <div style="width:{memBars.cache}%;background:var(--chart-2);opacity:0.45"></div>
              {/if}
            </div>
            <div class="mt-1.5 flex flex-wrap justify-between gap-x-2 text-[12px] text-[var(--ink-muted)]">
              {#if cached > 0}<span>{i18n.lang === 'zh' ? '缓存' : 'Cache'} {fmtBytes(cached)}</span>{/if}
              <span>{i18n.t('common.free')} {fmtBytes(mem.available_bytes)}</span>
            </div>
          </div>

          <div>
            <div class="memory-label">
              <strong>Swap</strong>
              <span>
                {mem.swap_total_bytes > 0
                  ? `${fmtBytes(mem.swap_used_bytes)} / ${fmtBytes(mem.swap_total_bytes)} (${memBars.swap.toFixed(0)}%)`
                  : i18n.lang === 'zh' ? '未启用' : 'Disabled'}
              </span>
            </div>
            {#if mem.swap_total_bytes > 0}
              <div class="meter">
                <div style="width:{memBars.swap}%;background:var(--warn-dot)"></div>
              </div>
            {/if}
          </div>
        </div>
      </div>
    </section>

    <section class="card overflow-hidden">
      <div class="card-header">
        <div class="mr-auto flex items-center gap-2">
          <h3>{i18n.lang === 'zh' ? '活跃进程' : 'Active Processes'}</h3>
          <span class="tag tag-neutral num">{sortedProcs.length}</span>
        </div>
        <div class="panel-search">
          <GlassFilter
            bind:value={procSearch}
            placeholder={i18n.lang === 'zh' ? '搜索 PID、用户或命令…' : 'Search PID, user or command…'}
            label={i18n.lang === 'zh' ? '过滤进程' : 'Filter processes'}
          />
        </div>
        <GlassSegments label={i18n.lang === 'zh' ? '进程排序' : 'Sort processes'}
          options={sortOptions} value={procSort} onChange={(next) => (procSort = next)} size="sm" />
      </div>

      {#if !sortedProcs.length}
        <p class="px-5 py-8 text-center text-[13px] text-[var(--ink-muted)]">
          {#if snap.processes.length}
            {i18n.t('cmd.empty')}
          {:else}
            {i18n.lang === 'zh' ? '当前节点未上报进程' : 'No processes reported by this host'}
          {/if}
        </p>
      {:else}
        {@const rss = i18n.lang === 'zh' ? '常驻内存' : 'RSS'}
        {@const disk = i18n.lang === 'zh' ? '磁盘读 / 写' : 'Disk R / W'}
        <div class="max-h-[520px] overflow-auto">
          <table class="tbl num processes">
            <thead class="sticky top-0 bg-[var(--surface-muted)]">
              <tr>
                <th>{i18n.lang === 'zh' ? '进程 / 命令' : 'Process / Command'}</th>
                <th class="w-[80px]">PID</th>
                <th class="w-[13%]">{i18n.lang === 'zh' ? '用户' : 'User'}</th>
                <th class="w-[130px] text-right" aria-sort={procSort === 'elapsed' ? 'descending' : undefined}>{i18n.t('process.elapsed')}</th>
                <th class="w-[90px] text-right" aria-sort={procSort === 'cpu' ? 'descending' : undefined}>CPU</th>
                <th class="w-[150px] text-right" aria-sort={procSort === 'mem' ? 'descending' : undefined}>{rss}</th>
                <th class="w-[180px] text-right" aria-sort={procSort === 'io' ? 'descending' : undefined}>{disk}</th>
              </tr>
            </thead>
            <tbody>
              {#each sortedProcs as p (p.pid)}
                <tr>
                  <td class="truncate" title={p.cmd || p.name}>
                    <strong class="font-semibold">{p.name}</strong>
                    {#if p.cmd && p.cmd !== p.name}
                      <span class="mono ml-1.5 text-[12px] text-[var(--ink-muted)]">{p.cmd}</span>
                    {/if}
                  </td>
                  <td class="text-[var(--ink-muted)]"><span class="pid-prefix">#</span>{p.pid}</td>
                  <td class="truncate" title={p.user}>{p.user}</td>
                  <td class="mono whitespace-nowrap text-right" class:sorted={procSort === 'elapsed'} data-label={i18n.t('process.elapsed')}>
                    {fmtElapsed(p.elapsed_s)}
                  </td>
                  <td class="text-right" class:sorted={procSort === 'cpu'} data-label="CPU">{p.cpu_pct.toFixed(1)}%</td>
                  <td class="text-right" class:sorted={procSort === 'mem'} data-label={rss}>
                    {fmtBytes(p.rss_bytes)}
                    <span class="text-[12px] text-[var(--ink-muted)]">({p.mem_pct.toFixed(1)}%)</span>
                  </td>
                  <td class="text-right" class:sorted={procSort === 'io'} data-label={disk}>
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

<style>
  .resources {
    color: var(--ink-secondary);
    font-size: 12.5px;
  }

  .cores,
  .memory {
    display: grid;
    gap: 8px 18px;
    padding: 16px var(--panel-inset);
  }

  .cores {
    grid-template-columns: repeat(auto-fit, minmax(110px, 1fr));
    max-height: 250px;
    overflow: auto;
  }

  .cores li {
    display: grid;
    grid-template-columns: 3.5ch 1fr 4.7ch;
    align-items: center;
    gap: 6px;
    font-size: 12px;
  }

  .meter {
    display: flex;
    height: 6px;
    border-radius: 6px;
    background: var(--surface-hover);
    overflow: hidden;
  }

  .cores .meter div {
    width: 100%;
    transform-origin: left;
    transition: transform 210ms var(--ease-out);
  }

  .memory {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    row-gap: 15px;
    border-top: 1px solid var(--border);
  }

  .memory-label {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 4px 8px;
  }

  .memory-label strong {
    font-size: 13px;
    font-weight: 600;
    color: var(--ink);
  }

  .memory .meter { margin-top: 7px; }

  .processes {
    table-layout: fixed;
    color: var(--ink-secondary);
  }

  .processes th[aria-sort] { color: var(--accent); }
  .processes th[aria-sort]::after { content: ' ↓'; }
  .processes :is(strong, .sorted) { font-weight: 600; color: var(--ink); }
  .pid-prefix { display: none; }

  .memory:only-child { border: 0; }

  @container workspace (max-width: 560px) {
    .memory { grid-template-columns: minmax(0, 1fr); }
  }

  @container workspace (max-width: 900px) {
    .processes,
    .processes tbody { display: block; }

    .processes thead {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
    }

    .processes tbody tr {
      display: grid;
      grid-template-columns: 1.1fr 0.7fr 1.15fr 1.2fr;
      align-items: baseline;
      gap: 8px;
      padding: 12px var(--panel-inset);
    }

    .processes tbody tr + tr { border-top: 1px solid var(--border); }
    .processes tbody td { border: none; padding: 0; }
    .processes td:first-child { grid-column: 1 / -2; }
    .processes td:nth-child(2) { text-align: right; }
    .processes td:nth-child(3) { grid-column: 1 / -1; margin-top: -6px; color: var(--ink-muted); }
    .pid-prefix { display: inline; }
    .processes td[data-label] { text-align: start; overflow-wrap: anywhere; }
    .processes td[data-label]::before {
      content: attr(data-label);
      display: block;
      font-size: 12px;
      font-weight: 400;
      color: var(--ink-muted);
    }
  }

  @container workspace (max-width: 555px) {
    .processes tbody tr { grid-template-columns: 1fr 1fr; }
    .processes td:first-child { grid-column: 1 / -1; }
    .processes td:nth-child(2) { grid-area: 2 / 2; }
    .processes td:nth-child(3) { grid-area: 2 / 1; margin: 0; }
    .panel-search { order: 1; flex-basis: 100%; max-width: none; }
  }
</style>
