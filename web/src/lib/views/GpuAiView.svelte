<script lang="ts">
  import { Cpu, Eye, EyeOff } from 'lucide-svelte';
  import GpuDetailDrawer from '../components/GpuDetailDrawer.svelte';
  import MiniMetricSpark from '../components/MiniMetricSpark.svelte';
  import StackedAreaChart from '../components/StackedAreaChart.svelte';
  import SyncChart from '../components/SyncChart.svelte';
  import { fmtVram, gpuServiceLabel } from '../format';
  import { i18n } from '../i18n.svelte';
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

  let hostTitle = $derived(
    store.hostId === 'local'
      ? (snap?.hostname ?? i18n.t('common.local'))
      : (store.currentHostSummary?.name ?? store.hostId),
  );

  let overview = $derived.by(() => {
    const count = gpus.length;
    if (count === 0) return null;

    const avgUtil =
      gpus.reduce((s, g) => s + (g.util_pct ?? 0), 0) / count;
    const busyCount = gpus.filter(
      (g) => (g.util_pct ?? 0) >= 10 || (g.vram_total_mb > 0 && g.vram_used_mb / g.vram_total_mb >= 0.08),
    ).length;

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
      totPowerW,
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

  // Responsive grid columns tuned to actual GPU count (2 -> 2col, 3/6 -> 3col, 4/8 -> 4col)
  let cardGridClass = $derived.by(() => {
    const n = gpus.length;
    if (n <= 1) return 'grid-cols-1 max-w-[480px]';
    if (n === 2) return 'grid-cols-1 md:grid-cols-2';
    if (n === 3 || n === 6) return 'grid-cols-1 md:grid-cols-2 xl:grid-cols-3';
    return 'grid-cols-1 md:grid-cols-2 xl:grid-cols-4';
  });

  function gpuState(g: GpuDevice): 'throttled' | 'busy' | 'idle' {
    if (g.throttle_reasons.length > 0) return 'throttled';
    if ((g.util_pct ?? 0) >= 10) return 'busy';
    return 'idle';
  }

  function sparkColor(metric: 'util' | 'vram' | 'temp' | 'power' | 'clock' | 'fan', val: number | null, limit?: number | null): string {
    if (val == null) return 'var(--ok)';
    if (metric === 'temp') {
      if (val >= 82) return 'var(--crit)';
      if (val >= 72) return 'var(--warn)';
      return 'var(--ok)';
    }
    if (metric === 'util') {
      if (val >= 85) return 'var(--warn)';
      return 'var(--ok)';
    }
    if (metric === 'vram') {
      if (val >= 90) return 'var(--crit)';
      if (val >= 75) return 'var(--warn)';
      return 'var(--ok)';
    }
    if (metric === 'power' && limit && limit > 0) {
      const ratio = (val / limit) * 100;
      if (ratio >= 92) return 'var(--warn)';
      return 'var(--ok)';
    }
    return 'var(--ok)';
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

<div class="space-y-4">
  {#if !snap || !overview}
    <div class="card p-8 text-center text-sm text-[var(--ink-muted)]">
      {i18n.t('overview.no_gpu')}
    </div>
  {:else}
    <!-- 1. Top Host GPU Overview Hero Card (4 Sparkline KPIs + Telemetry Pills) -->
    <section class="card overflow-hidden">
      <div class="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border)] px-5 py-3">
        <div class="flex flex-wrap items-center gap-2">
          <Cpu class="h-4 w-4 text-[var(--ink-muted)]" />
          <h2 class="text-[13.5px] font-semibold text-[var(--ink)]">
            {i18n.lang === 'zh' ? `${hostTitle} 的 GPU` : `${hostTitle} GPUs`}
          </h2>
          <span class="text-xs text-[var(--ink-muted)]">· {overview.modelLabel}</span>
        </div>
        <div class="flex flex-wrap items-center gap-2 text-[11px] text-[var(--ink-muted)]">
          {#if overview.driver}
            <span class="tag tag-neutral mono">NVML {overview.driver}</span>
          {/if}
          {#if overview.pcie}
            <span class="tag tag-neutral mono">PCIe {overview.pcie}</span>
          {/if}
          <span>
            {i18n.lang === 'zh'
              ? `时间窗 ${store.range} · 实时采样`
              : `Window ${store.range} · Live`}
          </span>
        </div>
      </div>

      <div class="p-4">
        <!-- 4 Hero KPI Sparkline Cards -->
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
          <!-- KPI 1: GPU Utilization -->
          <div class="rounded-[10px] border border-[var(--border)] bg-[var(--surface-muted)] px-4 py-3">
            <div class="flex items-baseline justify-between">
              <span class="num text-[22px] font-semibold tracking-tight text-[var(--ink)]">
                {overview.avgUtil.toFixed(0)}%
              </span>
              <span class="text-[11px] text-[var(--ink-muted)]">
                {i18n.lang === 'zh' ? '平均利用率' : 'Avg Util'}
              </span>
            </div>
            <div class="mt-2">
              <MiniMetricSpark
                data={hist?.gpu_util ?? []}
                yMin={0}
                yMax={100}
                stroke="var(--ink-secondary)"
                fillOpacity={0.07}
                height={26}
              />
            </div>
            <div class="mt-1.5 text-[11.5px] text-[var(--ink-muted)]">
              {i18n.lang === 'zh'
                ? `${overview.count} 张卡中有 ${overview.busyCount} 张忙碌`
                : `${overview.busyCount} of ${overview.count} active`}
            </div>
          </div>

          <!-- KPI 2: VRAM In Use -->
          <div class="rounded-[10px] border border-[var(--border)] bg-[var(--surface-muted)] px-4 py-3">
            <div class="flex items-baseline justify-between gap-2">
              <span class="num text-[22px] font-semibold tracking-tight text-[var(--ink)]">
                {overview.totVramUsedGb.toFixed(1)} GB
              </span>
              <span class="num mono text-[11px] text-[var(--ink-muted)]">
                / {overview.totVramCapGb.toFixed(0)} GB
              </span>
            </div>
            <div class="mt-2">
              <MiniMetricSpark
                data={hist?.vram_used_gb ?? []}
                yMin={0}
                yMax={Math.max(1, overview.totVramCapGb)}
                stroke="var(--ink-secondary)"
                fillOpacity={0.07}
                height={26}
              />
            </div>
            <div class="mt-1.5 flex items-center justify-between text-[11.5px] text-[var(--ink-muted)]">
              <span>{i18n.lang === 'zh' ? 'VRAM 使用中' : 'VRAM in use'}</span>
              <span class="num">{overview.vramPct.toFixed(0)}% {i18n.lang === 'zh' ? '已用' : 'used'}</span>
            </div>
          </div>

          <!-- KPI 3: Power Draw -->
          <div class="rounded-[10px] border border-[var(--border)] bg-[var(--surface-muted)] px-4 py-3">
            <div class="flex items-baseline justify-between gap-2">
              <span class="num text-[22px] font-semibold tracking-tight text-[var(--ink)]">
                {overview.totPowerW.toFixed(0)} W
              </span>
              {#if overview.totLimitW > 0}
                <span class="num mono text-[11px] text-[var(--ink-muted)]">
                  / {overview.totLimitW.toFixed(0)} W
                </span>
              {/if}
            </div>
            <div class="mt-2">
              <MiniMetricSpark
                data={hist?.gpu_power ?? []}
                yMin={0}
                yMax={Math.max(100, overview.totLimitW)}
                stroke="var(--ink-secondary)"
                fillOpacity={0.07}
                height={26}
              />
            </div>
            <div class="mt-1.5 flex items-center justify-between text-[11.5px] text-[var(--ink-muted)]">
              <span>{i18n.t('gpu.power')}</span>
              <span class="num">
                {overview.totLimitW > 0
                  ? i18n.lang === 'zh'
                    ? `上限的 ${overview.powerPct.toFixed(0)}%`
                    : `${overview.powerPct.toFixed(0)}% of cap`
                  : '—'}
              </span>
            </div>
          </div>

          <!-- KPI 4: Hottest GPU -->
          <div class="rounded-[10px] border border-[var(--border)] bg-[var(--surface-muted)] px-4 py-3">
            <div class="flex items-baseline justify-between">
              <span
                class="num text-[22px] font-semibold tracking-tight"
                style="color:{overview.maxTemp != null && overview.maxTemp >= 82
                  ? 'var(--crit)'
                  : overview.maxTemp != null && overview.maxTemp >= 74
                    ? 'var(--warn)'
                    : 'var(--ink)'}"
              >
                {overview.maxTemp != null ? `${overview.maxTemp.toFixed(0)} °C` : '—'}
              </span>
              <span class="text-[11px] text-[var(--ink-muted)]">
                {i18n.lang === 'zh' ? '最热显卡' : 'Hottest GPU'}
              </span>
            </div>
            <div class="mt-2">
              <MiniMetricSpark
                data={hist?.gpu_temp ?? []}
                yMin={20}
                yMax={sharedScales.maxTemp}
                stroke={overview.maxTemp != null && overview.maxTemp >= 82
                  ? 'var(--crit)'
                  : overview.maxTemp != null && overview.maxTemp >= 74
                    ? 'var(--warn)'
                    : 'var(--ink-secondary)'}
                fillOpacity={0.07}
                height={26}
              />
            </div>
            <div class="mt-1.5 text-[11.5px] text-[var(--ink-muted)]">
              {#if overview.throttledCount > 0}
                <span class="text-[var(--crit)]">
                  {i18n.lang === 'zh'
                    ? `${overview.throttledCount} 张卡触发降频`
                    : `${overview.throttledCount} GPU(s) throttled`}
                </span>
              {:else if overview.hotCount > 0}
                <span class="text-[var(--warn)]">
                  {i18n.lang === 'zh'
                    ? `${overview.hotCount} 张卡 ≥ 80°C`
                    : `${overview.hotCount} GPU(s) ≥ 80°C`}
                </span>
              {:else}
                {i18n.lang === 'zh' ? '所有显卡低于阈值' : 'All cards within thermal limits'}
              {/if}
            </div>
          </div>
        </div>

        <!-- Secondary Telemetry Pills -->
        <div class="num mt-3 flex flex-wrap gap-2">
          <div class="whitespace-nowrap rounded-[8px] border border-[var(--border)] bg-[var(--surface)] px-3 py-1.5">
            <div class="text-xs font-semibold text-[var(--ink)]">
              {overview.avgMemUtil != null ? `${overview.avgMemUtil.toFixed(0)}%` : '—'}
            </div>
            <div class="text-[10.5px] text-[var(--ink-muted)]">
              {i18n.lang === 'zh' ? '显存带宽利用率' : 'Mem Controller'}
            </div>
          </div>
          <div class="whitespace-nowrap rounded-[8px] border border-[var(--border)] bg-[var(--surface)] px-3 py-1.5">
            <div class="text-xs font-semibold text-[var(--ink)]">
              {overview.maxClock != null ? `${overview.maxClock} MHz` : '—'}
            </div>
            <div class="text-[10.5px] text-[var(--ink-muted)]">
              {i18n.lang === 'zh' ? '峰值核心频率' : 'Peak Core Clock'}
            </div>
          </div>
          <div class="whitespace-nowrap rounded-[8px] border border-[var(--border)] bg-[var(--surface)] px-3 py-1.5">
            <div class="text-xs font-semibold text-[var(--ink)]">
              {overview.maxMemClock != null ? `${overview.maxMemClock} MHz` : '—'}
            </div>
            <div class="text-[10.5px] text-[var(--ink-muted)]">
              {i18n.lang === 'zh' ? '显存频率' : 'Memory Clock'}
            </div>
          </div>
          <div class="whitespace-nowrap rounded-[8px] border border-[var(--border)] bg-[var(--surface)] px-3 py-1.5">
            <div class="text-xs font-semibold text-[var(--ink)]">
              {overview.totPowerW.toFixed(0)}{overview.totLimitW > 0 ? ` / ${overview.totLimitW.toFixed(0)}` : ''} W
            </div>
            <div class="text-[10.5px] text-[var(--ink-muted)]">
              {i18n.lang === 'zh' ? '总功耗' : 'Total Power'}
            </div>
          </div>
          <div class="whitespace-nowrap rounded-[8px] border border-[var(--border)] bg-[var(--surface)] px-3 py-1.5">
            <div class="mono text-xs font-semibold text-[var(--ink)]">
              {overview.bestPstate ?? '—'}
            </div>
            <div class="text-[10.5px] text-[var(--ink-muted)]">
              {i18n.lang === 'zh' ? '性能状态' : 'Perf State'}
            </div>
          </div>
          <div class="whitespace-nowrap rounded-[8px] border border-[var(--border)] bg-[var(--surface)] px-3 py-1.5">
            <div class="text-xs font-semibold text-[var(--ink)]">
              {visibleAllProcs.length}
            </div>
            <div class="text-[10.5px] text-[var(--ink-muted)]">
              {i18n.lang === 'zh' ? '活跃显存进程' : 'Active Workloads'}
            </div>
          </div>
        </div>
      </div>
    </section>

    <!-- 2. Per-GPU Small-Multiples Section ([按显卡] / [按指标]) -->
    <section class="card overflow-hidden">
      <div class="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border)] px-5 py-3">
        <div class="flex items-center gap-3">
          <h3 class="text-[13.5px] font-semibold text-[var(--ink)]">
            {i18n.lang === 'zh' ? '各 GPU' : 'Per-GPU Telemetry'}
          </h3>
          <div class="seg-track">
            <button
              type="button"
              class="seg-btn"
              data-active={cardMode === 'by_gpu'}
              onclick={() => (cardMode = 'by_gpu')}
            >
              {i18n.lang === 'zh' ? '按显卡' : 'By GPU'}
            </button>
            <button
              type="button"
              class="seg-btn"
              data-active={cardMode === 'by_metric'}
              onclick={() => (cardMode = 'by_metric')}
            >
              {i18n.lang === 'zh' ? '按指标' : 'By Metric'}
            </button>
          </div>
        </div>

        <span class="text-[11px] text-[var(--ink-muted)]">
          {i18n.lang === 'zh' ? '点击任意单卡查看完整图表与进程明细' : 'Click any card to open full single-GPU inspector'}
        </span>
      </div>

      <div class="p-4">
        {#if cardMode === 'by_gpu'}
          <div class={`grid gap-3 ${cardGridClass}`}>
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
                class="group flex w-full cursor-pointer flex-col rounded-[10px] border border-[var(--border)] bg-[var(--surface)] p-3.5 text-left transition hover:border-[var(--accent)] hover:shadow-sm"
              >
                <!-- Card Header -->
                <div class="flex items-start justify-between gap-2">
                  <div class="min-w-0">
                    <div class="flex items-baseline gap-1.5">
                      <span class="mono text-[13px] font-semibold text-[var(--ink)]">
                        GPU {g.index}
                      </span>
                      <span class="truncate text-[11.5px] text-[var(--ink-muted)]" title={g.name}>
                        {g.name}
                      </span>
                    </div>
                    <div class="num mono mt-0.5 text-[11px] text-[var(--ink-muted)]">
                      {(g.util_pct ?? 0).toFixed(0)}% · {g.power_w != null ? `${g.power_w.toFixed(0)} W` : '—'}{#if g.power_limit_w}/{g.power_limit_w.toFixed(0)}{/if} · {g.temp_c != null ? `${g.temp_c.toFixed(0)}°C` : '—'}
                    </div>
                  </div>
                  {#if state === 'throttled'}
                    <span class="tag tag-crit shrink-0">
                      {i18n.lang === 'zh' ? '降频' : 'Throttled'}
                    </span>
                  {:else if state === 'busy'}
                    <span class="tag tag-ok shrink-0">
                      {i18n.lang === 'zh' ? '忙碌' : 'Busy'}
                    </span>
                  {:else}
                    <span class="shrink-0 text-[11px] text-[var(--ink-muted)]">
                      {i18n.lang === 'zh' ? '空闲' : 'Idle'}
                    </span>
                  {/if}
                </div>

                <!-- 6 Aligned Small-Multiples Rows (shared scales across all GPUs) -->
                <div class="mt-3 space-y-1.5">
                  <!-- Row 1: Utilization -->
                  <div class="grid grid-cols-[44px_1fr_54px] items-center gap-2 text-[11px]">
                    <span class="text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '利用率' : 'Util'}</span>
                    <MiniMetricSpark
                      data={gs?.util_pct ?? (g.util_pct != null ? [g.util_pct] : [])}
                      yMin={0}
                      yMax={100}
                      stroke={sparkColor('util', g.util_pct)}
                      height={16}
                    />
                    <span class="num mono text-right font-medium text-[var(--ink)]">
                      {g.util_pct != null ? `${g.util_pct.toFixed(0)}%` : '—'}
                    </span>
                  </div>

                  <!-- Row 2: VRAM % -->
                  <div
                    class="grid grid-cols-[44px_1fr_54px] items-center gap-2 text-[11px]"
                    title={`${fmtVram(g.vram_used_mb)} / ${fmtVram(g.vram_total_mb)}`}
                  >
                    <span class="text-[var(--ink-muted)]">VRAM</span>
                    <MiniMetricSpark
                      data={vramPctSeries.length ? vramPctSeries : [vramPct]}
                      yMin={0}
                      yMax={100}
                      stroke={sparkColor('vram', vramPct)}
                      height={16}
                    />
                    <span class="num mono text-right font-medium text-[var(--ink)]">
                      {vramPct.toFixed(0)}%
                    </span>
                  </div>

                  <!-- Row 3: Temp (with throttle shading) -->
                  <div class="grid grid-cols-[44px_1fr_54px] items-center gap-2 text-[11px]">
                    <span class="text-[var(--ink-muted)]">{i18n.t('gpu.temp')}</span>
                    <MiniMetricSpark
                      data={gs?.temp_c ?? (g.temp_c != null ? [g.temp_c] : [])}
                      throttled={gs?.throttled ?? []}
                      yMin={20}
                      yMax={sharedScales.maxTemp}
                      stroke={sparkColor('temp', g.temp_c)}
                      height={16}
                    />
                    <span class="num mono text-right font-medium text-[var(--ink)]">
                      {g.temp_c != null ? `${g.temp_c.toFixed(0)}°` : '—'}
                    </span>
                  </div>

                  <!-- Row 4: Fan -->
                  <div class="grid grid-cols-[44px_1fr_54px] items-center gap-2 text-[11px]">
                    <span class="text-[var(--ink-muted)]">{i18n.t('gpu.fan')}</span>
                    <MiniMetricSpark
                      data={gs?.fan_pct ?? (g.fan_pct != null ? [g.fan_pct] : [])}
                      yMin={0}
                      yMax={100}
                      stroke="var(--ok)"
                      height={16}
                      reported={hasFan}
                      unreportedLabel={i18n.lang === 'zh' ? '未报告' : 'n/a'}
                    />
                    <span class="num mono text-right font-medium text-[var(--ink)]">
                      {g.fan_pct != null ? `${g.fan_pct}%` : '—'}
                    </span>
                  </div>

                  <!-- Row 5: Power -->
                  <div class="grid grid-cols-[44px_1fr_54px] items-center gap-2 text-[11px]">
                    <span class="text-[var(--ink-muted)]">{i18n.t('gpu.power')}</span>
                    <MiniMetricSpark
                      data={gs?.power_w ?? (g.power_w != null ? [g.power_w] : [])}
                      yMin={0}
                      yMax={sharedScales.maxPower}
                      stroke={sparkColor('power', g.power_w, g.power_limit_w)}
                      height={16}
                    />
                    <span class="num mono text-right font-medium text-[var(--ink)]">
                      {g.power_w != null ? `${g.power_w.toFixed(0)}W` : '—'}
                    </span>
                  </div>

                  <!-- Row 6: Core Clock -->
                  <div class="grid grid-cols-[44px_1fr_54px] items-center gap-2 text-[11px]">
                    <span class="text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '频率' : 'Clock'}</span>
                    <MiniMetricSpark
                      data={gs?.clock_mhz ?? (g.clock_mhz != null ? [g.clock_mhz] : [])}
                      yMin={0}
                      yMax={sharedScales.maxClock}
                      stroke="var(--ok)"
                      height={16}
                    />
                    <span class="num mono text-right font-medium text-[var(--ink)]">
                      {g.clock_mhz != null ? `${g.clock_mhz}M` : '—'}
                    </span>
                  </div>
                </div>

                <!-- Compact Dominant Workload Footer (keeps all cards identical height) -->
                <div class="mt-3 border-t border-[var(--border)] pt-2.5">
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

          <p class="mt-3 text-[11px] text-[var(--ink-muted)]">
            {i18n.lang === 'zh'
              ? '每张卡一个面板，行顺序相同、每项指标采用相同刻度 — 因此更高的曲线确实意味着更热或更忙的卡。红色底纹表示降频，点击卡片查看单卡完整图表。'
              : 'One panel per GPU with identical row order and shared Y-axis scale — visually higher curves genuinely mean hotter or busier cards. Click any card for full interactive charts.'}
          </p>
        {:else}
          <!-- Mode B: By Metric (all GPUs overlaid per metric with synced crosshair) -->
          <div class="grid grid-cols-1 gap-4 lg:grid-cols-2">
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
            <div class="lg:col-span-2">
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
      </div>
    </section>

    <!-- 3. All GPUs Combined: Stacked Per-GPU VRAM + Hottest GPU Temp Overlay -->
    <StackedAreaChart
      title={i18n.lang === 'zh' ? '所有显卡合计' : 'All GPUs Combined'}
      subtitle={i18n.lang === 'zh'
        ? '按单卡堆叠的显存与整机容量对比，并叠加最热显卡温度。温度取各卡最大值而非平均值 — 平均值会掩盖正在过热的卡。'
        : 'Stacked per-GPU VRAM against total capacity, overlaid with hottest GPU temperature (max across cards, never averaged).'}
      timestamps={ts}
      items={stackedGpuItems}
      overlay={{
        label: i18n.lang === 'zh' ? '最热显卡 (°C)' : 'Hottest GPU (°C)',
        data: hist?.gpu_temp ?? [],
        stroke: '#dc2626',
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
      title={i18n.lang === 'zh' ? '各服务 VRAM 随时间变化' : 'VRAM by Service Over Time'}
      subtitle={i18n.lang === 'zh'
        ? '所选时间窗内，此主机上各容器或宿主机进程占用显存的堆叠图（点击图例可隐藏/隔离单项）。'
        : 'Stacked VRAM consumption per container or host process across the selected window.'}
      timestamps={ts}
      items={stackedServiceItems}
      capacityValue={Number(overview.totVramCapGb.toFixed(1))}
      unit="GB"
      height={215}
      syncKey="lumen-gpu-stacked"
    />

    <!-- 5. Unified Active GPU Processes Table -->
    <section class="card overflow-hidden">
      <div class="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border)] px-5 py-3">
        <div class="flex flex-wrap items-center gap-3">
          <h3 class="text-[13.5px] font-semibold text-[var(--ink)]">
            {i18n.t('gpu.processes')} ({visibleAllProcs.length})
          </h3>
          {#if gpus.length > 1}
            <div class="seg-track">
              <button
                type="button"
                class="seg-btn !px-2 !text-[11px]"
                data-active={procGpuFilter === 'all'}
                onclick={() => (procGpuFilter = 'all')}
              >
                {i18n.t('containers.all')}
              </button>
              {#each gpus as g}
                <button
                  type="button"
                  class="seg-btn mono !px-2 !text-[11px]"
                  data-active={procGpuFilter === String(g.index)}
                  onclick={() => (procGpuFilter = String(g.index))}
                >
                  GPU {g.index}
                </button>
              {/each}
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
