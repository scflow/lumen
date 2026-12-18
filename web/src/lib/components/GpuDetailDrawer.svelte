<script lang="ts">
  import { Cpu, Eye, EyeOff, X } from 'lucide-svelte';
  import { fmtElapsed, fmtVram, gpuServiceLabel, sevColor } from '../format';
  import { i18n } from '../i18n.svelte';
  import { drawer, focusPanel, scrim } from '../overlay';
  import { store } from '../store.svelte';
  import type { GpuDevice } from '../types';
  import SyncChart from './SyncChart.svelte';

  let {
    gpuIndex,
    onClose,
    onSelectGpu,
  }: {
    gpuIndex: number | null;
    onClose: () => void;
    onSelectGpu: (idx: number) => void;
  } = $props();

  let hideWddmZero = $state(true);

  let gpus = $derived(store.snapshot?.gpus ?? []);
  let gpu = $derived<GpuDevice | null>(
    gpuIndex == null ? null : (gpus.find((g) => g.index === gpuIndex) ?? null),
  );
  let hist = $derived(store.history);
  let ts = $derived(hist?.timestamps ?? []);
  let series = $derived(gpu ? hist?.gpu_series?.[String(gpu.index)] ?? null : null);

  let vramTotalGb = $derived(gpu ? Math.max(1, Number((gpu.vram_total_mb / 1024).toFixed(1))) : 24);
  let vramPct = $derived(
    gpu && gpu.vram_total_mb > 0 ? (gpu.vram_used_mb / gpu.vram_total_mb) * 100 : 0,
  );
  let hasFanHistory = $derived(
    (series?.fan_pct ?? []).some((v) => v != null) || gpu?.fan_pct != null,
  );

  let wddmZeroCount = $derived(
    (gpu?.processes ?? []).filter((p) => p.used_vram_mb <= 0).length,
  );
  let visibleProcs = $derived(
    (gpu?.processes ?? []).filter((p) => !(hideWddmZero && p.used_vram_mb <= 0)),
  );
</script>

{#if gpu}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="fixed inset-0 z-40 flex justify-end overflow-hidden p-2 sm:p-[var(--app-gutter)]"
    onclick={onClose}
    onkeydown={(e) => e.key === 'Escape' && onClose()}
  >
    <div class="glass-scrim pointer-events-none absolute inset-0" aria-hidden="true" transition:scrim></div>
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="gpu-detail-title"
      tabindex="-1"
      onclick={(e) => e.stopPropagation()}
      class="overlay-panel relative flex h-full min-w-0 w-full max-w-[820px] flex-col overflow-hidden"
      transition:drawer
      use:focusPanel
    >
      <!-- Header -->
      <div class="flex shrink-0 flex-wrap items-center justify-between gap-3 border-b border-[var(--border)] px-4 py-3.5 sm:px-5">
        <div class="min-w-0">
          <div class="flex flex-wrap items-center gap-2">
            <Cpu class="h-4 w-4 text-[var(--accent)]" />
            <span class="mono text-xs font-semibold text-[var(--ink-muted)]">GPU {gpu.index}</span>
            <h2 id="gpu-detail-title" class="truncate text-[15px] font-semibold text-[var(--ink)]">{gpu.name}</h2>
            {#if gpu.pstate}
              <span class="tag tag-neutral mono">{gpu.pstate}</span>
            {/if}
            {#if gpu.throttle_reasons.length > 0}
              <span class="tag tag-crit">{gpu.throttle_reasons.join(', ')}</span>
            {/if}
          </div>
          <p class="mono mt-0.5 truncate text-[11px] text-[var(--ink-muted)]">
            {#if gpu.pci_bus_id}{gpu.pci_bus_id} · {/if}
            {#if gpu.pcie_gen && gpu.pcie_width}PCIe Gen{gpu.pcie_gen} ×{gpu.pcie_width} · {/if}
            {gpu.uuid}
          </p>
        </div>

        <div class="flex max-w-full items-center gap-2">
          {#if gpus.length > 1}
            <div class="seg-track min-w-0 overflow-x-auto">
              {#each gpus as item}
                <button
                  type="button"
                  class="seg-btn mono !px-2 !text-[11px]"
                  data-active={item.index === gpu.index}
                  onclick={() => onSelectGpu(item.index)}
                >
                  #{item.index}
                </button>
              {/each}
            </div>
          {/if}
          <button
            type="button"
            onclick={onClose}
            class="inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-[7px] text-[var(--ink-muted)] transition hover:bg-[var(--surface-hover)] hover:text-[var(--ink)]"
            aria-label={i18n.lang === 'zh' ? '关闭' : 'Close'}
          >
            <X class="h-4 w-4" />
          </button>
        </div>
      </div>

      <!-- Scrollable Detail Body -->
      <div class="min-h-0 flex-1 space-y-4 overflow-y-auto overscroll-contain p-4 sm:p-5">
        <!-- Live Spec Summary -->
        <div class="card p-4">
          <div class="num mb-1.5 flex items-baseline justify-between text-xs">
            <span class="font-medium text-[var(--ink-secondary)]">{i18n.t('gpu.vram')}</span>
            <span class="font-semibold text-[var(--ink)]">
              {fmtVram(gpu.vram_used_mb)} / {fmtVram(gpu.vram_total_mb)} ({vramPct.toFixed(1)}%)
            </span>
          </div>
          <div class="h-[6px] overflow-hidden rounded-full bg-[var(--surface-hover)]">
            <div
              class="h-full rounded-full transition-all duration-300"
              style="width:{Math.min(100, vramPct)}%;background:{sevColor(vramPct)}"
            ></div>
          </div>

          <div class="num mt-3.5 grid grid-cols-3 gap-2 sm:grid-cols-6">
            <div class="rounded-[8px] border border-[var(--border)] bg-[var(--surface-muted)] px-2.5 py-2">
              <div class="text-[10.5px] text-[var(--ink-muted)]">{i18n.t('gpu.util')}</div>
              <div class="mt-0.5 text-[13px] font-semibold">
                {gpu.util_pct != null ? `${gpu.util_pct.toFixed(0)}%` : '—'}
              </div>
            </div>
            <div class="rounded-[8px] border border-[var(--border)] bg-[var(--surface-muted)] px-2.5 py-2">
              <div class="text-[10.5px] text-[var(--ink-muted)]">
                {i18n.lang === 'zh' ? '显存带宽' : 'Mem Util'}
              </div>
              <div class="mt-0.5 text-[13px] font-semibold">
                {gpu.mem_util_pct != null ? `${gpu.mem_util_pct.toFixed(0)}%` : '—'}
              </div>
            </div>
            <div class="rounded-[8px] border border-[var(--border)] bg-[var(--surface-muted)] px-2.5 py-2">
              <div class="text-[10.5px] text-[var(--ink-muted)]">{i18n.t('gpu.temp')}</div>
              <div class="mt-0.5 text-[13px] font-semibold">
                {gpu.temp_c != null ? `${gpu.temp_c.toFixed(0)}°C` : '—'}
              </div>
            </div>
            <div class="rounded-[8px] border border-[var(--border)] bg-[var(--surface-muted)] px-2.5 py-2">
              <div class="text-[10.5px] text-[var(--ink-muted)]">{i18n.t('gpu.power')}</div>
              <div class="mt-0.5 text-[13px] font-semibold">
                {gpu.power_w != null ? `${gpu.power_w.toFixed(0)}W` : '—'}
              </div>
              {#if gpu.power_limit_w}
                <div class="text-[10px] text-[var(--ink-muted)]">/ {gpu.power_limit_w.toFixed(0)}W</div>
              {/if}
            </div>
            <div class="rounded-[8px] border border-[var(--border)] bg-[var(--surface-muted)] px-2.5 py-2">
              <div class="text-[10.5px] text-[var(--ink-muted)]">{i18n.t('gpu.clock')}</div>
              <div class="mt-0.5 text-[13px] font-semibold">
                {gpu.clock_mhz != null ? `${gpu.clock_mhz}M` : '—'}
              </div>
              {#if gpu.mem_clock_mhz}
                <div class="text-[10px] text-[var(--ink-muted)]">Mem {gpu.mem_clock_mhz}M</div>
              {/if}
            </div>
            <div class="rounded-[8px] border border-[var(--border)] bg-[var(--surface-muted)] px-2.5 py-2">
              <div class="text-[10.5px] text-[var(--ink-muted)]">{i18n.t('gpu.fan')}</div>
              <div class="mt-0.5 text-[13px] font-semibold">
                {gpu.fan_pct != null ? `${gpu.fan_pct}%` : i18n.lang === 'zh' ? '被动散热' : 'Passive'}
              </div>
              {#if gpu.encoder_util_pct != null || gpu.decoder_util_pct != null}
                <div class="text-[10px] text-[var(--ink-muted)]">
                  E{gpu.encoder_util_pct ?? 0}/D{gpu.decoder_util_pct ?? 0}
                </div>
              {/if}
            </div>
          </div>
        </div>

        <!-- 4 Full Single-GPU Interactive Charts -->
        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <SyncChart
            title={i18n.lang === 'zh' ? `GPU ${gpu.index} · 利用率 (%)` : `GPU ${gpu.index} · Utilization (%)`}
            timestamps={ts}
            height={175}
            yMax={100}
            syncKey="lumen-gpu-detail"
            series={[
              {
                label: i18n.t('gpu.util'),
                data: series?.util_pct ?? [],
                stroke: 'var(--chart-1)',
                fill: 'var(--chart-fill-1)',
                unit: '%',
              },
            ]}
          />
          <SyncChart
            title={i18n.lang === 'zh' ? `GPU ${gpu.index} · 显存占用 (GB)` : `GPU ${gpu.index} · VRAM (GB)`}
            subtitle={`${i18n.lang === 'zh' ? '容量' : 'Capacity'} ${fmtVram(gpu.vram_total_mb)}`}
            timestamps={ts}
            height={175}
            yMax={vramTotalGb}
            syncKey="lumen-gpu-detail"
            series={[
              {
                label: i18n.t('gpu.vram'),
                data: series?.vram_used_gb ?? [],
                stroke: 'var(--chart-3)',
                fill: 'var(--chart-fill-3)',
                unit: ' GB',
              },
            ]}
          />
          <SyncChart
            title={i18n.lang === 'zh' ? `GPU ${gpu.index} · 温度与功耗` : `GPU ${gpu.index} · Temp & Power`}
            subtitle={gpu.power_limit_w ? `TDP ${gpu.power_limit_w.toFixed(0)} W` : ''}
            timestamps={ts}
            height={175}
            syncKey="lumen-gpu-detail"
            series={[
              {
                label: i18n.t('gpu.power'),
                data: series?.power_w ?? [],
                stroke: 'var(--crit)',
                fill: 'var(--crit-soft)',
                unit: ' W',
              },
              {
                label: i18n.t('gpu.temp'),
                data: series?.temp_c ?? [],
                stroke: 'var(--chart-4)',
                unit: '°C',
                dash: [4, 3],
              },
            ]}
          />
          <SyncChart
            title={i18n.lang === 'zh'
              ? `GPU ${gpu.index} · 频率${hasFanHistory ? '与风扇' : ''}`
              : `GPU ${gpu.index} · Clocks${hasFanHistory ? ' & Fan' : ''}`}
            subtitle={gpu.max_clock_mhz ? `Boost ≤ ${gpu.max_clock_mhz} MHz` : ''}
            timestamps={ts}
            height={175}
            syncKey="lumen-gpu-detail"
            series={[
              {
                label: i18n.t('gpu.clock'),
                data: series?.clock_mhz ?? [],
                stroke: 'var(--chart-5)',
                unit: ' MHz',
              },
              ...(hasFanHistory
                ? [
                    {
                      label: i18n.t('gpu.fan'),
                      data: series?.fan_pct ?? [],
                      stroke: 'var(--chart-6)',
                      unit: '%',
                      dash: [4, 3],
                    },
                  ]
                : []),
            ]}
          />
        </div>

        <!-- Processes Running on This GPU -->
        <section class="card overflow-hidden">
          <div class="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border)] px-4 py-3">
            <div class="text-[13px] font-semibold text-[var(--ink)]">
              {i18n.t('gpu.processes')} ({visibleProcs.length})
            </div>
            {#if wddmZeroCount > 0}
              <button
                type="button"
                onclick={() => (hideWddmZero = !hideWddmZero)}
                class="btn-ghost !px-2.5 !py-1 !text-[11.5px]"
              >
                {#if hideWddmZero}
                  <Eye class="h-3.5 w-3.5" />
                  <span>
                    {i18n.lang === 'zh'
                      ? `显示 WDDM 桌面进程 (${wddmZeroCount})`
                      : `Show WDDM desktop (${wddmZeroCount})`}
                  </span>
                {:else}
                  <EyeOff class="h-3.5 w-3.5" />
                  <span>
                    {i18n.lang === 'zh'
                      ? `隐藏 WDDM 无显存数据进程 (${wddmZeroCount})`
                      : `Hide WDDM zero-VRAM (${wddmZeroCount})`}
                  </span>
                {/if}
              </button>
            {/if}
          </div>

          {#if visibleProcs.length === 0}
            <p class="p-5 text-center text-xs text-[var(--ink-muted)]">
              {wddmZeroCount > 0 && hideWddmZero
                ? i18n.lang === 'zh'
                  ? `当前无显式显存占用进程（已折叠 ${wddmZeroCount} 个 Windows WDDM 桌面会话）`
                  : `No active VRAM workloads (${wddmZeroCount} WDDM desktop sessions hidden)`
                : i18n.t('gpu.no_procs')}
            </p>
          {:else}
            <div class="overflow-x-auto">
              <table class="tbl">
                <thead>
                  <tr>
                    <th>{i18n.lang === 'zh' ? '服务 / 容器' : 'Service'}</th>
                    <th>PID</th>
                    <th class="text-right">{i18n.t('process.elapsed')}</th>
                    <th>{i18n.lang === 'zh' ? '类型' : 'Type'}</th>
                    <th>{i18n.lang === 'zh' ? '命令行' : 'Command'}</th>
                    <th class="text-right">{i18n.t('gpu.vram')}</th>
                  </tr>
                </thead>
                <tbody>
                  {#each visibleProcs as p}
                    {@const share =
                      gpu.vram_total_mb > 0 ? (p.used_vram_mb / gpu.vram_total_mb) * 100 : 0}
                    <tr>
                      <td>
                        <span class={p.container ? 'tag tag-ok mono' : 'tag tag-neutral mono'}>
                          {gpuServiceLabel(p)}
                        </span>
                      </td>
                      <td class="num mono text-[var(--ink-muted)]">{p.pid}</td>
                      <td class="num mono whitespace-nowrap text-right">{fmtElapsed(p.elapsed_s)}</td>
                      <td>
                        <span class="tag tag-neutral">{p.kind ?? 'compute'}</span>
                      </td>
                      <td class="mono max-w-[260px] truncate text-[11.5px] text-[var(--ink-secondary)]" title={p.name}>
                        {p.name}
                      </td>
                      <td class="num text-right font-semibold">
                        {#if p.used_vram_mb > 0}
                          <span>{fmtVram(p.used_vram_mb)}</span>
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
      </div>
    </div>
  </div>
{/if}
