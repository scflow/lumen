<script lang="ts">
  import { i18n } from '../i18n.svelte';
  import GlassButton from '../liquid-glass/GlassButton.svelte';
  import { request } from '../monitor/common';
  import { store } from '../store.svelte';
  import type { GpuFallback } from '../types';

  let { fallback, detailed = false }: { fallback: GpuFallback; detailed?: boolean } = $props();
  type Sample = {
    at_ms: number;
    readings: Record<string, { free_bytes: number; total_bytes: number }>;
  };
  let sample = $state<Sample | null>(null);
  let busy = $state(false);
  let failed = $state(false);
  let canQuery = $derived(detailed && store.currentHostSummary?.mode === 'ssh' &&
    fallback.devices.some(device => device.uuid));

  async function queryMemory() {
    if (busy) return;
    busy = true;
    failed = false;
    sample = null;
    try {
      const result = await request<Sample>('hosts/' + encodeURIComponent(store.hostId) + '/gpu-memory', 'POST', {});
      if (Object.keys(result.readings).length) sample = result;
      else failed = true;
    } catch {
      failed = true;
    } finally {
      busy = false;
    }
  }
</script>

<section class="card overflow-hidden">
  <div class="card-header">
    <div class="flex flex-wrap items-center gap-2">
      <h2>{i18n.t('overview.gpus')}</h2>
      {#if fallback.devices.length}
        <span class="tag tag-neutral">{i18n.t('gpu.inventory')} · {fallback.devices.length}</span>
      {/if}
    </div>
    {#if !detailed}
      <button type="button" onclick={() => store.setTab('gpu')} class="cursor-pointer text-xs font-medium text-[var(--accent)]">
        {i18n.t('overview.view_all')}
      </button>
    {/if}
  </div>
  <div class="grid gap-2 px-[var(--panel-inset)] py-4 text-[13px]">
    <div class="num flex flex-wrap gap-x-4 gap-y-1">
      {#if fallback.kernel_version}<span>{i18n.t('gpu.kernel')} {fallback.kernel_version}</span>{/if}
      {#if fallback.library_version}<span>{i18n.t('gpu.default_nvml')} {fallback.library_version}</span>{/if}
    </div>
    <p class="text-[var(--ink-muted)]">
      {i18n.t(fallback.devices.length ? 'gpu.no_telemetry' : 'gpu.no_inventory')}
    </p>
  </div>
  {#if fallback.devices.length}
    <div class="overflow-x-auto">
      <table class="tbl">
        <thead>
          <tr>
            <th>GPU</th><th>PCI</th>
            {#if detailed}<th>UUID</th>{/if}
            {#if canQuery}<th class="text-right">{i18n.t('gpu.cuda_free')}</th>{/if}
          </tr>
        </thead>
        <tbody>
          {#each fallback.devices as device}
            {@const memory = device.uuid ? sample?.readings[device.uuid] : null}
            <tr>
              <td class="whitespace-nowrap">
                {device.name}
                {#if device.minor != null}<span class="mono ml-2 text-xs text-[var(--ink-muted)]">/dev/nvidia{device.minor}</span>{/if}
              </td>
              <td class="mono">{device.pci_bus_id}</td>
              {#if detailed}<td class="mono whitespace-nowrap text-xs">{device.uuid ?? '—'}</td>{/if}
              {#if canQuery}
                <td class="num whitespace-nowrap text-right">
                  {#if memory}
                    {(memory.free_bytes / 2 ** 30).toFixed(2)} / {(memory.total_bytes / 2 ** 30).toFixed(2)} GiB
                  {:else}—{/if}
                </td>
              {/if}
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
  {#if canQuery}
    <div class="flex flex-wrap items-center gap-3 border-t border-[var(--border)] px-[var(--panel-inset)] py-4">
      <GlassButton label={i18n.t(busy ? 'common.collecting' : 'gpu.cuda_query')} onclick={queryMemory}
        disabled={busy || !store.currentHostSummary?.online || !store.connected} />
      <div class="min-w-48 flex-1 text-xs text-[var(--ink-muted)]" role="status">
        <p>{i18n.t('gpu.cuda_note')}</p>
        {#if sample}
          <p class="mt-1">{i18n.t('gpu.cuda_at')} {new Date(sample.at_ms).toLocaleString()}</p>
        {:else if failed}
          <p class="mt-1 text-[var(--warn)]">{i18n.t('gpu.cuda_unavailable')}</p>
        {/if}
      </div>
    </div>
  {/if}
</section>
