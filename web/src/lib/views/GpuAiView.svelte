<script lang="ts">
  import { Activity, ChevronRight, Cpu, Eye, EyeOff, MemoryStick, Thermometer, Zap } from 'lucide-svelte';
  import GpuDetailDrawer from '../components/GpuDetailDrawer.svelte';
  import GpuFallbackPanel from '../components/GpuFallbackPanel.svelte';
  import PlatformGpuPanel from '../components/PlatformGpuPanel.svelte';
  import MiniMetricSpark from '../components/MiniMetricSpark.svelte';
  import StackedAreaChart from '../components/StackedAreaChart.svelte';
  import SyncChart from '../components/SyncChart.svelte';
  import { fmtElapsed, fmtVram, gpuServiceLabel } from '../format';
  import { i18n } from '../i18n.svelte';
  import GlassSegments from '../liquid-glass/GlassSegments.svelte';
  import GlassSelect from '../liquid-glass/GlassSelect.svelte';
  import { store } from '../store.svelte';
  import type { GpuDevice } from '../types';

  // Crisp restrained palette for multi-GPU & per-service stacked charts
  const GPU_PALETTE = [
    '#3b82f6',
    '#f59e0b',
    '#10b981',
    '#8b5cf6',
    '#06b6d4',
    '#ec4899',
    '#84cc16',
    '#f97316',
  ];

  const SVC_PALETTE = [
    '#c06c9b',
    '#4f81c7',
    '#52a878',
    '#d99043',
    '#876ec4',
    '#3aa6b9',
    '#d46a6a',
    '#7ea84a',
    '#b57c52',
    '#6678b5',
    '#459e8d',
    '#c48a3b',
    '#9a68b0',
    '#5896b8',
    '#b86578',
    '#6c9c6b',
  ];

  let snap = $derived(store.snapshot);
  let hist = $derived(store.history);
  let ts = $derived(hist?.timestamps ?? []);
  let gpus = $derived(snap?.gpus ?? []);

  let cardMode = $state<'by_gpu' | 'by_metric'>('by_gpu');
  let inspectedGpuIndex = $state<number | null>(null);
  let procGpuFilter = $state<string>('all');
  let hideWddmZero = $state(true);
  let cardOptions = $derived([
    { value: 'by_gpu', label: i18n.lang === 'zh' ? '按显卡' : 'By GPU' },
    { value: 'by_metric', label: i18n.lang === 'zh' ? '按指标' : 'By metric' },
  ] as const);
  let gpuOptions = $derived([
    { value: 'all', label: i18n.t('containers.all') },
    ...gpus.map((gpu) => ({ value: String(gpu.index), label: `GPU ${gpu.index}` })),
  ]);

  $effect(() => {
    // Reset drawer/filter when switching host if selected GPU index no longer exists
    if (inspectedGpuIndex != null && !gpus.some((g) => g.index === inspectedGpuIndex)) {
      inspectedGpuIndex = null;
    }
    if (procGpuFilter !== 'all' && !gpus.some((g) => String(g.index) === procGpuFilter)) {
      procGpuFilter = 'all';
    }
  });

  // ── Host-level GPU Overview Aggregates ───────────────────────────────────

  function mean(samples: (number | null)[]) {
    const values = samples.filter((value): value is number => value != null);
    return values.length ? values.reduce((sum, v) => sum + v, 0) / values.length : null;
  }

  // The Hub's aggregate gpu_util is the maximum, not the mean shown here.
  let meanUtilHistory = $derived.by(() => {
    const devices = Object.values(hist?.gpu_series ?? {});
    return ts.map((_, i) => mean(devices.map(gpu => gpu.util_pct[i] ?? null)));
  });

  let overview = $derived.by(() => {
    const count = gpus.length;
    if (count === 0) return null;

    const avgUtil = mean(gpus.map((g) => g.util_pct));
    const busyCount = gpus.filter(g => gpuState(g) === 'busy').length;

    const totVramUsedMb = gpus.reduce((s, g) => s + g.vram_used_mb, 0);
    const totVramCapMb = gpus.reduce((s, g) => s + g.vram_total_mb, 0);
    const vramPct = totVramCapMb > 0 ? (totVramUsedMb / totVramCapMb) * 100 : 0;

    const totPowerW = gpus.reduce((s, g) => s + (g.power_w ?? 0), 0);
    const totLimitW = gpus.reduce((s, g) => s + (g.power_limit_w ?? 0), 0);
    const powerPct = totLimitW > 0 ? (totPowerW / totLimitW) * 100 : 0;

    const temps = gpus.map((g) => g.temp_c).filter((v): v is number => v != null);
    const maxTemp = temps.length ? Math.max(...temps) : null;
    const hotCount = temps.filter((t) => t >= 80).length;
    const throttledCount = gpus.filter((g) => g.throttle_reasons.length > 0).length;

    const memUtils = gpus.map((g) => g.mem_util_pct).filter((v): v is number => v != null);
    const avgMemUtil = memUtils.length
      ? memUtils.reduce((a, b) => a + b, 0) / memUtils.length
      : null;

    const clocks = gpus.map((g) => g.clock_mhz).filter((v): v is number => v != null);
    const maxClock = clocks.length ? Math.max(...clocks) : null;

    const memClocks = gpus.map((g) => g.mem_clock_mhz).filter((v): v is number => v != null);
    const maxMemClock = memClocks.length ? Math.max(...memClocks) : null;

    // Lowest P-state number = highest active performance state (e.g. P0 beats P8)
    const pstates = gpus
      .map((g) => g.pstate)
      .filter((p): p is string => Boolean(p))
      .sort((a, b) => {
        const na = parseInt(a.replace(/\D/g, ''), 10);
        const nb = parseInt(b.replace(/\D/g, ''), 10);
        return (Number.isNaN(na) ? 99 : na) - (Number.isNaN(nb) ? 99 : nb);
      });

    const first = gpus[0];
    const allSameModel = gpus.every((g) => g.name === first.name);
    const modelLabel = allSameModel ? `${count}× ${first.name}` : `${count}× GPU`;

    return {
      count,
      modelLabel,
      driver: first.driver_version,
      pcie:
        first.pcie_gen && first.pcie_width
          ? `Gen${first.pcie_gen} ×${first.pcie_width}`
          : null,
      avgUtil,
      busyCount,
      totVramUsedMb,
      totVramCapMb,
      totVramUsedGb: totVramUsedMb / 1024,
      totVramCapGb: totVramCapMb / 1024,
      vramPct,
      totPowerW: gpus.some(g => g.power_w != null) ? totPowerW : null,
      totLimitW,
      powerPct,
      maxTemp,
      hotCount,
      throttledCount,
      avgMemUtil,
      maxClock,
      maxMemClock,
      bestPstate: pstates[0] ?? null,
    };
  });

  // ── Shared Scales Across All GPU Cards (Small-Multiples Invariant) ───────

  let sharedScales = $derived.by(() => {
    let maxTemp = 88;
    let maxPower = 150;
    let maxClock = 1500;

    for (const g of gpus) {
      if (g.temp_c != null) maxTemp = Math.max(maxTemp, g.temp_c + 6);
      if (g.power_limit_w != null) maxPower = Math.max(maxPower, g.power_limit_w);
      else if (g.power_w != null) maxPower = Math.max(maxPower, g.power_w * 1.2);
      if (g.max_clock_mhz != null) maxClock = Math.max(maxClock, g.max_clock_mhz);
      else if (g.clock_mhz != null) maxClock = Math.max(maxClock, g.clock_mhz * 1.1);

      const s = hist?.gpu_series?.[String(g.index)];
      if (s) {
        for (const v of s.temp_c) if (v != null && v > maxTemp) maxTemp = v + 4;
        for (const v of s.power_w) if (v != null && v > maxPower) maxPower = v * 1.05;
        for (const v of s.clock_mhz ?? []) if (v != null && v > maxClock) maxClock = v * 1.05;
      }
    }

    return { maxTemp, maxPower, maxClock };
  });

  function gpuState(g: GpuDevice): 'throttled' | 'busy' | 'idle' {
    if (g.throttle_reasons.length > 0) return 'throttled';
    if ((g.util_pct ?? 0) >= 10) return 'busy';
    return 'idle';
  }

  function sparkColor(metric: 'util' | 'vram' | 'temp' | 'power' | 'clock' | 'fan', val: number | null, limit?: number | null): string {
    if (val == null) return 'var(--ink-muted)';
    if (metric === 'temp') {
      if (val >= 82) return 'var(--crit)';
      if (val >= 72) return 'var(--warn)';
      return 'var(--chart-4)';
    }
    if (metric === 'util') {
      if (val >= 85) return 'var(--warn)';
      return 'var(--chart-1)';
    }
    if (metric === 'vram') {
      if (val >= 90) return 'var(--crit)';
      if (val >= 75) return 'var(--warn)';
      return 'var(--chart-2)';
    }
    if (metric === 'power' && limit && limit > 0) {
      const ratio = (val / limit) * 100;
      if (ratio >= 92) return 'var(--warn)';
      return 'var(--chart-3)';
    }
    return 'var(--chart-3)';
  }

  function cardWorkloads(g: GpuDevice) {
    const map = new Map<string, { label: string; mb: number; isContainer: boolean }>();
    let wddmZero = 0;
    for (const p of g.processes) {
      if (p.used_vram_mb <= 0) {
        wddmZero++;
        continue;
      }
      const label = gpuServiceLabel(p);
      const prev = map.get(label);
      if (prev) {
        prev.mb += p.used_vram_mb;
      } else {
        map.set(label, { label, mb: p.used_vram_mb, isContainer: Boolean(p.container) });
      }
    }
    const sorted = [...map.values()].sort((a, b) => b.mb - a.mb);
    return { top: sorted[0] ?? null, extraCount: Math.max(0, sorted.length - 1), wddmZero };
  }

  // ── Stacked Per-GPU VRAM + Hottest Temp Chart Inputs ─────────────────────

  let stackedGpuItems = $derived(
    gpus.map((g, i) => ({
      key: `gpu-${g.index}`,
      label: `GPU ${g.index} VRAM`,
      data: hist?.gpu_series?.[String(g.index)]?.vram_used_gb ?? [],
      color: GPU_PALETTE[i % GPU_PALETTE.length],
    })),
  );

  // ── Stacked Per-Service VRAM Over Time Chart Inputs ──────────────────────

  let stackedServiceItems = $derived.by(() => {
    const svcs = hist?.gpu_services ?? {};
    const entries = Object.entries(svcs)
      .map(([name, arr]) => ({
        name,
        arr,
        total: arr.reduce<number>((acc, v) => acc + (v ?? 0), 0),
      }))
      .filter((e) => e.total > 0)
      .sort((a, b) => b.total - a.total);

    return entries.map((e, i) => ({
      key: e.name,
      label: e.name,
      data: e.arr,
      color: SVC_PALETTE[i % SVC_PALETTE.length],
    }));
  });

  // ── Combined Active Processes Table (All GPUs) ───────────────────────────

  let allProcs = $derived.by(() => {
    const rows: {
      gpuIndex: number;
      gpuTotalMb: number;
      pid: number;
      elapsed: number | null | undefined;
      service: string;
      isContainer: boolean;
      kind: string;
      name: string;
      usedMb: number;
    }[] = [];
    for (const g of gpus) {
      if (procGpuFilter !== 'all' && String(g.index) !== procGpuFilter) continue;
      for (const p of g.processes) {
        rows.push({
          gpuIndex: g.index,
          gpuTotalMb: g.vram_total_mb,
          pid: p.pid,
          elapsed: p.elapsed_s,
          service: gpuServiceLabel(p),
          isContainer: Boolean(p.container),
          kind: p.kind ?? 'compute',
          name: p.name,
          usedMb: p.used_vram_mb,
        });
      }
    }
    rows.sort((a, b) => b.usedMb - a.usedMb || a.gpuIndex - b.gpuIndex);
    return rows;
  });

  let wddmZeroTotal = $derived(allProcs.filter((r) => r.usedMb <= 0).length);
  let visibleAllProcs = $derived(
    allProcs.filter((r) => !(hideWddmZero && r.usedMb <= 0)),
  );
</script>

<div class="view-stack">
  {#each snap?.platform_gpus ?? [] as gpu (gpu.id)}
    <PlatformGpuPanel {gpu} />
  {/each}
  {#if snap?.gpu_fallback && !overview}
    {#key snap.host_id}
      <GpuFallbackPanel fallback={snap.gpu_fallback} detailed />
    {/key}
  {:else if !snap || (!overview && !snap.platform_gpus?.length)}
    <div class="card flex min-h-56 flex-col items-center justify-center gap-3 p-6 text-center text-[var(--ink-muted)]">
      <Cpu size={32} strokeWidth={1.4} />
      {i18n.t(!snap ? 'common.collecting' : snap.collection_issues?.some(i => i.source === 'gpu' || i.source === 'partial') ? 'probe.empty' : 'overview.no_gpu')}
    </div>
  {:else if overview}
    <section class="card overflow-hidden">
      <div class="card-header">
        <h2 class="min-w-0 [overflow-wrap:anywhere]">{overview.modelLabel}</h2>
        <div class="num flex flex-wrap items-center gap-4 text-xs text-[var(--ink-muted)]">
          {#if snap.gpu_fallback?.kind === 'matched_nvml'}
            <span class="tag tag-warn">{i18n.t('gpu.compatible')} {overview.driver ?? ''}</span>
            {#if snap.gpu_fallback.source === 'private'}
              <span>{i18n.t('gpu.nvml_private')}</span>
            {:else if snap.gpu_fallback.source === 'temporary'}
              <span>{i18n.t('gpu.nvml_temporary')}</span>
            {:else if snap.gpu_fallback.source === 'system'}
              <span>{i18n.t('gpu.nvml_system')}</span>
            {/if}
            {#if snap.gpu_fallback.library_version}
              <span>{i18n.t('gpu.default_nvml')} {snap.gpu_fallback.library_version}</span>
            {/if}
          {:else if overview.driver}<span>NVML {overview.driver}</span>{/if}
          {#if overview.pcie}<span>PCIe {overview.pcie}</span>{/if}
        </div>
      </div>

      <div class="readout-grid">
        <div class="readout" style="--metric-color:var(--chart-1)">
          <div class="metric-label"><Activity size={16} />{i18n.lang === 'zh' ? '平均利用率' : 'Mean utilization'}</div>
          <div class="metric-value">{overview.avgUtil?.toFixed(0) ?? '—'}<small>%</small></div>
          <MiniMetricSpark data={meanUtilHistory} stroke="var(--chart-1)" fillOpacity={0.26} height={40} />
          <div class="metric-caption">
            {i18n.lang === 'zh' ? `${overview.count} 张显卡中 ${overview.busyCount} 张忙碌` : `${overview.busyCount} of ${overview.count} GPUs busy`}
          </div>
        </div>
        <div class="readout" style="--metric-color:var(--chart-2)">
          <div class="metric-label"><MemoryStick size={16} />{i18n.lang === 'zh' ? '已用显存' : 'VRAM in use'}</div>
          <div class="metric-value">{overview.totVramUsedGb.toFixed(1)}<small>GB</small></div>
          <MiniMetricSpark data={hist?.vram_used_gb ?? []} yMax={overview.totVramCapGb}
            stroke="var(--chart-2)" fillOpacity={0.24} height={40} />
          <div class="metric-caption">
            {i18n.t('common.total')} {overview.totVramCapGb.toFixed(0)} GB · {overview.vramPct.toFixed(0)}%
          </div>
        </div>
        <div class="readout" style="--metric-color:var(--chart-3)">
          <div class="metric-label"><Zap size={16} />{i18n.lang === 'zh' ? '总功耗' : 'Total power'}</div>
          <div class="metric-value">{overview.totPowerW?.toFixed(0) ?? '—'}<small>W</small></div>
          <MiniMetricSpark data={hist?.gpu_power ?? []} yMax={Math.max(100, overview.totLimitW)}
            stroke="var(--chart-3)" fillOpacity={0.25} height={40} />
          <div class="metric-caption">
            {#if overview.totLimitW > 0 && overview.totPowerW != null}
              {i18n.lang === 'zh' ? '上限' : 'Limit'} {overview.totLimitW.toFixed(0)} W · {overview.powerPct.toFixed(0)}%
            {:else}—{/if}
          </div>
        </div>
        <div class="readout" style="--metric-color:var(--chart-4)">
          <div class="metric-label"><Thermometer size={16} />{i18n.lang === 'zh' ? '最高温度' : 'Peak temperature'}</div>
          <div class="metric-value" class:hot={overview.hotCount > 0}>{overview.maxTemp?.toFixed(0) ?? '—'}<small>°C</small></div>
          <MiniMetricSpark data={hist?.gpu_temp ?? []} yMin={20} yMax={sharedScales.maxTemp}
            stroke={overview.hotCount ? 'var(--crit)' : 'var(--chart-4)'} fillOpacity={0.24} height={40} />
          <div class="metric-caption" class:hot={overview.throttledCount > 0 || overview.hotCount > 0}>
            {#if overview.throttledCount}
              {i18n.lang === 'zh' ? `${overview.throttledCount} 张显卡降频` : `${overview.throttledCount} throttled`}
            {:else if overview.maxTemp == null}—
            {:else if overview.hotCount}
              {i18n.lang === 'zh' ? `${overview.hotCount} 张显卡 ≥ 80 °C` : `${overview.hotCount} GPUs ≥ 80 °C`}
            {:else}
              {i18n.lang === 'zh' ? '未检测到降频' : 'No throttling'}
            {/if}
          </div>
        </div>
      </div>
      <dl class="gpu-specs num">
        <div><dt>{i18n.lang === 'zh' ? '显存带宽利用率' : 'Memory controller'}</dt><dd>{overview.avgMemUtil != null ? `${overview.avgMemUtil.toFixed(0)}%` : '—'}</dd></div>
        <div><dt>{i18n.lang === 'zh' ? '峰值核心频率' : 'Peak core clock'}</dt><dd>{overview.maxClock != null ? `${overview.maxClock} MHz` : '—'}</dd></div>
        <div><dt>{i18n.lang === 'zh' ? '显存频率' : 'Memory clock'}</dt><dd>{overview.maxMemClock != null ? `${overview.maxMemClock} MHz` : '—'}</dd></div>
        <div><dt>{i18n.lang === 'zh' ? '性能状态' : 'Performance state'}</dt><dd>{overview.bestPstate ?? '—'}</dd></div>
        <div><dt>{i18n.t('gpu.processes')}</dt><dd>{gpus.reduce((n, g) => n + g.processes.length, 0)}</dd></div>
      </dl>
    </section>

    <section>
      <div class="gpu-group-title">
        <h3>{i18n.lang === 'zh' ? '显卡监控' : 'GPU telemetry'}</h3>
        <GlassSegments label={i18n.lang === 'zh' ? '显卡视图' : 'GPU layout'} options={cardOptions}
          value={cardMode} onChange={(next) => (cardMode = next)} size="sm" />
      </div>
      {#if cardMode === 'by_gpu'}
          <div class="gpu-grid">
            {#each gpus as g}
              {@const gs = hist?.gpu_series?.[String(g.index)]}
              {@const state = gpuState(g)}
              {@const vramPct = g.vram_total_mb > 0 ? (g.vram_used_mb / g.vram_total_mb) * 100 : 0}
              {@const vramPctSeries = (gs?.vram_used_gb ?? []).map((gb) =>
                gb == null || g.vram_total_mb <= 0 ? null : (gb * 1024 * 100) / g.vram_total_mb,
              )}
              {@const hasFan = g.fan_pct != null || (gs?.fan_pct ?? []).some((v) => v != null)}
              {@const wl = cardWorkloads(g)}

              <button
                type="button"
                onclick={() => (inspectedGpuIndex = g.index)}
                class="card card-clickable group gpu-device"
                title={i18n.lang === 'zh' ? `查看 GPU ${g.index} 详情` : `Inspect GPU ${g.index}`}
              >
                <div class="flex items-center gap-2.5">
                  <span class="shrink-0 text-[15px] font-semibold">GPU {g.index}</span>
                  <span class="truncate text-[12.5px] text-[var(--ink-muted)]" title={g.name}>{g.name}</span>
                  <span class="ml-auto shrink-0 text-xs" class:hot={state === 'throttled'}
                    style:color={state === 'busy' ? 'var(--ok)' : state === 'idle' ? 'var(--ink-muted)' : undefined}>
                    {state === 'throttled' ? (i18n.lang === 'zh' ? '降频' : 'Throttled') :
                      state === 'busy' ? (i18n.lang === 'zh' ? '忙碌' : 'Busy') : (i18n.lang === 'zh' ? '空闲' : 'Idle')}
                  </span>
                  <ChevronRight size={15} class="shrink-0 text-[var(--ink-muted)] group-hover:text-[var(--accent)]" />
                </div>
                <!-- 6 Aligned Small-Multiples Rows (shared scales across all GPUs) -->
                <div class="sensor-grid">
                  <!-- Row 1: Utilization -->
                  <div class="sensor">
                    <span class="text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '利用率' : 'Util'}</span>
                    <MiniMetricSpark
                      data={gs?.util_pct ?? (g.util_pct != null ? [g.util_pct] : [])}
                      yMin={0}
                      yMax={100}
                      stroke={sparkColor('util', g.util_pct)}
                      height={21}
                    />
                    <span class="num text-[var(--ink)]">
                      {g.util_pct != null ? `${g.util_pct.toFixed(0)}%` : '—'}
                    </span>
                  </div>

                  <!-- Row 2: VRAM % -->
                  <div
                    class="sensor"
                    title={`${fmtVram(g.vram_used_mb)} / ${fmtVram(g.vram_total_mb)}`}
                  >
                    <span class="text-[var(--ink-muted)]">VRAM</span>
                    <MiniMetricSpark
                      data={vramPctSeries.length ? vramPctSeries : [vramPct]}
                      yMin={0}
                      yMax={100}
                      stroke={sparkColor('vram', vramPct)}
                      height={21}
                    />
                    <span class="num text-[var(--ink)]">
                      {vramPct.toFixed(0)}%
                    </span>
                  </div>

                  <!-- Row 3: Temp (with throttle shading) -->
                  <div class="sensor">
                    <span class="text-[var(--ink-muted)]">{i18n.t('gpu.temp')}</span>
                    <MiniMetricSpark
                      data={gs?.temp_c ?? (g.temp_c != null ? [g.temp_c] : [])}
                      throttled={gs?.throttled ?? []}
                      yMin={20}
                      yMax={sharedScales.maxTemp}
                      stroke={sparkColor('temp', g.temp_c)}
                      height={21}
                    />
                    <span class="num text-[var(--ink)]">
                      {g.temp_c != null ? `${g.temp_c.toFixed(0)}°` : '—'}
                    </span>
                  </div>

                  <!-- Row 4: Fan -->
                  <div class="sensor">
                    <span class="text-[var(--ink-muted)]">{i18n.t('gpu.fan')}</span>
                    <MiniMetricSpark
                      data={gs?.fan_pct ?? (g.fan_pct != null ? [g.fan_pct] : [])}
                      yMin={0}
                      yMax={100}
                      stroke="var(--chart-6)"
                      height={21}
                      reported={hasFan}
                      unreportedLabel={i18n.lang === 'zh' ? '未报告' : 'n/a'}
                    />
                    <span class="num text-[var(--ink)]">
                      {g.fan_pct != null ? `${g.fan_pct}%` : '—'}
                    </span>
                  </div>

                  <!-- Row 5: Power -->
                  <div class="sensor">
                    <span class="text-[var(--ink-muted)]">{i18n.t('gpu.power')}</span>
                    <MiniMetricSpark
                      data={gs?.power_w ?? (g.power_w != null ? [g.power_w] : [])}
                      yMin={0}
                      yMax={sharedScales.maxPower}
                      stroke={sparkColor('power', g.power_w, g.power_limit_w)}
                      height={21}
                    />
                    <span class="num text-[var(--ink)]">
                      {g.power_w != null ? `${g.power_w.toFixed(0)}W` : '—'}
                    </span>
                  </div>

                  <!-- Row 6: Core Clock -->
                  <div class="sensor">
                    <span class="text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '频率' : 'Clock'}</span>
                    <MiniMetricSpark
                      data={gs?.clock_mhz ?? (g.clock_mhz != null ? [g.clock_mhz] : [])}
                      yMin={0}
                      yMax={sharedScales.maxClock}
                      stroke="var(--chart-5)"
                      height={21}
                    />
                    <span class="num grid min-h-[25px] content-center leading-[14px] text-[var(--ink)]">
                      {#if g.clock_mhz != null}
                        {g.clock_mhz}
                        <small class="text-[10.5px] font-normal leading-[11px] text-[var(--ink-muted)]">MHz</small>
                      {:else}—{/if}
                    </span>
                  </div>
                </div>

                <!-- Compact Dominant Workload Footer (keeps all cards identical height) -->
                <div class="mt-4 border-t border-[var(--border)] pt-3">
                  {#if wl.top}
                    {@const sharePct =
                      g.vram_total_mb > 0 ? Math.min(100, (wl.top.mb / g.vram_total_mb) * 100) : 0}
                    <div class="flex items-center justify-between gap-2 text-[11px]">
                      <span class="mono truncate text-[var(--ink-secondary)]" title={wl.top.label}>
                        {wl.top.label}
                        {#if wl.extraCount > 0}
                          <span class="ml-1 text-[10px] text-[var(--ink-muted)]">+{wl.extraCount}</span>
                        {/if}
                      </span>
                      <span class="num mono shrink-0 font-medium text-[var(--ink)]">
                        {fmtVram(wl.top.mb)}
                      </span>
                    </div>
                    <div class="mt-1.5 h-[3px] overflow-hidden rounded-full bg-[var(--surface-hover)]">
                      <div
                        class="h-full rounded-full"
                        style="width:{Math.max(4, sharePct)}%;background:{wl.top.isContainer
                          ? 'var(--accent)'
                          : '#c06c9b'}"
                      ></div>
                    </div>
                  {:else if wl.wddmZero > 0}
                    <div class="flex items-center justify-between text-[11px] text-[var(--ink-muted)]">
                      <span>{i18n.lang === 'zh' ? 'WDDM 桌面会话' : 'WDDM desktop'}</span>
                      <span class="num mono">{wl.wddmZero}</span>
                    </div>
                    <div class="mt-1.5 h-[3px] rounded-full bg-[var(--surface-hover)]"></div>
                  {:else}
                    <div class="flex items-center justify-between text-[11px] text-[var(--ink-muted)]">
                      <span>{i18n.lang === 'zh' ? '无活跃显存进程' : 'No active workloads'}</span>
                      <span class="opacity-0 transition group-hover:opacity-100 text-[var(--accent)]">
                        {i18n.lang === 'zh' ? '详情 →' : 'Inspect →'}
                      </span>
                    </div>
                    <div class="mt-1.5 h-[3px] rounded-full bg-[var(--surface-hover)]"></div>
                  {/if}
                </div>
              </button>
            {/each}
          </div>

        {:else}
          <!-- Mode B: By Metric (all GPUs overlaid per metric with synced crosshair) -->
          <div class="panel-grid">
            <SyncChart
              title={i18n.lang === 'zh' ? '各卡核心利用率对比 (%)' : 'Utilization by GPU (%)'}
              timestamps={ts}
              height={195}
              yMax={100}
              syncKey="lumen-gpu-compare"
              series={gpus.map((g, i) => ({
                label: `GPU ${g.index}`,
                data: hist?.gpu_series?.[String(g.index)]?.util_pct ?? [],
                stroke: GPU_PALETTE[i % GPU_PALETTE.length],
                unit: '%',
              }))}
            />
            <SyncChart
              title={i18n.lang === 'zh' ? '各卡显存占用对比 (GB)' : 'VRAM Used by GPU (GB)'}
              timestamps={ts}
              height={195}
              syncKey="lumen-gpu-compare"
              series={gpus.map((g, i) => ({
                label: `GPU ${g.index}`,
                data: hist?.gpu_series?.[String(g.index)]?.vram_used_gb ?? [],
                stroke: GPU_PALETTE[i % GPU_PALETTE.length],
                unit: ' GB',
              }))}
            />
            <SyncChart
              title={i18n.lang === 'zh' ? '各卡温度对比 (°C)' : 'Temperature by GPU (°C)'}
              timestamps={ts}
              height={195}
              syncKey="lumen-gpu-compare"
              series={gpus.map((g, i) => ({
                label: `GPU ${g.index}`,
                data: hist?.gpu_series?.[String(g.index)]?.temp_c ?? [],
                stroke: GPU_PALETTE[i % GPU_PALETTE.length],
                unit: '°C',
              }))}
            />
            <SyncChart
              title={i18n.lang === 'zh' ? '各卡功耗对比 (W)' : 'Power Draw by GPU (W)'}
              timestamps={ts}
              height={195}
              syncKey="lumen-gpu-compare"
              series={gpus.map((g, i) => ({
                label: `GPU ${g.index}`,
                data: hist?.gpu_series?.[String(g.index)]?.power_w ?? [],
                stroke: GPU_PALETTE[i % GPU_PALETTE.length],
                unit: ' W',
              }))}
            />
            <div class="col-span-full">
              <SyncChart
                title={i18n.lang === 'zh' ? '各卡核心频率对比 (MHz)' : 'Core Clock by GPU (MHz)'}
                timestamps={ts}
                height={185}
                syncKey="lumen-gpu-compare"
                series={gpus.map((g, i) => ({
                  label: `GPU ${g.index}`,
                  data: hist?.gpu_series?.[String(g.index)]?.clock_mhz ?? [],
                  stroke: GPU_PALETTE[i % GPU_PALETTE.length],
                  unit: ' MHz',
                }))}
              />
            </div>
          </div>
      {/if}
    </section>

    <!-- 3. All GPUs Combined: Stacked Per-GPU VRAM + Hottest GPU Temp Overlay -->
    <StackedAreaChart
      title={i18n.lang === 'zh' ? '显存与最高温度' : 'VRAM and peak temperature'}
      timestamps={ts}
      items={stackedGpuItems}
      overlay={{
        label: i18n.lang === 'zh' ? '最热显卡 (°C)' : 'Hottest GPU (°C)',
        data: hist?.gpu_temp ?? [],
        stroke: 'var(--crit)',
        unit: '°C',
      }}
      capacityValue={Number(overview.totVramCapGb.toFixed(1))}
      capacityLabel={i18n.lang === 'zh'
        ? `${overview.totVramCapGb.toFixed(0)} GB 容量`
        : `${overview.totVramCapGb.toFixed(0)} GB capacity`}
      unit="GB"
      height={235}
      syncKey="lumen-gpu-stacked"
    />

    <!-- 4. VRAM by Service / Container Over Time -->
    <StackedAreaChart
      title={i18n.lang === 'zh' ? '各服务显存占用' : 'VRAM by service'}
      timestamps={ts}
      items={stackedServiceItems}
      capacityValue={Number(overview.totVramCapGb.toFixed(1))}
      unit="GB"
      height={215}
      syncKey="lumen-gpu-stacked"
    />

    <!-- 5. Unified Active GPU Processes Table -->
    <section class="card overflow-hidden">
      <div class="card-header">
        <div class="flex flex-wrap items-center gap-3">
          <h3 class="text-[13.5px] font-semibold text-[var(--ink)]">
            {i18n.t('gpu.processes')} ({visibleAllProcs.length})
          </h3>
          {#if gpus.length > 1 && gpus.length <= 3}
            <GlassSegments label={i18n.lang === 'zh' ? '筛选显卡' : 'Filter GPUs'} options={gpuOptions}
              value={procGpuFilter} onChange={(next) => (procGpuFilter = next)} size="sm" />
          {:else if gpus.length > 3}
            <div class="w-32">
              <GlassSelect label={i18n.lang === 'zh' ? '筛选显卡' : 'Filter GPUs'} options={gpuOptions}
                value={procGpuFilter} onChange={(next) => (procGpuFilter = next)} labelHidden />
            </div>
          {/if}
        </div>

        {#if wddmZeroTotal > 0}
          <button
            type="button"
            onclick={() => (hideWddmZero = !hideWddmZero)}
            class="btn-ghost !px-2.5 !py-1 !text-[11.5px]"
          >
            {#if hideWddmZero}
              <Eye class="h-3.5 w-3.5" />
              <span>
                {i18n.lang === 'zh'
                  ? `显示 WDDM 桌面进程 (${wddmZeroTotal})`
                  : `Show WDDM desktop (${wddmZeroTotal})`}
              </span>
            {:else}
              <EyeOff class="h-3.5 w-3.5" />
              <span>
                {i18n.lang === 'zh'
                  ? `隐藏 WDDM 无显存数据进程 (${wddmZeroTotal})`
                  : `Hide WDDM zero-VRAM (${wddmZeroTotal})`}
              </span>
            {/if}
          </button>
        {/if}
      </div>

      {#if visibleAllProcs.length === 0}
        <p class="p-6 text-center text-xs text-[var(--ink-muted)]">
          {wddmZeroTotal > 0 && hideWddmZero
            ? i18n.lang === 'zh'
              ? `当前无显式显存占用进程（已折叠 ${wddmZeroTotal} 个 Windows WDDM 桌面图形会话）`
              : `No active VRAM workloads (${wddmZeroTotal} WDDM desktop sessions hidden)`
            : i18n.t('gpu.no_procs')}
        </p>
      {:else}
        <div class="overflow-x-auto">
          <table class="tbl">
            <thead>
              <tr>
                <th>GPU</th>
                <th>{i18n.lang === 'zh' ? '服务 / 容器' : 'Service'}</th>
                <th>PID</th>
                <th class="text-right">{i18n.t('process.elapsed')}</th>
                <th>{i18n.lang === 'zh' ? '类型' : 'Kind'}</th>
                <th>{i18n.lang === 'zh' ? '进程命令' : 'Command'}</th>
                <th class="text-right">{i18n.t('gpu.vram')}</th>
              </tr>
            </thead>
            <tbody>
              {#each visibleAllProcs as r}
                {@const share = r.gpuTotalMb > 0 ? (r.usedMb / r.gpuTotalMb) * 100 : 0}
                <tr
                  class="cursor-pointer"
                  onclick={() => (inspectedGpuIndex = r.gpuIndex)}
                >
                  <td class="mono whitespace-nowrap font-semibold text-[var(--ink)]">GPU {r.gpuIndex}</td>
                  <td class="whitespace-nowrap">
                    <span class={r.isContainer ? 'tag tag-ok mono' : 'tag tag-neutral mono'}>
                      {r.service}
                    </span>
                  </td>
                  <td class="num mono whitespace-nowrap text-[var(--ink-muted)]">{r.pid}</td>
                  <td class="num mono whitespace-nowrap text-right">{fmtElapsed(r.elapsed)}</td>
                  <td class="whitespace-nowrap">
                    <span class="tag tag-neutral">{r.kind}</span>
                  </td>
                  <td class="mono max-w-[380px] truncate text-[11.5px] text-[var(--ink-secondary)]" title={r.name}>
                    {r.name}
                  </td>
                  <td class="num whitespace-nowrap text-right font-semibold">
                    {#if r.usedMb > 0}
                      <span>{fmtVram(r.usedMb)}</span>
                      <span class="ml-1 text-[10.5px] font-normal text-[var(--ink-muted)]">
                        ({share.toFixed(0)}%)
                      </span>
                    {:else}
                      <span class="font-normal text-[var(--ink-muted)]">WDDM</span>
                    {/if}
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

<GpuDetailDrawer
  gpuIndex={inspectedGpuIndex}
  onClose={() => (inspectedGpuIndex = null)}
  onSelectGpu={(idx) => (inspectedGpuIndex = idx)}
/>

<style>
  .hot { color: var(--crit); }
  .gpu-specs {
    display: flex;
    flex-wrap: wrap;
    gap: 10px clamp(18px, 2.4vw, 42px);
    border-top: 1px solid var(--border);
    padding: 14px var(--panel-inset);
    font-size: 12px;
  }
  .gpu-specs div { display: flex; align-items: baseline; gap: 8px; }
  .gpu-specs dt { color: var(--ink-muted); }
  .gpu-specs dd { font-weight: 550; }
  .gpu-group-title {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin: 0 2px 12px;
    font-size: 15px;
    font-weight: 600;
  }
  .gpu-grid {
    display: grid;
    gap: var(--app-gutter);
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 21rem), 1fr));
  }
  .gpu-device {
    display: flex;
    flex-direction: column;
    text-align: left;
    padding: 16px var(--panel-inset);
    container: device / inline-size;
  }
  .gpu-device:hover { border-color: color-mix(in srgb, var(--accent) 58%, var(--border)); }
  .sensor-grid {
    display: grid;
    gap: 8px 40px;
    margin-block: 18px auto;
  }
  .sensor {
    display: grid;
    grid-template-columns: minmax(3em, max-content) minmax(0, 1fr) max-content;
    column-gap: 8px;
    align-items: center;
    font-size: 12px;
  }
  .sensor > .num {
    min-width: 5.75ch; /* Keep the plots aligned even at 1000W. */
    white-space: nowrap;
    font-weight: 550;
    font-size: 13px;
  }
  @container device (min-width: 42rem) {
    .sensor-grid { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  }
  @container workspace (max-width: 58rem) {
    .gpu-specs { display: grid; grid-template-columns: repeat(auto-fit, minmax(112px, 1fr)); }
    .gpu-specs div { flex-direction: column; gap: 2px; }
  }
</style>
