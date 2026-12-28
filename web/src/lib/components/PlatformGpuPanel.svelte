<script lang="ts">
  import { Activity, Cpu, Gauge, MemoryStick, Moon, Timer } from 'lucide-svelte';
  import { fmtBytes } from '../format';
  import { tr } from '../monitor/common';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';
  import type { PlatformGpu } from '../types';

  let { gpu, compact = false }: { gpu: PlatformGpu; compact?: boolean } = $props();
  const online = $derived(store.connected && store.currentHostSummary?.online);
  const asleep = $derived(gpu.runtime_status === 'suspended');
  const pci = $derived(gpu.bus === 'pci');
  const hasClock = $derived(gpu.current_hz != null || gpu.min_hz != null || gpu.max_hz != null);
  const hasTime = $derived(gpu.active_ms != null || gpu.suspended_ms != null);
  const hasReadings = $derived(gpu.runtime_status || hasClock || hasTime || gpu.util_pct != null || gpu.vram_total_bytes != null);
  const driver = $derived(gpu.driver ?? tr('未绑定驱动', 'No driver bound'));
  const states: Record<string, string> = $derived({
    active: tr('已唤醒', 'Awake'), suspended: tr('休眠', 'Suspended'),
    resuming: tr('唤醒中', 'Resuming'), suspending: tr('休眠中', 'Suspending'),
    error: tr('异常', 'Error'), unsupported: tr('不支持', 'Unsupported'),
  });
  const status = $derived(states[gpu.runtime_status ?? ''] ?? tr('未知', 'Unknown'));
  const frequencyLabel = $derived(gpu.driver === 'xe' ? tr('GT0 实际频率', 'GT0 actual clock')
    : gpu.driver === 'i915' ? tr('实际频率', 'Actual clock')
    : asleep ? tr('保留档位', 'Retained clock') : tr('频率档位', 'Clock setting'));
  const mhz = (hz: number) => Number((hz / 1e6).toFixed(1));

  function duration(ms: number | null) {
    if (ms === null) return ['—', ''];
    if (ms < 1000) return [String(ms), 'ms'];
    if (ms < 60000) return [String(Number((ms / 1000).toFixed(1))), tr('秒', 's')];
    if (ms < 3600000) return [String(Math.floor(ms / 60000)), tr('分钟', 'min')];
    return [String(Number((ms / 3600000).toFixed(1))), tr('小时', 'h')];
  }
</script>

<section class="card overflow-hidden">
  <div class="card-header">
    <h2 class="flex flex-wrap items-center gap-2">
      <Cpu size={17}/>{gpu.name}
      <span class="tag tag-neutral">{pci ? 'PCI' : tr('集成显卡', 'Integrated GPU')}</span>
      {#if !online}<span class="tag tag-neutral">{tr('上次采样', 'Last sample')}</span>{/if}
    </h2>
    <button class="cursor-pointer text-xs font-medium text-[var(--accent)] hover:underline"
      onclick={() => store.setTab(compact ? 'gpu' : 'hardware')}>
      {compact ? i18n.t('overview.view_all') : i18n.t('nav.hardware')}
    </button>
  </div>
  {#if compact}
    <div class="summary num">
      {#if gpu.runtime_status}<strong>{status}</strong>{/if}
      <span>{tr('驱动', 'Driver')} <b>{driver}</b></span>
      {#if gpu.util_pct != null}<span>{tr('利用率', 'Utilization')} <b>{gpu.util_pct}%</b></span>{/if}
      {#if gpu.current_hz != null}
        <span>{frequencyLabel} <b>{mhz(gpu.current_hz)} MHz</b></span>
      {/if}
      {#if gpu.vram_used_bytes != null && gpu.vram_total_bytes != null}
        <span>{tr('显存', 'VRAM')} <b>{fmtBytes(gpu.vram_used_bytes)} / {fmtBytes(gpu.vram_total_bytes)}</b></span>
      {:else if !pci}
        <span>{tr('共享系统内存', 'Shared system memory')}</span>
      {:else}
        <span class="mono">{gpu.id}</span>
      {/if}
    </div>
  {:else}
    {#if hasReadings}
      <div class="metrics">
        {#if gpu.runtime_status}
          <div class="readout" style="--metric-color:var(--chart-1)">
            <div class="metric-label"><Cpu size={16}/>{tr('电源状态', 'Power state')}</div>
            <div class="metric-value">{status}</div>
          </div>
        {/if}
        {#if gpu.util_pct != null}
          <div class="readout" style="--metric-color:var(--chart-5)">
            <div class="metric-label"><Activity size={16}/>{tr('利用率', 'Utilization')}</div>
            <div class="metric-value">{gpu.util_pct}<small>%</small></div>
          </div>
        {/if}
        {#if hasClock}
          <div class="readout" style="--metric-color:var(--chart-2)">
            <div class="metric-label"><Gauge size={16}/>{gpu.current_hz != null ? frequencyLabel : tr('频率限制', 'Clock limits')}</div>
            {#if gpu.current_hz != null}
              <div class="metric-value">{mhz(gpu.current_hz)}<small>MHz</small></div>
            {/if}
            {#if gpu.min_hz != null || gpu.max_hz != null}
              <div class="metric-caption">
                {#if gpu.min_hz != null && gpu.max_hz != null}
                  {mhz(gpu.min_hz)}–{mhz(gpu.max_hz)} MHz
                {:else if gpu.min_hz != null}
                  {tr('下限', 'Min')} {mhz(gpu.min_hz)} MHz
                {:else if gpu.max_hz != null}
                  {tr('上限', 'Max')} {mhz(gpu.max_hz)} MHz
                {/if}
              </div>
            {/if}
          </div>
        {/if}
        {#if gpu.vram_total_bytes != null}
          <div class="readout" style="--metric-color:var(--chart-2)">
            <div class="metric-label"><MemoryStick size={16}/>{gpu.vram_used_bytes != null ? tr('已用显存', 'VRAM used') : tr('显存总量', 'Total VRAM')}</div>
            <div class="metric-value">{fmtBytes(gpu.vram_used_bytes ?? gpu.vram_total_bytes)}</div>
            {#if gpu.vram_used_bytes != null}<div class="metric-caption">{tr('总量', 'Total')} {fmtBytes(gpu.vram_total_bytes)}</div>{/if}
          </div>
        {/if}
        {#each [gpu.active_ms, gpu.suspended_ms] as ms, i}
          {@const Icon = i === 0 ? Timer : Moon}
          {@const value = duration(ms)}
          {#if ms != null}
            <div class="readout" style:--metric-color={i === 0 ? 'var(--chart-3)' : 'var(--chart-4)'}>
              <div class="metric-label"><Icon size={16}/>{i === 0 ? tr('累计唤醒', 'Time awake') : tr('累计休眠', 'Time suspended')}</div>
              <div class="metric-value">{value[0]}<small>{value[1]}</small></div>
              {#if ms >= 1000}<div class="metric-caption">{ms.toLocaleString(i18n.lang === 'zh' ? 'zh-CN' : 'en-US')} ms</div>{/if}
            </div>
          {/if}
        {/each}
      </div>
    {/if}
    {#if gpu.frequencies_hz.length || gpu.governor}
      <div class="clocks">
        <div class="flex flex-wrap items-center justify-between gap-2">
          {#if gpu.frequencies_hz.length}<strong>{tr('可用频率', 'Available clocks')} (MHz)</strong>{/if}
          {#if gpu.governor}<span>{tr('调频策略', 'Governor')} <b class="mono">{gpu.governor}</b></span>{/if}
        </div>
        {#if gpu.frequencies_hz.length}
          <ul class="num">
            {#each gpu.frequencies_hz as hz}
              <li class:selected={hz === gpu.current_hz}>
                <span></span>{mhz(hz)}
              </li>
            {/each}
          </ul>
        {/if}
      </div>
    {/if}
    <div class="foot">
      <p class="flex flex-wrap gap-x-6">
        <span>{tr('驱动', 'Driver')} <b class="mono">{driver}</b></span>
        <span>{tr('设备', 'Device')} <b class="mono">{gpu.id}</b></span>
      </p>
      {#if !hasReadings && !gpu.governor && !gpu.frequencies_hz.length}
        <p>{tr('当前没有可读取的实时指标。', 'No live readings are available.')}</p>
      {/if}
      {#if gpu.active_ms != null}
        <p>{tr('唤醒时长由内核电源管理统计，包含空闲时间。', 'Kernel power management counts idle time while the device is awake.')}</p>
      {/if}
      {#if asleep && gpu.current_hz != null}
        <p>{tr('GPU 休眠时，驱动保留的档位不代表实际运行频率。', 'The retained setting does not indicate a running clock while the GPU is suspended.')}</p>
      {/if}
    </div>
  {/if}
</section>

<style>
  .summary, .clocks, .foot { font-size: 13px; padding: 15px var(--panel-inset); color: var(--ink-muted); }
  .summary { display: flex; flex-wrap: wrap; align-items: baseline; gap: 8px 24px; overflow-wrap: anywhere; }
  b, strong { font-weight: 550; color: var(--ink); }
  .summary strong { font-size: 15px; }
  .summary b, .clocks b, .foot b { margin-left: 4px; }
  .metrics { display: flex; flex-wrap: wrap; gap: 1px; background: var(--border); }
  .metrics .readout { flex: 1 1 140px; overflow-wrap: anywhere; border: 0; background: var(--surface); }
  .metric-value { flex-wrap: wrap; font-size: clamp(20px, 2vw, 28px); }
  .clocks, .foot { border-top: 1px solid var(--border); }
  ul { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(100%, 38px), 1fr)); gap: 12px 4px; margin: 18px 0 0; list-style: none; padding: 0; }
  li { text-align: center; font-size: 12px; }
  li span { height: 6px; display: block; margin-bottom: 7px; border-radius: 4px; background: var(--border); }
  li.selected { color: var(--accent); font-weight: 650; }
  li.selected span { background: var(--accent); }
  .foot { font-size: 12px; line-height: 1.7; overflow-wrap: anywhere; }
  .foot p:first-child { margin-bottom: 4px; }
</style>
