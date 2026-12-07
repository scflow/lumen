<script lang="ts">
  import uPlot from 'uplot';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';

  export interface StackedSeriesItem {
    key: string;
    label: string;
    data: (number | null)[];
    color: string;
  }

  export interface OverlaySeriesSpec {
    label: string;
    data: (number | null)[];
    stroke: string;
    unit: string;
  }

  let {
    title,
    subtitle = '',
    timestamps = [],
    items = [],
    overlay = null,
    capacityValue = null,
    capacityLabel = '',
    unit = 'GB',
    height = 230,
    syncKey = 'lumen-gpu-stacked',
  }: {
    title: string;
    subtitle?: string;
    timestamps: number[];
    items: StackedSeriesItem[];
    overlay?: OverlaySeriesSpec | null;
    capacityValue?: number | null;
    capacityLabel?: string;
    unit?: string;
    height?: number;
    syncKey?: string;
  } = $props();

  let hostEl: HTMLDivElement | null = $state(null);
  let plot: uPlot | null = null;
  let hiddenKeys = $state<Record<string, boolean>>({});
  let showOverlay = $state(true);

  let hoverState = $state<{
    idx: number;
    left: number;
    top: number;
    width: number;
  } | null>(null);

  let visibleItems = $derived(items.filter((it) => !hiddenKeys[it.key]));

  function toggleKey(key: string) {
    const next = { ...hiddenKeys };
    if (next[key]) delete next[key];
    else next[key] = true;
    hiddenKeys = next;
  }

  function hexToRgba(hex: string, alpha: number): string {
    const clean = hex.replace('#', '');
    if (clean.length !== 6) return hex;
    const r = parseInt(clean.slice(0, 2), 16);
    const g = parseInt(clean.slice(2, 4), 16);
    const b = parseInt(clean.slice(4, 6), 16);
    return `rgba(${r}, ${g}, ${b}, ${alpha})`;
  }

  // Compute cumulative stacked arrays for uPlot rendering while preserving raw per-item arrays for hover tooltips
  let computed = $derived.by(() => {
    const n = timestamps.length;
    const vis = visibleItems;
    const cumArrays: (number | null)[][] = [];
    const running = new Array<number>(n).fill(0);
    const hasAny = new Array<boolean>(n).fill(false);

    for (let i = 0; i < n; i++) {
      for (const s of vis) {
        if (s.data[i] != null && Number.isFinite(s.data[i])) {
          hasAny[i] = true;
          break;
        }
      }
    }

    for (const s of vis) {
      const arr: (number | null)[] = new Array(n);
      for (let i = 0; i < n; i++) {
        if (!hasAny[i]) {
          arr[i] = null;
        } else {
          const v = s.data[i];
          if (v != null && Number.isFinite(v) && v > 0) {
            running[i] += v;
          }
          arr[i] = Number(running[i].toFixed(3));
        }
      }
      cumArrays.push(arr);
    }

    const aligned: uPlot.AlignedData = [
      timestamps,
      ...cumArrays,
      ...(overlay && showOverlay
        ? [overlay.data.slice(0, n).map((v) => (v == null ? null : v))]
        : []),
    ] as uPlot.AlignedData;

    return { aligned, vis };
  });

  function fmtTs(tsSec: number): string {
    const d = new Date(tsSec * 1000);
    const pad = (x: number) => String(x).padStart(2, '0');
    return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
  }

  function fmtVal(v: number): string {
    return v >= 100 ? v.toFixed(1) : v >= 10 ? v.toFixed(2) : v.toFixed(2);
  }

  // Structural signature so 2s SSE data ticks use plot.setData() without tearing down uPlot
  let structSig = $derived(
    `${store.theme}|${i18n.lang}|${visibleItems.map((v) => `${v.key}:${v.color}`).join(',')}|${Boolean(overlay && showOverlay)}|${capacityValue ?? ''}|${capacityLabel}`,
  );

  $effect(() => {
    void structSig;
    const theme = store.theme;
    const lang = i18n.lang;
    const el = hostEl;
    const vis = visibleItems;
    const hasOv = Boolean(overlay && showOverlay);
    const ov = overlay;
    const capVal = capacityValue;
    const capLbl = capacityLabel;
    if (!el) return;

    const styles = getComputedStyle(document.documentElement);
    const gridColor = styles.getPropertyValue('--chart-grid').trim() || 'rgba(128,128,128,0.12)';
    const axisColor = styles.getPropertyValue('--chart-axis').trim() || '#86868b';
    const inkMuted = styles.getPropertyValue('--ink-muted').trim() || '#86868b';
    const fillAlpha = theme === 'dark' ? 0.58 : 0.72;

    const sync = uPlot.sync(syncKey);

    // uPlot bands fill strictly between series[i] (top) and series[i-1] (bottom)
    // Series 0 is x; stacked series are indices 1..vis.length
    const bands: uPlot.Band[] = [];
    for (let i = 1; i < vis.length; i++) {
      bands.push({
        series: [i + 1, i],
        fill: hexToRgba(vis[i].color, fillAlpha),
      });
    }

    const uSeries: uPlot.Series[] = [
      { label: lang === 'zh' ? '时间' : 'Time' },
      ...vis.map((s, idx) => ({
        label: s.label,
        scale: 'y',
        stroke: s.color,
        width: 1,
        fill: idx === 0 ? hexToRgba(s.color, fillAlpha) : undefined,
        points: { show: false },
        spanGaps: false,
      })),
    ];

    if (hasOv && ov) {
      uSeries.push({
        label: ov.label,
        scale: 'y2',
        stroke: ov.stroke,
        width: 1.6,
        dash: [4, 3],
        points: { show: false },
        spanGaps: true,
      });
    }

    const uAxes: uPlot.Axis[] = [
      {
        stroke: axisColor,
        grid: { stroke: gridColor, width: 1 },
        ticks: { stroke: gridColor, width: 1 },
        font: '11px -apple-system, BlinkMacSystemFont, sans-serif',
      },
      {
        scale: 'y',
        stroke: axisColor,
        grid: { stroke: gridColor, width: 1 },
        ticks: { show: false },
        size: 52,
        font: '11px ui-monospace, SF Mono, monospace',
        values: (_u, vals) =>
          vals.map((v) =>
            v == null
              ? ''
              : `${v >= 100 ? Math.round(v) : v >= 10 ? v.toFixed(0) : v.toFixed(1)}${unit === 'GB' ? 'G' : unit}`,
          ),
      },
    ];

    if (hasOv && ov) {
      uAxes.push({
        side: 1,
        scale: 'y2',
        stroke: axisColor,
        grid: { show: false },
        ticks: { show: false },
        size: 44,
        font: '11px ui-monospace, SF Mono, monospace',
        values: (_u, vals) => vals.map((v) => (v == null ? '' : `${Math.round(v)}${ov.unit}`)),
      });
    }

    const scales: uPlot.Scales = {
      x: { time: true },
      y: {
        auto: true,
        range: (_u, _min, max) => {
          const dataMax = Number.isFinite(max) ? max : 0;
          if (capVal != null && capVal > 0) {
            return [0, Math.max(capVal * 1.06, dataMax * 1.08, 1)];
          }
          return [0, Math.max(1, dataMax * 1.18)];
        },
      },
    };
    if (hasOv) {
      scales.y2 = {
        auto: true,
        range: (_u, min, max) => {
          if (!Number.isFinite(min) || !Number.isFinite(max)) return [20, 90];
          const lo = Math.max(0, Math.floor((min - 4) / 2) * 2);
          const hi = Math.ceil((max + 4) / 2) * 2;
          return [lo, Math.max(lo + 10, hi)];
        },
      };
    }

    const opts: uPlot.Options = {
      width: Math.max(280, el.clientWidth),
      height,
      padding: [10, hasOv ? 8 : 12, 0, 0],
      legend: { show: false },
      bands,
      cursor: {
        sync: { key: sync.key },
        drag: { x: true, y: false, uni: 50 },
        points: { size: 5 },
      },
      scales,
      axes: uAxes,
      series: uSeries,
      hooks: {
        draw: [
          (u) => {
            if (capVal != null && capVal > 0) {
              const yPos = Math.round(u.valToPos(capVal, 'y', true));
              const { left, top, width, height: h } = u.bbox;
              if (yPos >= top && yPos <= top + h) {
                const ctx = u.ctx;
                ctx.save();
                ctx.strokeStyle = axisColor;
                ctx.globalAlpha = 0.45;
                ctx.lineWidth = 1;
                ctx.setLineDash([3, 4]);
                ctx.beginPath();
                ctx.moveTo(left, yPos);
                ctx.lineTo(left + width, yPos);
                ctx.stroke();
                ctx.setLineDash([]);
                if (capLbl) {
                  ctx.globalAlpha = 0.85;
                  ctx.fillStyle = inkMuted;
                  ctx.font = '10.5px ui-monospace, SF Mono, monospace';
                  ctx.fillText(capLbl, left + 6, Math.max(top + 11, yPos - 4));
                }
                ctx.restore();
              }
            }
          },
        ],
        setCursor: [
          (u) => {
            const idx = u.cursor.idx;
            const left = u.cursor.left;
            const top = u.cursor.top;
            if (idx == null || left == null || top == null || left < 0 || idx < 0) {
              hoverState = null;
              return;
            }
            hoverState = {
              idx,
              left,
              top,
              width: u.over.clientWidth || el.clientWidth,
            };
          },
        ],
      },
    };

    plot?.destroy();
    plot = new uPlot(opts, computed.aligned, el);

    const ro = new ResizeObserver((entries) => {
      const w = Math.floor(entries[0]?.contentRect.width ?? 0);
      if (w > 140 && plot) {
        plot.setSize({ width: w, height });
      }
    });
    ro.observe(el);

    return () => {
      ro.disconnect();
      plot?.destroy();
      plot = null;
    };
  });

  $effect(() => {
    const data = computed.aligned;
    if (plot) {
      plot.setData(data);
    }
  });

  let tooltipInfo = $derived.by(() => {
    if (!hoverState) return null;
    const idx = hoverState.idx;
    if (idx < 0 || idx >= timestamps.length) return null;
    const rows = visibleItems
      .map((s) => ({
        label: s.label,
        color: s.color,
        val: s.data[idx] ?? 0,
      }))
      .filter((r) => r.val > 0 || visibleItems.length <= 6);
    const total = visibleItems.reduce((acc, s) => acc + Math.max(0, s.data[idx] ?? 0), 0);
    const ovVal = overlay && showOverlay ? (overlay.data[idx] ?? null) : null;
    const flipLeft = hoverState.left > hoverState.width * 0.6;
    return {
      time: fmtTs(timestamps[idx]),
      rows,
      total,
      ovVal,
      flipLeft,
      left: hoverState.left,
    };
  });
</script>

<section class="card overflow-hidden">
  <div class="flex flex-wrap items-baseline justify-between gap-2 border-b border-[var(--border)] px-5 py-3">
    <div>
      <h3 class="text-[13.5px] font-semibold text-[var(--ink)]">{title}</h3>
      {#if subtitle}
        <p class="mt-0.5 text-[11.5px] text-[var(--ink-muted)]">{subtitle}</p>
      {/if}
    </div>

    <!-- Interactive Legend -->
    <div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11.5px]">
      {#each items as item}
        {@const muted = Boolean(hiddenKeys[item.key])}
        <button
          type="button"
          onclick={() => toggleKey(item.key)}
          class="inline-flex cursor-pointer items-center gap-1.5 transition"
          style="opacity:{muted ? 0.35 : 1};text-decoration:{muted ? 'line-through' : 'none'}"
          title={item.label}
        >
          <span
            class="h-2.5 w-2.5 shrink-0 rounded-[2px]"
            style="background:{item.color}"
          ></span>
          <span class="max-w-[160px] truncate text-[var(--ink-secondary)]">{item.label}</span>
        </button>
      {/each}

      {#if overlay}
        <button
          type="button"
          onclick={() => (showOverlay = !showOverlay)}
          class="inline-flex cursor-pointer items-center gap-1.5 transition"
          style="opacity:{showOverlay ? 1 : 0.35}"
        >
          <span
            class="inline-block h-0 w-3.5 border-t-2 border-dashed"
            style="border-color:{overlay.stroke}"
          ></span>
          <span class="text-[var(--ink-secondary)]">{overlay.label}</span>
        </button>
      {/if}
    </div>
  </div>

  <div class="relative px-4 pt-3 pb-4">
    {#if timestamps.length < 2 || items.length === 0}
      <div class="flex items-center justify-center text-xs text-[var(--ink-muted)]" style="height:{height}px">
        {items.length === 0
          ? i18n.lang === 'zh'
            ? '所选时间窗内暂无活跃显存占用记录'
            : 'No active VRAM workloads recorded in this range'
          : i18n.t('common.collecting')}
      </div>
    {:else}
      <div bind:this={hostEl} class="w-full"></div>

      {#if tooltipInfo}
        <div
          class="pointer-events-none absolute top-4 z-20 min-w-[185px] max-w-[260px] rounded-[9px] border border-[var(--border-strong)] bg-[var(--surface)]/95 px-3 py-2 text-[11.5px] shadow-lg backdrop-blur-sm"
          style={tooltipInfo.flipLeft
            ? `right:${Math.max(16, (hoverState?.width ?? 300) - tooltipInfo.left + 20)}px`
            : `left:${Math.min(Math.max(58, tooltipInfo.left + 64), (hoverState?.width ?? 300) - 200)}px`}
        >
          <div class="mono mb-1.5 flex items-center justify-between border-b border-[var(--border)] pb-1 text-[11px] font-semibold text-[var(--ink)]">
            <span>{tooltipInfo.time}</span>
            <span class="num text-[var(--ink-secondary)]">{fmtVal(tooltipInfo.total)} {unit}</span>
          </div>
          <div class="space-y-0.5">
            {#each tooltipInfo.rows.slice(0, 10) as row}
              <div class="flex items-center justify-between gap-2">
                <span class="flex min-w-0 items-center gap-1.5">
                  <span class="h-2 w-2 shrink-0 rounded-[2px]" style="background:{row.color}"></span>
                  <span class="truncate text-[var(--ink-secondary)]">{row.label}</span>
                </span>
                <span class="num mono shrink-0 font-medium text-[var(--ink)]">
                  {fmtVal(row.val)} {unit}
                </span>
              </div>
            {/each}
            {#if tooltipInfo.rows.length > 10}
              <div class="text-[10.5px] text-[var(--ink-muted)]">
                +{tooltipInfo.rows.length - 10} {i18n.lang === 'zh' ? '项' : 'more'}
              </div>
            {/if}
            {#if overlay && tooltipInfo.ovVal != null}
              <div class="mt-1 flex items-center justify-between gap-2 border-t border-[var(--border)] pt-1">
                <span class="flex items-center gap-1.5 text-[var(--ink-secondary)]">
                  <span
                    class="inline-block h-0 w-2.5 border-t-2 border-dashed"
                    style="border-color:{overlay.stroke}"
                  ></span>
                  {overlay.label}
                </span>
                <span class="num mono font-semibold text-[var(--ink)]">
                  {tooltipInfo.ovVal.toFixed(0)}{overlay.unit}
                </span>
              </div>
            {/if}
          </div>
        </div>
      {/if}
    {/if}
  </div>
</section>
