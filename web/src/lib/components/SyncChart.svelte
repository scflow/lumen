<script lang="ts">
  import uPlot from 'uplot';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';

  export interface SeriesSpec {
    label: string;
    data: (number | null)[];
    stroke: string;
    fill?: string;
    unit?: string;
    dash?: number[];
  }

  let {
    title,
    subtitle = '',
    timestamps = [],
    series = [],
    height = 210,
    yMax,
    syncKey = 'lumen-sync',
  }: {
    title: string;
    subtitle?: string;
    timestamps: number[];
    series: SeriesSpec[];
    height?: number;
    yMax?: number;
    syncKey?: string;
  } = $props();

  let hostEl: HTMLDivElement | null = $state(null);
  let plot: uPlot | null = null;
  let hiddenIdx = $state<Record<number, boolean>>({});
  let hoverState = $state<{ idx: number; left: number; width: number } | null>(null);

  function toggleSeries(i: number) {
    const next = { ...hiddenIdx };
    if (next[i]) delete next[i];
    else next[i] = true;
    hiddenIdx = next;
  }

  function buildData(): uPlot.AlignedData {
    return [
      timestamps,
      ...series.map((s, i) =>
        hiddenIdx[i]
          ? new Array(timestamps.length).fill(null)
          : s.data.map((v) => (v == null ? null : v)),
      ),
    ] as uPlot.AlignedData;
  }

  function fmtTs(tsSec: number): string {
    const d = new Date(tsSec * 1000);
    const pad = (x: number) => String(x).padStart(2, '0');
    return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
  }

  function fmtVal(v: number, unit?: string): string {
    const s = v >= 100 ? v.toFixed(0) : v >= 10 ? v.toFixed(1) : v.toFixed(2);
    return `${s}${unit ?? ''}`;
  }

  let structSig = $derived(
    `${store.theme}|${i18n.lang}|${yMax ?? ''}|${height}|${series.map((s) => `${s.label}|${s.stroke}`).join(',')}`,
  );

  $effect(() => {
    void structSig;
    const el = hostEl;
    if (!el) return;

    const styles = getComputedStyle(document.documentElement);
    const gridColor = styles.getPropertyValue('--chart-grid').trim() || 'rgba(128,128,128,0.1)';
    const axisColor = styles.getPropertyValue('--chart-axis').trim() || '#86868b';

    const sync = uPlot.sync(syncKey);

    const opts: uPlot.Options = {
      width: Math.max(260, el.clientWidth),
      height,
      padding: [8, 8, 0, 0],
      legend: { show: false },
      cursor: {
        sync: { key: sync.key },
        drag: { x: true, y: false, uni: 50 },
        points: { size: 5 },
      },
      scales: {
        x: { time: true },
        y: yMax != null ? { range: [0, yMax] } : { auto: true },
      },
      axes: [
        {
          stroke: axisColor,
          grid: { stroke: gridColor, width: 1 },
          ticks: { stroke: gridColor, width: 1 },
          font: '11px -apple-system, BlinkMacSystemFont, sans-serif',
        },
        {
          stroke: axisColor,
          grid: { stroke: gridColor, width: 1 },
          ticks: { show: false },
          size: 46,
          font: '11px ui-monospace, SF Mono, monospace',
        },
      ],
      series: [
        { label: i18n.lang === 'zh' ? '时间' : 'Time' },
        ...series.map((s) => ({
          label: s.label,
          stroke: s.stroke,
          width: 1.65,
          dash: s.dash,
          fill: s.fill,
          points: { show: false },
          spanGaps: false,
        })),
      ],
      hooks: {
        setCursor: [
          (u) => {
            const idx = u.cursor.idx;
            const left = u.cursor.left;
            if (idx == null || left == null || left < 0 || idx < 0) {
              hoverState = null;
              return;
            }
            hoverState = {
              idx,
              left,
              width: u.over.clientWidth || el.clientWidth,
            };
          },
        ],
      },
    };

    plot?.destroy();
    plot = new uPlot(opts, buildData(), el);

    const ro = new ResizeObserver((entries) => {
      const w = Math.floor(entries[0]?.contentRect.width ?? 0);
      if (w > 120 && plot) {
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
    const data = buildData();
    if (plot) {
      plot.setData(data);
    }
  });

  let tooltipInfo = $derived.by(() => {
    if (!hoverState) return null;
    const idx = hoverState.idx;
    if (idx < 0 || idx >= timestamps.length) return null;
    const rows = series
      .map((s, i) => ({
        label: s.label,
        stroke: s.stroke,
        val: hiddenIdx[i] ? null : (s.data[idx] ?? null),
        unit: s.unit,
      }))
      .filter((r) => r.val != null);
    if (rows.length === 0) return null;
    const flipLeft = hoverState.left > hoverState.width * 0.58;
    return {
      time: fmtTs(timestamps[idx]),
      rows,
      flipLeft,
      left: hoverState.left,
      width: hoverState.width,
    };
  });
</script>

<div class="card p-4">
  <div class="mb-2.5 flex items-start justify-between gap-2">
    <div class="min-w-0">
      <h3 class="truncate text-[13.5px] font-semibold text-[var(--ink)]">{title}</h3>
      {#if subtitle}
        <p class="mt-0.5 truncate text-xs text-[var(--ink-muted)]">{subtitle}</p>
      {/if}
    </div>
    <div class="flex shrink-0 flex-wrap items-center justify-end gap-x-2.5 gap-y-1 text-[11.5px] text-[var(--ink-secondary)]">
      {#each series as s, i}
        {@const muted = Boolean(hiddenIdx[i])}
        <button
          type="button"
          onclick={() => toggleSeries(i)}
          class="inline-flex cursor-pointer items-center gap-1.5 whitespace-nowrap transition"
          style="opacity:{muted ? 0.35 : 1};text-decoration:{muted ? 'line-through' : 'none'}"
        >
          <span class="h-[2px] w-2.5 shrink-0 rounded-full" style="background:{s.stroke}"></span>
          <span>{s.label}</span>
        </button>
      {/each}
    </div>
  </div>

  <!-- Fixed-height container + floating tooltip eliminates ALL hover layout shift -->
  <div class="relative w-full" style="height:{height}px">
    <div bind:this={hostEl} class="w-full"></div>

    {#if tooltipInfo}
      <div
        class="pointer-events-none absolute top-2 z-20 min-w-[155px] max-w-[230px] rounded-[9px] border border-[var(--border-strong)] bg-[var(--surface)]/95 px-2.5 py-2 text-[11.5px] shadow-lg backdrop-blur-sm"
        style={tooltipInfo.flipLeft
          ? `right:${Math.max(10, tooltipInfo.width - tooltipInfo.left + 14)}px`
          : `left:${Math.min(Math.max(52, tooltipInfo.left + 58), Math.max(52, tooltipInfo.width - 170))}px`}
      >
        <div class="mono mb-1 border-b border-[var(--border)] pb-1 text-[10.5px] font-semibold text-[var(--ink-muted)]">
          {tooltipInfo.time}
        </div>
        <div class="space-y-0.5">
          {#each tooltipInfo.rows as row}
            <div class="flex items-center justify-between gap-3">
              <span class="flex min-w-0 items-center gap-1.5">
                <span class="h-2 w-2 shrink-0 rounded-full" style="background:{row.stroke}"></span>
                <span class="truncate text-[var(--ink-secondary)]">{row.label}</span>
              </span>
              <span class="num mono shrink-0 font-semibold text-[var(--ink)]">
                {fmtVal(row.val as number, row.unit)}
              </span>
            </div>
          {/each}
        </div>
      </div>
    {/if}
  </div>
</div>
