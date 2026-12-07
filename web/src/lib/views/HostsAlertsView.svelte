<script lang="ts">
  import { Loader2, Plus, Trash2 } from 'lucide-svelte';
  import { fmtRelativeTime } from '../format';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';
  import type { HostTestResult } from '../types';

  let ruleName = $state('');
  let ruleMetric = $state('gpu_temp_c');
  let ruleThreshold = $state(82);
  let ruleWebhook = $state('');
  let testingId = $state<string | null>(null);
  let testFeedback = $state<Record<string, HostTestResult>>({});

  let recordById = $derived(
    Object.fromEntries(store.hostRecords.map((r) => [r.id, r])),
  );

  async function retestHost(id: string) {
    const rec = recordById[id];
    if (!rec?.address) return;
    testingId = id;
    try {
      const r = await fetch('/api/v1/hosts/test', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ address: rec.address, ssh_key_path: rec.ssh_key_path }),
      });
      const res = (await r.json()) as HostTestResult;
      testFeedback = { ...testFeedback, [id]: res };
    } finally {
      testingId = null;
    }
  }

  async function removeHost(id: string) {
    await fetch(`/api/v1/hosts/${encodeURIComponent(id)}`, { method: 'DELETE' });
    await Promise.all([store.fetchFleet(), store.fetchHostRecords()]);
  }

  async function addRule(e: Event) {
    e.preventDefault();
    if (!ruleName.trim()) return;
    await fetch('/api/v1/alerts/rules', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        name: ruleName.trim(),
        host_id: '*',
        metric: ruleMetric,
        threshold: Number(ruleThreshold),
        duration_s: 20,
        webhook_url: ruleWebhook.trim() || null,
        enabled: true,
      }),
    });
    ruleName = '';
    ruleWebhook = '';
    await store.fetchAlerts();
  }

  async function deleteRule(id: string) {
    await fetch(`/api/v1/alerts/rules/${encodeURIComponent(id)}`, { method: 'DELETE' });
    await store.fetchAlerts();
  }
</script>

<div class="space-y-4">
  <!-- Managed Hosts -->
  <section class="card overflow-hidden">
    <div class="flex items-center justify-between border-b border-[var(--border)] px-5 py-3">
      <div class="flex items-center gap-2">
        <h3 class="text-[13.5px] font-semibold">{i18n.t('hosts.title')}</h3>
        <span class="tag tag-neutral num">{store.fleet.length}</span>
      </div>
      <div class="flex items-center gap-2">
        <button type="button" onclick={() => store.openAddHost('config')} class="btn-ghost">
          {i18n.t('hosts.import_btn')}
        </button>
        <button type="button" onclick={() => store.openAddHost('ssh')} class="btn-primary">
          <Plus class="h-3.5 w-3.5" /> {i18n.t('hosts.add_btn')}
        </button>
      </div>
    </div>

    <div class="divide-y divide-[var(--border)]">
      {#each store.fleet as h}
        {@const rec = recordById[h.id]}
        {@const fb = testFeedback[h.id]}
        <div class="flex flex-wrap items-center justify-between gap-3 px-5 py-3.5">
          <div class="min-w-[220px]">
            <div class="flex items-center gap-2">
              <span
                class="h-2 w-2 rounded-full"
                style="background:{h.online ? 'var(--ok-dot)' : 'var(--ink-muted)'}"
              ></span>
              <span class="font-semibold text-[var(--ink)]">
                {h.id === 'local' ? i18n.t('common.local') : h.name}
              </span>
              <span class="tag tag-neutral mono uppercase">{h.mode}</span>
              {#if h.os_family && h.os_family !== 'unknown'}
                <span class="tag tag-neutral mono">{h.os_family}</span>
              {/if}
            </div>
            <div class="mt-1 flex flex-wrap items-center gap-2 text-xs text-[var(--ink-muted)]">
              <span>{h.os_name}</span>
              {#if rec?.address}
                <span class="mono">· {rec.address}</span>
              {/if}
            </div>
            {#if fb}
              <div
                class="mt-1.5 text-xs"
                style="color:{fb.ok ? 'var(--ok)' : 'var(--crit)'}"
              >
                {fb.ok ? `${i18n.t('hosts.test_ok')} (${fb.latency_ms} ms) · ${fb.detail}` : `${i18n.t('hosts.test_fail')}: ${fb.error}`}
              </div>
            {/if}
          </div>

          <div class="flex items-center gap-4">
            <div class="num hidden text-xs text-[var(--ink-secondary)] sm:flex sm:gap-3">
              <span>CPU {h.cpu_pct != null ? `${h.cpu_pct.toFixed(0)}%` : '—'}</span>
              <span>RAM {h.mem_pct != null ? `${h.mem_pct.toFixed(0)}%` : '—'}</span>
              {#if h.gpu_count > 0}
                <span>{h.gpu_count} GPU</span>
              {/if}
            </div>

            {#if h.id !== 'local'}
              <div class="flex items-center gap-1.5">
                {#if rec?.mode === 'ssh' && rec.address}
                  <button
                    type="button"
                    disabled={testingId === h.id}
                    onclick={() => retestHost(h.id)}
                    class="btn-ghost !py-1 !text-xs"
                  >
                    {#if testingId === h.id}
                      <Loader2 class="h-3 w-3 animate-spin" />
                    {/if}
                    {i18n.t('hosts.test')}
                  </button>
                {/if}
                <button
                  type="button"
                  onclick={() => removeHost(h.id)}
                  class="btn-ghost !px-2 !py-1.5 hover:!text-[var(--crit)]"
                  title={i18n.t('common.delete')}
                >
                  <Trash2 class="h-3.5 w-3.5" />
                </button>
              </div>
            {/if}
          </div>
        </div>
      {/each}
    </div>
  </section>

  <!-- Alert Rules & Events -->
  <div class="grid grid-cols-1 gap-4 lg:grid-cols-2">
    <section class="card overflow-hidden">
      <div class="border-b border-[var(--border)] px-5 py-3">
        <h3 class="text-[13.5px] font-semibold">{i18n.t('alerts.rules')}</h3>
      </div>

      <div class="p-5">
        <form onsubmit={addRule} class="mb-4 grid grid-cols-1 gap-2 sm:grid-cols-12">
          <input
            bind:value={ruleName}
            placeholder={i18n.t('alerts.rule_name')}
            class="field sm:col-span-5"
          />
          <select bind:value={ruleMetric} class="field sm:col-span-4">
            <option value="gpu_temp_c">GPU Temp (°C)</option>
            <option value="vram_pct">VRAM (%)</option>
            <option value="cpu_pct">CPU (%)</option>
            <option value="mem_pct">Memory (%)</option>
            <option value="disk_pct">Disk (%)</option>
          </select>
          <input type="number" bind:value={ruleThreshold} class="field num sm:col-span-3" />
          <input
            bind:value={ruleWebhook}
            placeholder={i18n.t('alerts.webhook')}
            class="field sm:col-span-9"
          />
          <button type="submit" class="btn-primary sm:col-span-3">
            <Plus class="h-3.5 w-3.5" /> {i18n.t('alerts.add')}
          </button>
        </form>

        {#if store.alertRules.length === 0}
          <p class="py-4 text-center text-xs text-[var(--ink-muted)]">
            {i18n.t('alerts.none_rules')}
          </p>
        {:else}
          <div class="divide-y divide-[var(--border)] rounded-[10px] border border-[var(--border)]">
            {#each store.alertRules as r}
              <div class="flex items-center justify-between px-3.5 py-2.5 text-xs">
                <div>
                  <span class="font-medium text-[var(--ink)]">{r.name}</span>
                  <span class="mono ml-2 text-[11px] text-[var(--ink-muted)]">
                    {r.metric} ≥ {r.threshold}
                  </span>
                </div>
                <button
                  type="button"
                  onclick={() => deleteRule(r.id)}
                  class="cursor-pointer rounded p-1 text-[var(--ink-muted)] hover:text-[var(--crit)]"
                >
                  <Trash2 class="h-3.5 w-3.5" />
                </button>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    </section>

    <section class="card overflow-hidden">
      <div class="border-b border-[var(--border)] px-5 py-3">
        <h3 class="text-[13.5px] font-semibold">{i18n.t('alerts.events')}</h3>
      </div>
      {#if store.alertEvents.length === 0}
        <p class="px-5 py-10 text-center text-xs text-[var(--ink-muted)]">
          {i18n.t('alerts.none_events')}
        </p>
      {:else}
        <div class="divide-y divide-[var(--border)]">
          {#each store.alertEvents as ev}
            <div class="px-5 py-3 text-xs">
              <div class="flex items-center justify-between">
                <span class={ev.severity === 'resolved' ? 'tag tag-ok' : 'tag tag-crit'}>
                  {ev.severity}
                </span>
                <span class="num text-[11px] text-[var(--ink-muted)]">
                  {fmtRelativeTime(ev.ts)}
                </span>
              </div>
              <p class="mt-1.5 text-[var(--ink)]">{ev.message}</p>
            </div>
          {/each}
        </div>
      {/if}
    </section>
  </div>
</div>
