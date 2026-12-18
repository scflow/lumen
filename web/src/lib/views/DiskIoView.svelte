<script lang="ts">
  import { HardDrive } from 'lucide-svelte';
  import Sparkline from '../components/Sparkline.svelte';
  import SyncChart from '../components/SyncChart.svelte';
  import { fmtElapsed, fmtSpeed, sevColor } from '../format';
  import { i18n } from '../i18n.svelte';
  import GlassSegments from '../liquid-glass/GlassSegments.svelte';
  import { store } from '../store.svelte';

  let io = $derived(store.snapshot?.disk_io);
  let hist = $derived(store.history);
  let deviceOptions = $derived([
    { value: 'physical', label: i18n.lang === 'zh' ? '仅物理盘' : 'Physical' },
    { value: 'all', label: i18n.lang === 'zh' ? '全部块设备' : 'All devices' },
  ] as const);
  let physicalOnly = $state(true);
  let physical = $derived(io?.devices.filter((d) => d.physical) ?? []);
  let showPhysical = $derived(physicalOnly && physical.length > 0);
  let devices = $derived(showPhysical ? physical : (io?.devices ?? []));

  // Without /proc/diskstats the collector reports a single process aggregate.
  let hostIO = $derived(io?.devices.length === 1 && io.devices[0].device === 'host-io');
  let order = $state<'total' | 'read' | 'write'>('total');
  let sortOptions = $derived([
    { value: 'total', label: i18n.t('common.total') },
    { value: 'read', label: i18n.t('common.read') },
    { value: 'write', label: i18n.t('common.write') },
  ] as const);
  let processes = $derived.by(() => {
    const rows = (store.snapshot?.processes ?? []).map((p) => {
      const read = p.disk_read_b_s;
      const write = p.disk_write_b_s;
      return { name: p.name, pid: p.pid, elapsed: p.elapsed_s, read, write, total: (read ?? 0) + (write ?? 0) };
    });
    return rows.sort((a, b) => (b[order] ?? -1) - (a[order] ?? -1));
  });
  let peak = $derived(Math.max(1, ...processes.map((p) => Math.max(p.read ?? 0, p.write ?? 0))));
</script>

{#snippet processRate(value: number | null, color: string)}
  <div class="process-rate">
    <div class="rate-track" aria-hidden="true">
      <div style:width={`${((value ?? 0) / peak) * 100}%`} style:background={color}></div>
    </div>
    <span>{value == null ? '—' : fmtSpeed(value / 1_048_576)}</span>
  </div>
{/snippet}

<div class="view-stack">
  <SyncChart
    title={hostIO ? (i18n.lang === 'zh' ? '进程读写总速率' : 'Total Process I/O') : i18n.t('system.disk_io')}
    subtitle={io?.sample_interval_s ? `${i18n.t('system.window')} ${io.sample_interval_s.toFixed(1)} s` : ''}
    timestamps={hist?.timestamps ?? []}
    height={210}
    series={[
      {
        label: i18n.t('common.read'),
        data: hist?.disk_read ?? [],
        current: io?.available ? io.total_read_mb_s : null,
        stroke: 'var(--chart-1)',
        fill: 'var(--chart-fill-1)',
        unit: ' MB/s',
      },
      {
        label: i18n.t('common.write'),
        data: hist?.disk_write ?? [],
        current: io?.available ? io.total_write_mb_s : null,
        stroke: 'var(--chart-4)',
        fill: 'var(--chart-fill-4)',
        unit: ' MB/s',
        dash: [4, 3],
      },
    ]}
  />

  {#if hostIO}
    <section class="card overflow-hidden">
      <div class="card-header">
        <div class="flex items-center gap-2">
          <h3>{i18n.lang === 'zh' ? '活跃进程读写' : 'Active Process I/O'}</h3>
          <span class="tag tag-neutral num">{processes.length}</span>
        </div>
        <GlassSegments label={i18n.lang === 'zh' ? '进程排序' : 'Sort processes'} options={sortOptions}
          value={order} onChange={(next) => (order = next)} size="sm" />
      </div>
      {#if processes.length}
        <table class="tbl num table-fixed">
          <thead>
            <tr>
              <th>{i18n.lang === 'zh' ? '进程 / PID' : 'Process / PID'}</th>
              <th class="text-right">{i18n.t('process.elapsed')}</th>
              <th class="text-right">{i18n.t('common.read')}</th>
              <th class="text-right">{i18n.t('common.write')}</th>
            </tr>
          </thead>
          <tbody>
            {#each processes as p (p.pid)}
              <tr>
                <td title={p.name}>
                  <div class="flex flex-wrap items-center gap-x-2">
                    <span class="truncate font-medium">{p.name}</span>
                    <span class="text-[12px] text-[var(--ink-muted)]">#{p.pid}</span>
                  </div>
                </td>
                <td class="mono text-right">{fmtElapsed(p.elapsed)}</td>
                <td>{@render processRate(p.read, 'var(--chart-1)')}</td>
                <td>{@render processRate(p.write, 'var(--chart-4)')}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      {:else}
        <p class="py-8 text-center text-[13px] text-[var(--ink-muted)]">
          {i18n.lang === 'zh' ? '当前节点未上报进程' : 'No processes reported by this host'}
        </p>
      {/if}
    </section>
  {:else}
    <section class="card overflow-hidden">
      <div class="card-header">
        <div class="flex flex-wrap items-center gap-2">
          <h3>{i18n.t('system.devices')}</h3>
          {#if io?.available}
            <span class="tag tag-neutral num">{devices.length}</span>
            {#if io.total_read_iops + io.total_write_iops > 0}
              <span class="num text-[12px] text-[var(--ink-muted)]">
                {i18n.t('common.total')} {Math.round(io.total_read_iops + io.total_write_iops)} IOPS
              </span>
            {/if}
          {/if}
        </div>
        {#if physical.length > 0}
          <GlassSegments label={i18n.lang === 'zh' ? '设备筛选' : 'Filter devices'} options={deviceOptions}
            value={showPhysical ? 'physical' : 'all'} onChange={(next) => (physicalOnly = next === 'physical')} size="sm" />
        {/if}
      </div>

      {#if !io?.available || devices.length === 0}
        <p class="flex items-center justify-center gap-2 px-5 py-10 text-[13px] text-[var(--ink-muted)]">
          <HardDrive size={17} aria-hidden="true" />
          {!io ? i18n.t('common.collecting') : io.warming_up ? i18n.t('system.warming') : i18n.t('system.no_disk_io')}
        </p>
      {:else}
        <ul class="divide-y divide-[var(--border)]">
          {#each devices as d}
            {@const trend = hist?.disk_devices[d.device]}
            <li class="device-row num">
              <div class="device-name min-w-0">
                <div class="flex items-center gap-2">
                  <HardDrive class="shrink-0 text-[var(--ink-muted)]" size={16} aria-hidden="true" />
                  <span class="truncate text-[14px] font-semibold" title={d.device}>{d.device}</span>
                  {#if !d.physical}
                    <span class="tag tag-neutral">{i18n.lang === 'zh' ? '逻辑设备' : 'Logical'}</span>
                  {/if}
                </div>
                {#if d.util_pct != null}
                  <div class="mt-2 flex items-center gap-2 text-[12px] text-[var(--ink-secondary)]">
                    <div class="h-[5px] flex-1 overflow-hidden rounded-full bg-[var(--surface-hover)]">
                      <div class="h-full rounded-full" style="width:{Math.min(100, d.util_pct)}%;background:{sevColor(d.util_pct)}"></div>
                    </div>
                    <span>{d.util_pct.toFixed(1)}% {i18n.t('system.util')}</span>
                  </div>
                {/if}
              </div>
              <dl class="rates">
                <div>
                  <dt><span style="background:var(--chart-1)"></span>{i18n.t('common.read')}</dt>
                  <dd>{fmtSpeed(d.read_mb_s)}</dd>
                </div>
                <div>
                  <dt><span style="background:var(--chart-4)"></span>{i18n.t('common.write')}</dt>
                  <dd>{fmtSpeed(d.write_mb_s)}</dd>
                </div>
                <div>
                  <dt>IOPS {i18n.lang === 'zh' ? '读 / 写' : 'R / W'}</dt>
                  <dd>{d.read_iops?.toFixed(0) ?? '—'} / {d.write_iops?.toFixed(0) ?? '—'}</dd>
                </div>
                <div>
                  <dt>{i18n.lang === 'zh' ? '延迟 读 / 写' : 'Latency R / W'} (ms)</dt>
                  <dd>{d.read_lat_ms?.toFixed(2) ?? '—'} / {d.write_lat_ms?.toFixed(2) ?? '—'}</dd>
                </div>
              </dl>
              {#if trend}
                <div class="device-trend min-w-0" aria-hidden="true">
                  <Sparkline primary={trend.read_mb_s} secondary={trend.write_mb_s} height={44} />
                </div>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  {/if}
</div>

<style>
  .process-rate {
    display: flex;
    align-items: center;
    justify-content: end;
    gap: 12px;
    text-align: end;
  }

  .rate-track {
    flex: 1;
    height: 5px;
    overflow: hidden;
    background: var(--surface-hover);
    border-radius: 5px;
  }

  .rate-track div { height: 100%; }
  .process-rate span { min-width: 84px; }

  @container workspace (max-width: 550px) {
    .rate-track { display: none; }
    .process-rate span { min-width: 0; }
    .tbl :is(th, td) { padding-inline: 6px; }
  }

  .device-row {
    display: grid;
    grid-template-columns: minmax(170px, 1.25fr) minmax(0, 3fr);
    align-items: center;
    gap: 14px clamp(18px, 2.5cqw, 42px);
    padding: 20px var(--panel-inset);
  }

  .device-row:has(.device-trend) {
    grid-template-columns: minmax(170px, 1.25fr) minmax(0, 3fr) minmax(130px, 1fr);
  }

  .rates {
    display: grid;
    grid-template-columns: 1fr 1fr 1.1fr 1.25fr;
    gap: 12px;
    overflow-wrap: anywhere;
  }

  dt {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--ink-muted);
  }

  dt span {
    width: 7px;
    height: 7px;
    flex-shrink: 0;
    border-radius: 50%;
  }

  dd {
    margin-top: 3px;
    font-size: 14px;
    font-weight: 550;
  }

  @container workspace (max-width: 920px) {
    .device-row,
    .device-row:has(.device-trend) {
      grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    }

    .device-trend {
      grid-area: 1 / 2;
    }

    .rates,
    .device-name:only-of-type {
      grid-column: 1 / -1;
    }
  }

  @container workspace (max-width: 520px) {
    .device-row,
    .device-row:has(.device-trend) {
      grid-template-columns: minmax(0, 1fr);
    }

    .device-trend { grid-area: auto; }
    .rates { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  }
</style>
