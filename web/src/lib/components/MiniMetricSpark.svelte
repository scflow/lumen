<script lang="ts">
  /**
   * High-density fixed-scale small-multiples sparkline for per-GPU comparison rows
   * and hero KPI strips. Sharing `yMin`/`yMax` across sibling GPU cards ensures
   * visually higher curves genuinely mean hotter / busier GPUs.
   */
  let {
    data = [],
    throttled = [],
    yMin = 0,
    yMax = 100,
    stroke = 'var(--ok)',
    fillOpacity = 0.08,
    height = 18,
    reported = true,
    unreportedLabel = '—',
  }: {
    data: (number | null)[];
    throttled?: boolean[];
    yMin?: number;
    yMax?: number;
    stroke?: string;
    fillOpacity?: number;
    height?: number;
    reported?: boolean;
    unreportedLabel?: string;
  } = $props();

  const uid = `ms-${Math.random().toString(36).slice(2, 8)}`;

  let geom = $derived.by(() => {
    if (!reported) return null;
    const valid = data.filter((v): v is number => v != null && Number.isFinite(v));
    if (valid.length === 0) return null;

    const lo = yMin;
    const hi = Math.max(lo + 0.01, yMax, ...valid);
    const span = hi - lo;
    const n = data.length;
    const den = Math.max(1, n - 1);

    const toY = (v: number) => {
      const pct = Math.max(0, Math.min(1, (v - lo) / span));
      return 92 - pct * 84;
    };

    if (valid.length === 1) {
      const y = toY(valid[0]);
      return {
        line: `M0,${y.toFixed(1)} L100,${y.toFixed(1)}`,
        area: fillOpacity > 0 ? `M0,${y.toFixed(1)} L100,${y.toFixed(1)} L100,100 L0,100 Z` : '',
        bands: [] as { x: number; w: number }[],
      };
    }

    let d = '';
    let firstX = -1;
    let lastX = -1;
    let penDown = false;
    for (let i = 0; i < n; i++) {
      const v = data[i];
      if (v == null || !Number.isFinite(v)) {
        penDown = false;
        continue;
      }
      const x = (i / den) * 100;
      const y = toY(v);
      if (firstX < 0) firstX = x;
      lastX = x;
      d += `${penDown ? 'L' : 'M'}${x.toFixed(1)},${y.toFixed(1)} `;
      penDown = true;
    }

    // Build throttle highlight bands if any sample in the window was throttled
    const bands: { x: number; w: number }[] = [];
    if (throttled.length === n) {
      let start = -1;
      for (let i = 0; i <= n; i++) {
        const on = i < n && Boolean(throttled[i]);
        if (on && start < 0) start = i;
        else if (!on && start >= 0) {
          const x0 = (start / den) * 100;
          const x1 = ((i - 1) / den) * 100;
          bands.push({ x: x0, w: Math.max(1.2, x1 - x0) });
          start = -1;
        }
      }
    }

    const line = d.trim();
    const area =
      fillOpacity > 0 && line && firstX >= 0
        ? `${line} L${lastX.toFixed(1)},100 L${firstX.toFixed(1)},100 Z`
        : '';
    return { line, area, bands };
  });
</script>

{#if !reported}
  <div
    class="flex items-center text-[10.5px] text-[var(--ink-muted)]"
    style="height:{height}px"
  >
    {unreportedLabel}
  </div>
{:else if geom}
  <svg
    viewBox="0 0 100 100"
    preserveAspectRatio="none"
    class="block w-full overflow-visible"
    style="height:{height}px"
  >
    {#if fillOpacity > 0}
      <defs>
        <linearGradient id={uid} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stop-color={stroke} stop-opacity={fillOpacity} />
          <stop offset="100%" stop-color={stroke} stop-opacity="0" />
        </linearGradient>
      </defs>
    {/if}

    <!-- Subtle baseline -->
    <line
      x1="0"
      y1="96"
      x2="100"
      y2="96"
      stroke="var(--border)"
      stroke-width="1"
      vector-effect="non-scaling-stroke"
    />

    {#each geom.bands as b}
      <rect x={b.x} y="0" width={b.w} height="96" fill="var(--crit)" fill-opacity="0.14" />
    {/each}

    {#if geom.area}
      <path d={geom.area} fill="url(#{uid})" />
    {/if}
    {#if geom.line}
      <path
        d={geom.line}
        fill="none"
        {stroke}
        stroke-width="1.35"
        vector-effect="non-scaling-stroke"
        stroke-linecap="round"
        stroke-linejoin="round"
      />
    {/if}
  </svg>
{:else}
  <div
    class="flex items-center"
    style="height:{height}px"
  >
    <div class="h-px w-full bg-[var(--border)]"></div>
  </div>
{/if}
