<script lang="ts">
  import { Bell, BellOff, FileInput, Loader2, Plug, Plus, Trash2 } from 'lucide-svelte';
  import { fmtRelativeTime } from '../format';
  import { i18n } from '../i18n.svelte';
  import GlassSelect from '../liquid-glass/GlassSelect.svelte';
  import { store } from '../store.svelte';
  import type { HostTestResult } from '../types';

  let ruleName = $state('');
  let ruleMetric = $state('gpu_temp_c');
  let ruleThreshold = $state(82);
  let ruleWebhook = $state('');
  let saving = $state(false);
  let hostError = $state('');
  let ruleError = $state('');
  let alerts: HTMLDivElement;
  let testing = $state<Record<string, boolean>>({});
  let testFeedback = $state<Record<string, HostTestResult>>({});
  let recordById = $derived(Object.fromEntries(store.hostRecords.map((r) => [r.id, r])));
  let onlineCount = $derived(store.fleet.filter((host) => host.online).length);
  let metricLabel = $derived(i18n.lang === 'zh' ? '告警指标' : 'Alert metric');
  let thresholdLabel = $derived(i18n.lang === 'zh' ? '阈值' : 'Threshold');
  let metrics = $derived([
    { value: 'gpu_temp_c', label: i18n.lang === 'zh' ? 'GPU 温度 (°C)' : 'GPU Temp (°C)' },
    { value: 'vram_pct', label: i18n.lang === 'zh' ? '显存 (%)' : 'VRAM (%)' },
    { value: 'cpu_pct', label: 'CPU (%)' },
    { value: 'mem_pct', label: i18n.lang === 'zh' ? '内存 (%)' : 'Memory (%)' },
    { value: 'disk_pct', label: i18n.lang === 'zh' ? '磁盘 (%)' : 'Disk (%)' },
  ]);

  async function send(url: string, method: 'POST' | 'DELETE', body?: object) {
    const r = await fetch(url, {
      method,
      ...(body ? { headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) } : {}),
    });
    const data = await r.json();
    if (!r.ok) throw new Error(data?.error || r.statusText);
    return data;
  }

  async function retestHost(id: string) {
    const rec = recordById[id];
    if (!rec?.address) return;
    testing[id] = true;
    hostError = '';
    delete testFeedback[id];
    try {
      testFeedback[id] = await send('/api/v1/hosts/test', 'POST', {
        address: rec.address, ssh_key_path: rec.ssh_key_path,
      });
    } catch (e) {
      hostError = String(e);
    } finally {
      delete testing[id];
    }
  }

  async function removeHost(id: string) {
    hostError = '';
    try {
      await send(`/api/v1/hosts/${encodeURIComponent(id)}`, 'DELETE');
      await Promise.all([store.fetchFleet(), store.fetchHostRecords()]);
    } catch (e) {
      hostError = String(e);
    }
  }

  async function addRule(e: Event) {
    e.preventDefault();
    if (!ruleName.trim() || saving) return;
    saving = true;
    ruleError = '';
    try {
      await send('/api/v1/alerts/rules', 'POST', {
        name: ruleName.trim(),
        host_id: '*',
        metric: ruleMetric,
        threshold: Number(ruleThreshold),
        duration_s: 20,
        webhook_url: ruleWebhook.trim() || null,
        enabled: true,
      });
      ruleName = '';
      ruleWebhook = '';
      await store.fetchAlerts();
    } catch (e) {
      ruleError = String(e);
    } finally {
      saving = false;
    }
  }

  async function deleteRule(id: string) {
    ruleError = '';
    try {
      await send(`/api/v1/alerts/rules/${encodeURIComponent(id)}`, 'DELETE');
      await store.fetchAlerts();
    } catch (e) {
      ruleError = String(e);
    }
  }
</script>

<div class="view-stack" class:many-hosts={store.fleet.length >= 5}>
  <section class="card overflow-hidden">
    <div class="card-header">
      <div class="flex flex-wrap items-center gap-2">
        <h2>{i18n.t('hosts.title')}</h2>
        <span class="num text-[12px] text-[var(--ink-muted)]">
          {onlineCount} / {store.fleet.length} {i18n.t('status.online')}
        </span>
      </div>
      <div class="flex items-center gap-1">
        <button type="button" class="icon-control jump-to-alerts" title={i18n.t('alerts.rules')}
          onclick={() => alerts.scrollIntoView({ block: 'start' })}>
          <Bell size={16} />
        </button>
        <button type="button" onclick={(event) => store.openAddHost('config', event.currentTarget)}
          class="btn-ghost import-hosts" title={i18n.t('hosts.import_btn')}>
          <FileInput size={14} />
          <span class="full-import">{i18n.t('hosts.import_btn')}</span>
          <span class="short-import">SSH</span>
        </button>
      </div>
    </div>

    {#if hostError}<p role="alert" class="error">{hostError}</p>{/if}
    <div class="host-list divide-y divide-[var(--border)]">
      {#each store.fleet as h (h.id)}
        {@const rec = recordById[h.id]}
        {@const fb = testFeedback[h.id]}
        <div class="host-row">
          <div class="min-w-0">
            <div class="flex flex-wrap items-center gap-2">
              <span class="availability" class:online={h.online} role="img"
                aria-label={i18n.t(h.online ? 'status.online' : 'status.offline')}></span>
              <button type="button" class="min-w-0 cursor-pointer truncate font-semibold hover:text-[var(--accent)]"
                title={h.name + ' · ' + i18n.t('nav.overview')}
                onclick={() => { store.setHost(h.id); store.setTab('overview'); }}>
                {h.id === 'local' ? i18n.t('common.local') : h.name}
              </button>
              {#if h.id !== 'local'}<span class="tag tag-neutral mono uppercase">{h.mode}</span>{/if}
              {#if !h.online}<span class="secondary">{i18n.t('status.offline')}</span>{/if}
            </div>
            <div class="secondary mt-1 flex flex-wrap gap-x-2 wrap-anywhere">
              <span>{h.os_name || (h.os_family !== 'unknown' ? h.os_family : '')}</span>
              {#if rec?.address}<span class="mono">{rec.address}</span>{/if}
            </div>
          </div>
          <dl class="host-vitals num">
            <div>
              <dt>CPU</dt>
              <dd>{h.online && h.cpu_pct != null ? h.cpu_pct.toFixed(0) + '%' : '—'}</dd>
            </div>
            <div>
              <dt>{i18n.t('overview.memory')}</dt>
              <dd>{h.online && h.mem_pct != null ? h.mem_pct.toFixed(0) + '%' : '—'}</dd>
            </div>
            <div>
              <dt>GPU</dt>
              <dd>{h.gpu_count || '—'}</dd>
            </div>
          </dl>

          {#if h.id !== 'local'}
            <div class="host-actions flex items-center gap-1.5">
              {#if rec?.mode === 'ssh' && rec.address}
                <button type="button" disabled={testing[h.id]} onclick={() => retestHost(h.id)}
                  class="btn-ghost test-host" title={i18n.t(testing[h.id] ? 'hosts.testing' : 'hosts.test')}>
                  {#if testing[h.id]}<Loader2 size={14} class="animate-spin" />
                  {:else}<Plug size={15} class="test-icon" />{/if}
                  <span>{i18n.t(testing[h.id] ? 'hosts.testing' : 'hosts.test')}</span>
                </button>
              {/if}
              <button type="button" onclick={() => removeHost(h.id)} class="icon-control hover:!text-[var(--crit)]"
                title={i18n.t('common.delete') + ' ' + h.name}>
                <Trash2 size={15} />
              </button>
            </div>
          {/if}
          {#if fb}
            <p class="col-span-full wrap-anywhere text-[12px]" role="status" style:color={fb.ok ? 'var(--ok)' : 'var(--crit)'}>
              {#if fb.ok}
                {i18n.t('hosts.test_ok')} ({fb.latency_ms} ms){#if fb.detail} · {fb.detail}{/if}
              {:else}
                {i18n.t('hosts.test_fail')} {fb.error ?? ''}
              {/if}
            </p>
          {/if}
        </div>
      {:else}
        <p class="secondary p-[var(--panel-inset)]">{i18n.t('common.collecting')}</p>
      {/each}
    </div>
  </section>

  <div class="panel-grid" bind:this={alerts}>
    <section class="card overflow-hidden">
      <div class="card-header">
        <h2>{i18n.t('alerts.rules')}</h2>
        <span class="secondary num">{store.alertRules.length || i18n.t('alerts.none_rules')}</span>
      </div>
      {#if ruleError}<p role="alert" class="error">{ruleError}</p>{/if}
      {#if store.alertRules.length}
        <div class="divide-y divide-[var(--border)] border-b border-[var(--border)]">
          {#each store.alertRules as r (r.id)}
            {@const label = metrics.find((metric) => metric.value === r.metric)?.label ?? r.metric}
            <div class="flex items-center justify-between gap-2 px-[var(--panel-inset)] py-3">
              <div class="min-w-0 wrap-anywhere">
                <p class="text-[13px] font-semibold">{r.name}</p>
                <span class="secondary num">{label} ≥ {r.threshold} · {r.duration_s} s</span>
              </div>
              <button type="button" onclick={() => deleteRule(r.id)} title={i18n.t('common.delete') + ' ' + r.name}
                class="icon-control hover:!text-[var(--crit)]">
                <Trash2 size={15} />
              </button>
            </div>
          {/each}
        </div>
      {/if}

      <form onsubmit={addRule} class="rule-form">
        <label class="col-span-full">
          {i18n.lang === 'zh' ? '规则名称' : 'Rule name'}
          <input bind:value={ruleName} required disabled={saving} class="field"
            placeholder={i18n.lang === 'zh' ? '例如 GPU 过热' : 'e.g. GPU overheating'} />
        </label>
        <div class="metric">
          <span aria-hidden="true">{metricLabel}</span>
          <GlassSelect label={metricLabel} value={ruleMetric} options={metrics}
            onChange={(next) => (ruleMetric = next)} labelHidden />
        </div>
        <label>
          {thresholdLabel}
          <input type="number" required step="any" bind:value={ruleThreshold} disabled={saving} class="field num" />
        </label>
        <label class="col-span-full">
          {i18n.lang === 'zh' ? 'Webhook 通知地址（可选）' : 'Webhook URL (optional)'}
          <input bind:value={ruleWebhook} disabled={saving} title={i18n.t('alerts.webhook')} placeholder="https://" class="field" />
        </label>
        <div class="col-span-full mt-1 flex flex-wrap items-center justify-between gap-2">
          <span class="secondary">{i18n.lang === 'zh' ? '所有主机 · 持续 20 秒触发' : 'All hosts · Trigger after 20 s'}</span>
          <button type="submit" disabled={saving || !ruleName.trim()} class="btn-primary">
            {#if saving}<Loader2 size={14} class="animate-spin" />{:else}<Plus size={14} />{/if}
            {i18n.t('alerts.add')}
          </button>
        </div>
      </form>
    </section>

    <section class="card events overflow-hidden">
      <div class="card-header">
        <h2>{i18n.t('alerts.events')}</h2>
        <span class="secondary num">{store.alertEvents.length}</span>
      </div>
      {#if store.alertEvents.length === 0}
        <div class="empty">
          <BellOff size={26} strokeWidth={1.5} />
          <strong>{i18n.lang === 'zh' ? '暂无告警记录' : 'No recent alerts'}</strong>
          <span>{i18n.lang === 'zh' ? '告警触发或恢复后，记录会显示在这里。' : 'Alerts and recoveries will appear here.'}</span>
        </div>
      {:else}
        <div class="event-list divide-y divide-[var(--border)] overflow-y-auto">
          {#each store.alertEvents as ev}
            <div class="wrap-anywhere px-[var(--panel-inset)] py-3 text-[13px]">
              <div class="flex flex-wrap items-center gap-2">
                {#if ev.severity === 'resolved'}
                  <span class="tag tag-ok">{i18n.lang === 'zh' ? '已恢复' : 'Resolved'}</span>
                {:else if ev.severity === 'warn'}
                  <span class="tag tag-warn">{i18n.lang === 'zh' ? '警告' : 'Warning'}</span>
                {:else}
                  <span class="tag tag-crit">{i18n.lang === 'zh' ? '严重' : 'Critical'}</span>
                {/if}
                <span class="font-semibold">{ev.rule_name}</span>
                <span class="secondary num ml-auto" title={new Date(ev.ts * 1000).toLocaleString()}>
                  {fmtRelativeTime(ev.ts)}{i18n.lang === 'zh' ? ' 前' : ' ago'}
                </span>
              </div>
              <p class="mt-1.5 text-[var(--ink-secondary)]">{ev.message}</p>
            </div>
          {/each}
        </div>
      {/if}
    </section>
  </div>
</div>

<style>
  .secondary, .host-vitals dt {
    color: var(--ink-muted);
    font-size: 12px;
  }

  .error {
    padding: 10px var(--panel-inset);
    font-size: 13px;
    color: var(--crit);
    background: var(--crit-soft);
    overflow-wrap: anywhere;
  }

  .host-list { container: hosts / inline-size; }

  .host-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 19rem;
    align-items: center;
    gap: 10px 16px;
    padding: 14px var(--panel-inset);
  }

  .availability {
    width: 7px;
    height: 7px;
    flex-shrink: 0;
    border-radius: 50%;
    background: var(--ink-muted);
  }

  .online { background: var(--ok-dot); }

  .host-vitals {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    text-align: right;
  }
  .host-vitals dd { font-size: 15px; font-weight: 600; }
  .host-actions { justify-self: end; }

  .jump-to-alerts, .short-import, .test-host :global(.test-icon) { display: none; }

  @container workspace (min-width: 64rem) {
    .many-hosts {
      display: grid;
      grid-template-columns: minmax(0, 1.55fr) minmax(22rem, 1fr);
      align-items: start;
      gap: var(--app-gutter);
    }
    .many-hosts .panel-grid {
      grid-template-columns: minmax(0, 1fr);
      margin: 0;
    }
  }

  @container workspace (width < 64rem) {
    .many-hosts .jump-to-alerts { display: inline-flex; }
  }

  @container workspace (max-width: 26rem) {
    .short-import { display: inline; }
    .full-import { display: none; }
    .import-hosts { padding-inline: 8px; }
  }

  @container hosts (width >= 34rem) {
    .host-list:has(.host-actions) .host-row {
      grid-template-columns: minmax(0, 1fr) 13rem 8.5rem;
    }
  }

  @container hosts (width < 34rem) {
    .host-row { grid-template-columns: minmax(0, 1fr) auto; gap: 8px; }
    .host-vitals { grid-row: 2; grid-column: 1 / -1; text-align: left; }
    .host-vitals > div { display: flex; align-items: baseline; gap: 6px; }
    .host-vitals dd { font-size: 13px; }
  }

  @container hosts (max-width: 25rem) {
    .test-host { padding: 8px; }
    .test-host :global(.test-icon) { display: block; }
    .test-host span { display: none; }
  }

  .rule-form {
    display: grid;
    grid-template-columns: minmax(0, 1.6fr) minmax(0, 1fr);
    gap: 14px 10px;
    padding: var(--panel-inset);
  }

  .rule-form label, .metric {
    display: grid;
    min-width: 0;
    gap: 6px;
    font-size: 12px;
    color: var(--ink-secondary);
    font-weight: 500;
  }

  .rule-form input {
    height: 40px;
    min-width: 0;
    color: var(--ink);
    font-weight: 400;
  }

  .events {
    display: flex;
    flex-direction: column;
  }

  .event-list { max-height: min(60vh, 38rem); }

  .empty {
    display: flex;
    flex: 1;
    min-height: 160px;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    padding: var(--panel-inset);
    color: var(--ink-muted);
    font-size: 13px;
    text-align: center;
  }
  .empty strong { color: var(--ink); font-size: 15px; font-weight: 600; }
</style>
