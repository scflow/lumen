<script lang="ts">
  import { i18n } from '../i18n.svelte';

  let {
    primary = [],
    secondary = [],
    colorA = 'var(--chart-1)',
    colorB = 'var(--chart-4)',
    height = 42,
  }: {
    primary: (number | null)[];
    secondary?: (number | null)[];
    colorA?: string;
    colorB?: string;
    height?: number;
  } = $props();

  const uid = `sp-${Math.random().toString(36).slice(2, 8)}`;

  let calc = $derived.by(() => {
    const nums = [...primary, ...secondary].filter(
      (v): v is number => v != null && Number.isFinite(v),
    );
    if (nums.length < 2) return null;
    const max = Math.max(0.01, ...nums);
    const n = Math.max(primary.length, secondary.length);
    const den = Math.max(1, n - 1);

    const buildPath = (arr: (number | null)[]) => {
      let d = '';
      let penDown = false;
      arr.forEach((v, i) => {
        if (v == null || !Number.isFinite(v)) {
          penDown = false;
          return;
        }
        const x = (i / den) * 100;
        const y = 94 - (v / max) * 86;
        d += `${penDown ? 'L' : 'M'}${x.toFixed(1)},${y.toFixed(1)} `;
        penDown = true;
      });
      return d.trim();
    };

    const lineA = buildPath(primary);
    const areaA = lineA ? `${lineA} L100,100 L0,100 Z` : '';
    const lineB = secondary.length ? buildPath(secondary) : '';
    return { lineA, areaA, lineB };
  });
</script>

{#if calc}
  <svg
    viewBox="0 0 100 100"
    preserveAspectRatio="none"
    class="w-full overflow-visible"
    style="height:{height}px"
  >
    <defs>
      <linearGradient id={uid} x1="0" y1="0" x2="0" y2="1">
        <stop offset="0%" stop-color={colorA} stop-opacity="0.16" />
        <stop offset="100%" stop-color={colorA} stop-opacity="0.0" />
      </linearGradient>
    </defs>
    {#if calc.areaA}
      <path d={calc.areaA} fill="url(#{uid})" />
    {/if}
    {#if calc.lineA}
      <path
        d={calc.lineA}
        fill="none"
        stroke={colorA}
        stroke-width="1.5"
        vector-effect="non-scaling-stroke"
        stroke-linecap="round"
        stroke-linejoin="round"
      />
    {/if}
    {#if calc.lineB}
      <path
        d={calc.lineB}
        fill="none"
        stroke={colorB}
        stroke-width="1.35"
        stroke-dasharray="3 2.5"
        vector-effect="non-scaling-stroke"
      />
    {/if}
  </svg>
{:else}
  <div
    class="flex items-center text-[11px] text-[var(--ink-muted)]"
    style="height:{height}px"
  >
    {i18n.t('common.collecting')}
  </div>
{/if}
