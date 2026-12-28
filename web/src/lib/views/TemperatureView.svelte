<script lang="ts">
  import { ChevronRight, Thermometer, TriangleAlert } from 'lucide-svelte';
  import SyncChart from '../components/SyncChart.svelte';
  import GlassSegments from '../liquid-glass/GlassSegments.svelte';
  import { i18n } from '../i18n.svelte';
  import { tr, when } from '../monitor/common';
  import { store } from '../store.svelte';

  type Series = {
    peaks: (number | null)[];
    peak: number;
    peak_at: number;
    mean: number;
    last_at: number;
    five_min_ago: number | null;
    events: number;
  };
  type History = { start: number; end: number; step: number; series: Record<string, Series> };
  type Group = 'cpu' | 'gpu' | 'vram' | 'nvme' | 'other';
  const order: Group[] = ['cpu', 'gpu', 'vram', 'nvme', 'other'];
  const colors = ['var(--chart-1)', 'var(--chart-2)', 'var(--chart-4)', 'var(--chart-3)', 'var(--chart-6)', 'var(--chart-5)'];
  const names = $derived({
    cpu: tr('CPU 封装', 'CPU package'), gpu: 'GPU',
    vram: tr('GPU 显存', 'GPU memory'), nvme: 'NVMe', other: tr('其他', 'Other'),
  });
  let history = $state.raw<History | null>(null);
  let failed = $state(false);
  let group = $state<Group | 'all'>('all');
  let selected = $state('');
  const snap = $derived(store.snapshot);
  const online = $derived(store.connected && store.currentHostSummary?.online &&
    !store.currentHostSummary.collection_issues?.some(issue => issue.source === 'system'));

  function choose(value: Group | 'all') {
    selected = '';
    group = value;
  }

  $effect(() => {
    void store.hostId;
    choose('all');
  });

  $effect(() => {
    const host = store.hostId;
    const range = store.range;
    const controller = new AbortController();
    history = null;
    failed = false;
    let busy = false;
    async function refresh() {
      if (busy) return;
      busy = true;
      try {
        const res = await fetch('/api/v1/hosts/' + encodeURIComponent(host) + '/temperatures?range=' + range,
          { signal: controller.signal });
        if (!res.ok) throw new Error();
        const data: History = await res.json();
        if (!controller.signal.aborted) {
          history = data;
          failed = false;
        }
      } catch {
        if (!controller.signal.aborted) failed = true;
      } finally {
        busy = false;
      }
    }
    void refresh();
    const timer = window.setInterval(() => { if (!document.hidden) void refresh(); }, range === '7d' ? 30000 : 10000);
    return () => { controller.abort(); clearInterval(timer); };
  });

  function label(kind: string, device: string) {
    switch (kind) {
      case 'cpu': return device === 'CPU' ? device : 'CPU ' + device;
      case 'core': return 'CPU ' + device + tr(' 最热核心', ' hottest core');
      case 'gpu': return 'GPU ' + device + tr(' 核心', ' core');
      case 'gpu_zone': return tr('GPU 热区', 'GPU thermal zone') + ' · ' + device;
      case 'vram': return 'GPU ' + device + tr(' 显存', ' memory');
      case 'board': return device.startsWith('pch_') ? tr('芯片组', 'Chipset') : device;
      case 'nic': return tr('网卡 ', 'NIC ') + device;
      case 'wifi': return 'Wi-Fi · ' + device;
      default: return device;
    }
  }

  function temp(value: number | null | undefined) {
    return value == null ? '—' : Number(value.toFixed(1)) + ' °C';
  }

  const timestamps = $derived.by(() => {
    const h = history;
    if (!h) return [];
    return Array.from({ length: Math.floor((h.end - h.start) / h.step) + 1 }, (_, i) => h.start + i * h.step);
  });
  const rows = $derived.by(() => {
    const live = new Map((snap?.temperatures ?? []).map(s => [s.id, s]));
    const ids = new Set([...live.keys(), ...Object.keys(history?.series ?? {})]);
    return [...ids].map(id => {
      const kind = id.split(':')[0];
      const device = id.slice(kind.length + 1);
      const key: Group = kind === 'core' ? 'cpu' : kind === 'aux' ? 'nvme' : kind === 'gpu_zone' ? 'gpu'
        : order.find(k => k === kind) ?? 'other';
      const sensor = live.get(id);
      const current = online ? sensor?.celsius ?? null : null;
      const stat = history?.series[id];
      const reference = stat?.five_min_ago;
      const delta = reference == null || current == null ? null : current - reference;
      const gpu = (kind === 'gpu' || kind === 'vram') ? snap?.gpus.find(g => String(g.index) === device) : null;
      return { id, kind, device, key, sensor, current, stat, delta, gpu, name: label(kind, device),
        color: colors[order.indexOf(key)], warning: current != null && sensor?.critical_c != null && current >= sensor.critical_c,
        data: stat?.peaks ?? timestamps.map(() => null) };
    }).sort((a, b) => order.indexOf(a.key) - order.indexOf(b.key) ||
      Number(a.kind !== a.key) - Number(b.kind !== b.key) || a.id.localeCompare(b.id, 'en', {numeric:true}));
  });

  const groups = $derived.by(() => order.flatMap(key => {
    const members = rows.filter(r => r.key === key);
    if (!members.length) return [];
    const main = members.filter(r => r.kind === key || r.kind === 'gpu_zone');
    const devices = main.length ? main : members;
    const hottest = devices.filter(r => r.current != null).sort((a,b) => b.current! - a.current!)[0];
    const name = key === 'other' && devices.length === 1 ? devices[0].name : names[key];
    return [{ key, name, hottest, devices, color: devices[0].color }];
  }));
  const options = $derived([{ value: 'all' as const, label: tr('全部', 'All') },
    ...groups.map(g => ({ value: g.key, label: names[g.key] }))]);
  const active = $derived(groups.some(g => g.key === group) ? group : 'all');
  const visible = $derived(rows.filter(r => active === 'all' || r.key === active));
  const focus = $derived(visible.find(r => r.id === selected));
  const singleGroup = $derived(groups.length === 1 && rows.length <= 6);
  const cards = $derived(singleGroup
    ? rows.map((r, i) => ({ key: r.key, id: r.id, name: r.name, color: colors[i],
        current: r.current, warning: r.warning, caption: r.sensor?.source ?? tr('仅历史', 'History only') }))
    : groups.map(g => ({ key: g.key, id: '', name: g.name, color: g.color,
        current: g.hottest?.current, warning: g.hottest?.warning,
        caption: !g.hottest ? tr('仅历史', 'History only') :
          (g.hottest.kind === 'gpu' || g.hottest.kind === 'vram') ? 'GPU ' + g.hottest.device : g.hottest.name })));
  const comparison = $derived(focus ? rows.filter(r => r.device === focus.device &&
    (r.key === focus.key || (['gpu','vram'].includes(r.key) && ['gpu','vram'].includes(focus.key)))) : visible);

  function lineColor(r: typeof rows[number]) {
    if (focus && ['gpu', 'vram'].includes(r.key) && !singleGroup) return r.color;
    if (singleGroup) return colors[rows.indexOf(r)];
    if (!focus && active === 'all') return r.color;
    const i = comparison.indexOf(r);
    return i < 0 ? r.color : colors[(order.indexOf(r.key) + i) % colors.length];
  }

  const lines = $derived.by(() => {
    if (focus || active !== 'all' || singleGroup) {
      return comparison.map((r, i) => ({
        label: r.name, stroke: lineColor(r), unit: ' °C', data: r.data, current: r.current,
        dash: i >= colors.length ? [5, 3] : undefined,
      }));
    }
    return groups.map(g => {
      const winners = timestamps.map((_, i) => {
        let winner: typeof rows[number] | undefined;
        for (const device of g.devices) {
          const value = device.data[i];
          if (value != null && value > (winner?.data[i] ?? -Infinity)) winner = device;
        }
        return winner;
      });
      return { label: g.name, stroke: g.color, unit: ' °C',
        data: winners.map((r, i) => r?.data[i] ?? null),
        hoverLabels: winners.map(r => r?.name ?? null) };
    });
  });
  const throttled = $derived(rows.filter(r => r.stat?.events));
</script>

<div class="view-stack temperatures">
  {#if failed}
    <div role="alert" class="warning">{tr('无法刷新温度历史，将自动重试。', 'Could not load temperature history. Retrying automatically.')}</div>
  {/if}
  {#if !rows.length}
    <div class="card flex min-h-56 flex-col items-center justify-center gap-3 p-6 text-center text-[var(--ink-muted)]">
      <Thermometer size={32} strokeWidth={1.4}/>
      {#if !history && !failed}
        {i18n.t('common.collecting')}
      {:else if !online}
        {tr('节点离线，所选时间内没有温度记录。', 'Offline. No temperature history in this range.')}
      {:else if snap?.gpu_fallback}
        {tr('当前无法读取温度。请在「硬件与驱动」中检查采集状态。', 'Temperature unavailable. Check Hardware & drivers for details.')}
      {:else}
        {tr('当前节点未提供可读取的温度传感器。', 'This node exposes no readable temperature sensors.')}
      {/if}
    </div>
  {:else}
    {#key store.hostId + active + selected}
      <SyncChart title={tr('温度趋势', 'Temperature trends')} {timestamps} series={lines}
        showLegend={!!focus || active !== 'all'} height={204} isolatedPoints>
        {#snippet summary()}
          <div class="groups" style:--columns={cards.length}>
            {#each cards as card}
              {@const pressed = card.id ? focus?.id === card.id : card.key === active}
              <button type="button" class="readout" style:--metric-color={card.color}
                aria-pressed={pressed} onclick={() => {
                  if (card.id) selected = pressed ? '' : card.id;
                  else choose(pressed ? 'all' : card.key);
                }}>
                <span class="metric-label"><span class="line"></span>{card.name}</span>
                <span class="metric-value" class:hot={card.warning}>
                  {card.current != null ? Number(card.current.toFixed(1)) : '—'}<small>°C</small>
                </span>
                <span class="metric-caption" title={card.caption}>{card.caption}</span>
              </button>
            {/each}
          </div>
        {/snippet}
      </SyncChart>
    {/key}

    {#if throttled.length}
      <div role="status" class="warning">
        <TriangleAlert size={16}/>{tr('区间内热限频', 'Thermal throttling in range')}
        {#each throttled as row}
          <span>{row.name} · {row.stat!.events}{row.kind === 'gpu' ? tr(' 个采样点',' samples') : tr(' 次',' events')}</span>
        {/each}
      </div>
    {/if}

    <section class="card overflow-hidden">
      <div class="card-header">
        <div class="flex flex-wrap items-center gap-2">
          <h2>{tr('传感器', 'Sensors')}</h2><span class="tag tag-neutral">{visible.length}</span>
          {#if snap?.gpu_fallback?.kind === 'matched_nvml'}
            <span class="tag tag-warn">{i18n.t('gpu.compatible')}</span>
          {/if}
          {#if !online}<span class="muted">{tr('离线 · 仅显示历史', 'Offline · history only')}</span>{/if}
        </div>
        {#if groups.length > 1}
          <div class="max-w-full overflow-x-auto">
            <GlassSegments size="sm" label={tr('传感器分类', 'Sensor group')} value={active} {options} onChange={choose}/>
          </div>
        {/if}
      </div>
      <div class="overflow-x-auto">
        <table class="tbl num">
          <thead>
            <tr>
              <th>{tr('设备', 'Device')}</th>
              <th class="text-right">{tr('当前', 'Current')}</th>
              <th class="text-right">{tr('5 分钟变化', '5 min change')}</th>
              <th class="text-right">{tr('平均', 'Mean')}</th>
              <th class="text-right">{tr('峰值', 'Peak')}</th>
              <th class="text-right">{tr('峰值时间', 'Peak time')}</th>
              <th class="text-right">{tr('临界值', 'Critical')}</th>
            </tr>
          </thead>
          <tbody>
            {#each visible as r (r.id)}
              {@const open = focus?.id === r.id}
              <tr class:open>
                <td>
                  <button type="button" aria-expanded={open} onclick={() => selected = open ? '' : r.id}>
                    <ChevronRight size={14}/><span class="dot" style:background={lineColor(r)}></span>{r.name}
                  </button>
                </td>
                <td class="text-right" class:hot={r.warning}><strong>{temp(r.current)}</strong></td>
                <td class="text-right" class:muted={r.delta == null}>
                  {r.delta != null && r.delta > 0 ? '+' : ''}{temp(r.delta)}
                </td>
                <td class="text-right">{temp(r.stat?.mean)}</td>
                <td class="text-right">{temp(r.stat?.peak)}</td>
                <td class="text-right muted">{r.stat ? when(r.stat.peak_at) : '—'}</td>
                <td class="text-right muted">{temp(r.sensor?.critical_c)}</td>
              </tr>
              {#if open}
                <tr class="details">
                  <td colspan="7">
                    <div class="flex flex-wrap items-center gap-x-5 gap-y-1">
                      {#if r.sensor}<span>{r.sensor.source}</span>{/if}
                      {#if online && r.current != null && r.sensor?.critical_c != null}
                        <span>{tr('距临界值 ', 'Thermal margin ')}{temp(r.sensor.critical_c - r.current)}</span>
                      {/if}
                      {#if r.gpu && online}
                        {#if r.gpu.util_pct != null}<span>{tr('利用率 ', 'Utilization ')}{r.gpu.util_pct}%</span>{/if}
                        {#if r.gpu.power_w != null}<span>{tr('功耗 ', 'Power ')}{r.gpu.power_w} W</span>{/if}
                      {/if}
                      {#if r.stat || r.sensor}
                        <span>{tr('最后采样 ', 'Last sample ')}{when(r.sensor && snap ? snap.at_ms / 1000 : r.stat!.last_at)}</span>
                      {/if}
                    </div>
                  </td>
                </tr>
              {/if}
            {/each}
          </tbody>
        </table>
      </div>
    </section>
  {/if}
</div>

<style>
  .temperatures { font-size: 13px; }
  .groups { display: grid; grid-template-columns: repeat(var(--columns), minmax(0, 1fr)); margin-top: 10px; border-block: 1px solid var(--border); }
  .readout { gap: 5px; padding-block: 13px; cursor: pointer; }
  .readout:hover { background: var(--surface-hover); }
  .readout[aria-pressed=true] { background: var(--accent-soft); }
  .metric-label { overflow-wrap: anywhere; }
  .metric-caption { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .line { width: 16px; flex: none; border-top: 2px solid var(--metric-color); }
  .dot { width: 7px; height: 7px; border-radius: 50%; }
  td { white-space: nowrap; }
  td button { display: flex; align-items: center; gap: 8px; cursor: pointer; font-weight: 550; }
  td button :global(svg) { color: var(--ink-muted); }
  .open button :global(svg) { transform: rotate(90deg); }
  .open, .details { background: var(--surface-muted); }
  .details td { white-space: normal; overflow-wrap: anywhere; }
  .details, .muted { color: var(--ink-muted); font-size: 12px; }
  .hot { color: var(--crit); }
  .warning { display: flex; align-items: center; flex-wrap: wrap; gap: 8px 14px; background: var(--warn-soft);
    color: var(--warn); border-radius: 9px; padding: 10px var(--panel-inset); }
  @container workspace (max-width: 48rem) {
    .readout { padding: 11px 9px; }
    .metric-label { gap: 5px; font-size: 12px; }
    .line { width: 10px; }
  }
  @container workspace (max-width: 35rem) {
    .groups { grid-template-columns: repeat(2, minmax(0, 1fr)); }
    .readout:nth-child(odd) { border-left: 0; }
    .readout:nth-child(n+3) { border-top: 1px solid var(--border); }
    .readout:last-child:nth-child(odd) {
      grid-column: 1 / -1; flex-direction: row; align-items: center; gap: 12px;
    }
    .readout:last-child:nth-child(odd) .metric-caption { margin: 0 0 0 auto; }
  }
</style>
