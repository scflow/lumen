<script lang="ts">
  import Sparkline from '../components/Sparkline.svelte';
  import SyncChart from '../components/SyncChart.svelte';
  import { fmtSpeed, sevColor } from '../format';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';

  let snap = $derived(store.snapshot);
  let hist = $derived(store.history);
  let ts = $derived(hist?.timestamps ?? []);

  let dioPhysicalOnly = $state(true);

  let dioDevices = $derived.by(() => {
    const all = snap?.disk_io.devices ?? [];
    if (!dioPhysicalOnly) return all;
    const phys = all.filter((d) => d.physical);
    return phys.length > 0 ? phys : all;
  });
</script>

<div class="space-y-4">
  <SyncChart
    title={i18n.t('system.disk_io')}
    subtitle={snap?.disk_io.sample_interval_s
      ? `${i18n.t('system.window')} ${snap.disk_io.sample_interval_s.toFixed(1)}s · ${i18n.t('system.sync_hint')}`
      : i18n.t('system.sync_hint')}
    timestamps={ts}
    height={210}
    series={[
      {
        label: i18n.t('common.read'),
        data: hist?.disk_read ?? [],
        stroke: '#0071e3',
        fill: 'rgba(0, 113, 227, 0.09)',
        unit: ' MB/s',
      },
      {
        label: i18n.t('common.write'),
        data: hist?.disk_write ?? [],
        stroke: '#ff9500',
        fill: 'rgba(255, 149, 0, 0.08)',
        unit: ' MB/s',
        dash: [4, 3],
      },
    ]}
  />

  <section class="card overflow-hidden">
    <div class="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border)] px-5 py-3">
      <div class="flex flex-wrap items-center gap-2.5">
        <h3 class="text-[13.5px] font-semibold">{i18n.t('system.devices')}</h3>
        {#if snap?.disk_io.available}
          <span class="num text-xs text-[var(--ink-muted)]">
            {i18n.t('common.read')} {fmtSpeed(snap.disk_io.total_read_mb_s)}
            · {i18n.t('common.write')} {fmtSpeed(snap.disk_io.total_write_mb_s)}
            {#if snap.disk_io.total_read_iops + snap.disk_io.total_write_iops > 0}
              · {Math.round(snap.disk_io.total_read_iops + snap.disk_io.total_write_iops)} IOPS
            {/if}
          </span>
        {/if}
      </div>
      <div class="seg-track">
        <button type="button" class="seg-btn" data-active={dioPhysicalOnly} onclick={() => (dioPhysicalOnly = true)}>
          {i18n.lang === 'zh' ? '仅物理盘' : 'Physical'}
        </button>
        <button type="button" class="seg-btn" data-active={!dioPhysicalOnly} onclick={() => (dioPhysicalOnly = false)}>
          {i18n.lang === 'zh' ? '全部块设备' : 'All Devices'}
        </button>
      </div>
    </div>

    {#if !snap?.disk_io.available}
      <p class="px-5 py-10 text-center text-xs text-[var(--ink-muted)]">
        {snap?.disk_io.warming_up ? i18n.t('system.warming') : i18n.t('system.no_disk_io')}
      </p>
    {:else}
      <div class="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3">
        {#each dioDevices as d}
          {@const devHist = hist?.disk_devices[d.device]}
          <div class="border-b border-r border-[var(--border)] p-4">
            <div class="flex items-center justify-between">
              <div class="flex items-center gap-1.5">
                <span class="mono text-[13px] font-semibold">{d.device}</span>
                {#if !d.physical}
                  <span class="tag tag-neutral">part</span>
                {/if}
              </div>
              {#if d.util_pct != null}
                <span class="tag tag-neutral num">{d.util_pct.toFixed(1)}% {i18n.t('system.util')}</span>
              {/if}
            </div>
            {#if d.util_pct != null}
              <div class="mt-2 h-[4px] overflow-hidden rounded-full bg-[var(--surface-hover)]">
                <div
                  class="h-full rounded-full"
                  style="width:{Math.min(100, d.util_pct)}%;background:{sevColor(d.util_pct)}"
                ></div>
              </div>
            {/if}
            <div class="num mt-3 grid grid-cols-2 gap-y-2 text-xs">
              <div>
                <div class="text-[10.5px] text-[var(--ink-muted)]">{i18n.t('common.read')}</div>
                <div class="font-semibold">{fmtSpeed(d.read_mb_s)}</div>
              </div>
              <div>
                <div class="text-[10.5px] text-[var(--ink-muted)]">{i18n.t('common.write')}</div>
                <div class="font-semibold">{fmtSpeed(d.write_mb_s)}</div>
              </div>
              <div>
                <div class="text-[10.5px] text-[var(--ink-muted)]">IOPS (R / W)</div>
                <div class="text-[var(--ink-secondary)]">
                  {d.read_iops != null ? `${Math.round(d.read_iops)} / ${Math.round(d.write_iops ?? 0)}` : '—'}
                </div>
              </div>
              <div>
                <div class="text-[10.5px] text-[var(--ink-muted)]">
                  {i18n.lang === 'zh' ? '延迟 (读 / 写)' : 'Latency (R / W)'}
                </div>
                <div class="text-[var(--ink-secondary)]">
                  {d.read_lat_ms != null ? `${d.read_lat_ms.toFixed(2)}` : '—'} / {d.write_lat_ms != null ? `${d.write_lat_ms.toFixed(2)} ms` : '—'}
                </div>
              </div>
            </div>
            {#if devHist}
              <div class="mt-3">
                <Sparkline
                  primary={devHist.read_mb_s}
                  secondary={devHist.write_mb_s}
                  colorA="var(--chart-1)"
                  colorB="var(--chart-4)"
                  height={32}
                />
              </div>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </section>
</div>
