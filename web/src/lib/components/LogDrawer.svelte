<script lang="ts">
  import { Copy, Pause, Play, RotateCw, Square, X } from 'lucide-svelte';
  import { fmtBytes, fmtElapsedSince, fmtIsoTime } from '../format';
  import { i18n } from '../i18n.svelte';
  import GlassSegments from '../liquid-glass/GlassSegments.svelte';
  import GlassFilter from '../liquid-glass/GlassFilter.svelte';
  import { drawer, focusPanel, scrim } from '../overlay';
  import { store } from '../store.svelte';

  let drawerTab = $state<'info' | 'logs'>('info');
  let drawerTabs = $derived([
    { value: 'info', label: i18n.lang === 'zh' ? '生命周期与详情' : 'Lifecycle & Details' },
    { value: 'logs', label: i18n.t('containers.live_logs') },
  ] as const);
  let lines = $state<string[]>([]);
  let filter = $state('');
  let autoScroll = $state(true);
  let busy = $state(false);
  let actionErr = $state<string | null>(null);
  let preEl: HTMLPreElement | null = $state(null);

  let canControl = $derived(
    store.hostId === 'local' || store.currentHostSummary?.mode === 'ssh',
  );

  // Keep live container metadata synced with latest snapshot
  let activeCt = $derived.by(() => {
    const sel = store.logContainer;
    if (!sel) return null;
    return store.snapshot?.docker.items.find((c) => c.id === sel.id) ?? sel;
  });

  let filtered = $derived.by(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return lines;
    return lines.filter((l) => l.toLowerCase().includes(q));
  });

  $effect(() => {
    const ct = store.logContainer;
    const hostId = store.hostId;
    if (!ct || drawerTab !== 'logs') return;
    lines = [];
    const es = new EventSource(
      `/api/v1/hosts/${encodeURIComponent(hostId)}/containers/${encodeURIComponent(ct.id)}/logs/stream?tail=250`,
    );
    es.onmessage = (e) => {
      const next = [...lines, e.data];
      lines = next.length > 1500 ? next.slice(next.length - 1500) : next;
      if (autoScroll && preEl) {
        requestAnimationFrame(() => {
          if (preEl) preEl.scrollTop = preEl.scrollHeight;
        });
      }
    };
    return () => es.close();
  });

  async function doAction(action: 'start' | 'stop' | 'restart') {
    if (!activeCt) return;
    busy = true;
    actionErr = null;
    try {
      await store.containerAction(activeCt.id, action, store.hostId);
    } catch (e) {
      actionErr = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  async function copyLogs() {
    try {
      await navigator.clipboard.writeText(filtered.join('\n'));
    } catch {}
  }
</script>

{#if activeCt}
  {@const running = activeCt.state === 'running'}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="fixed inset-0 z-50 flex justify-end overflow-hidden p-2 sm:p-[var(--app-gutter)]"
    onclick={() => (store.logContainer = null)}
    onkeydown={(e) => e.key === 'Escape' && (store.logContainer = null)}
  >
    <div class="glass-scrim pointer-events-none absolute inset-0" aria-hidden="true" transition:scrim></div>
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="container-detail-title"
      tabindex="-1"
      class="overlay-panel relative flex h-full min-w-0 w-full max-w-3xl flex-col overflow-hidden p-4 sm:p-5"
      transition:drawer
      use:focusPanel
      onclick={(e) => e.stopPropagation()}
    >
      <!-- Header -->
      <div class="mb-3 flex shrink-0 flex-wrap items-start justify-between gap-3">
        <div class="min-w-0">
          <div class="flex flex-wrap items-center gap-2">
            <h3 id="container-detail-title" class="truncate text-[15px] font-semibold text-[var(--ink)]" title={activeCt.name}>{activeCt.name}</h3>
            <span
              class={activeCt.health === 'unhealthy'
                ? 'tag tag-crit'
                : running
                  ? 'tag tag-ok'
                  : 'tag tag-neutral'}
            >
              {activeCt.health ?? activeCt.state}
            </span>
          </div>
          <p class="mono mt-0.5 truncate text-xs text-[var(--ink-muted)]">
            {activeCt.image} · {activeCt.short_id}
          </p>
        </div>

        <div class="flex shrink-0 items-center gap-1.5">
          {#if canControl}
            {#if running}
              <button type="button" disabled={busy} onclick={() => doAction('restart')} class="btn-ghost !py-1 !text-xs">
                <RotateCw class="h-3.5 w-3.5" /> {i18n.lang === 'zh' ? '重启' : 'Restart'}
              </button>
              <button
                type="button"
                disabled={busy}
                onclick={() => doAction('stop')}
                class="btn-ghost !py-1 !text-xs hover:!text-[var(--crit)]"
              >
                <Square class="h-3.5 w-3.5" /> {i18n.lang === 'zh' ? '停止' : 'Stop'}
              </button>
            {:else}
              <button
                type="button"
                disabled={busy}
                onclick={() => doAction('start')}
                class="btn-primary !py-1 !text-xs"
              >
                <Play class="h-3.5 w-3.5" /> {i18n.lang === 'zh' ? '启动' : 'Start'}
              </button>
            {/if}
          {/if}
          <button
            type="button"
            onclick={() => (store.logContainer = null)}
            aria-label={i18n.lang === 'zh' ? '关闭' : 'Close'}
            class="btn-ghost !px-2 !py-1.5"
          >
            <X class="h-4 w-4" />
          </button>
        </div>
      </div>

      {#if actionErr}
        <div class="mb-3 rounded-[8px] bg-[var(--crit-soft)] px-3 py-2 text-xs text-[var(--crit)]">
          {actionErr}
        </div>
      {/if}

      <!-- Segmented Tabs: Details vs Live Logs -->
      <div class="mb-3 flex shrink-0 flex-wrap items-center justify-between gap-2">
        <GlassSegments
          label={i18n.lang === 'zh' ? '容器视图' : 'Container view'}
          value={drawerTab}
          options={drawerTabs}
          onChange={(next) => (drawerTab = next)}
          size="sm"
        />

        {#if drawerTab === 'logs'}
          <div class="flex items-center gap-1.5">
            <button type="button" onclick={() => (autoScroll = !autoScroll)} class="btn-ghost !py-1 !text-xs">
              {#if autoScroll}
                <Pause class="h-3.5 w-3.5" /> {i18n.t('containers.follow')}
              {:else}
                <Play class="h-3.5 w-3.5" /> {i18n.t('containers.paused')}
              {/if}
            </button>
            <button
              type="button"
              onclick={copyLogs}
              class="btn-ghost !px-2 !py-1.5"
              title={i18n.t('common.copy')}
            >
              <Copy class="h-3.5 w-3.5" />
            </button>
          </div>
        {/if}
      </div>

      {#if drawerTab === 'info'}
        <div class="min-h-0 space-y-4 overflow-y-auto overscroll-contain">
          <!-- Resource Strip -->
          <div class="num grid grid-cols-3 gap-3">
            <div class="rounded-[10px] border border-[var(--border)] bg-[var(--surface-muted)] p-3">
              <div class="text-[11px] text-[var(--ink-muted)]">CPU</div>
              <div class="mt-1 text-base font-semibold">
                {activeCt.cpu_pct != null ? `${activeCt.cpu_pct.toFixed(1)}%` : '—'}
              </div>
            </div>
            <div class="rounded-[10px] border border-[var(--border)] bg-[var(--surface-muted)] p-3">
              <div class="text-[11px] text-[var(--ink-muted)]">{i18n.t('overview.memory')}</div>
              <div class="mt-1 text-base font-semibold">
                {activeCt.mem_used_bytes != null ? fmtBytes(activeCt.mem_used_bytes) : '—'}
              </div>
              {#if activeCt.mem_limit_bytes}
                <div class="text-[10.5px] text-[var(--ink-muted)]">
                  / {fmtBytes(activeCt.mem_limit_bytes)}
                </div>
              {/if}
            </div>
            <div class="rounded-[10px] border border-[var(--border)] bg-[var(--surface-muted)] p-3">
              <div class="text-[11px] text-[var(--ink-muted)]">
                {running ? (i18n.lang === 'zh' ? '持续运行' : 'Uptime') : (i18n.lang === 'zh' ? '退出码' : 'Exit Code')}
              </div>
              <div class="mt-1 text-base font-semibold">
                {running
                  ? fmtElapsedSince(activeCt.started_at)
                  : activeCt.exit_code != null
                    ? String(activeCt.exit_code)
                    : '—'}
              </div>
            </div>
          </div>

          <!-- Key-Value Lifecycle Sheet -->
          <div class="divide-y divide-[var(--border)] rounded-[10px] border border-[var(--border)] text-xs">
            <div class="flex items-center justify-between px-4 py-2.5">
              <span class="text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '状态描述' : 'Status'}</span>
              <span class="font-medium text-[var(--ink)]">{activeCt.status}</span>
            </div>
            <div class="flex items-center justify-between px-4 py-2.5">
              <span class="text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '启动时间' : 'Started At'}</span>
              <span class="mono num text-[var(--ink)]">{fmtIsoTime(activeCt.started_at)}</span>
            </div>
            <div class="flex items-center justify-between px-4 py-2.5">
              <span class="text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '结束/停止时间' : 'Finished At'}</span>
              <span class="mono num text-[var(--ink)]">{fmtIsoTime(activeCt.finished_at)}</span>
            </div>
            <div class="flex items-center justify-between px-4 py-2.5">
              <span class="text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '退出码' : 'Exit Code'}</span>
              <span class="mono num text-[var(--ink)]">
                {activeCt.exit_code != null ? activeCt.exit_code : '—'}
              </span>
            </div>
            <div class="flex items-center justify-between px-4 py-2.5">
              <span class="text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '重启策略 / 次数' : 'Restart Policy / Count'}</span>
              <span class="mono text-[var(--ink)]">
                {activeCt.restart_policy ?? '—'} · {activeCt.restart_count ?? 0}
              </span>
            </div>
            <div class="flex items-center justify-between px-4 py-2.5">
              <span class="text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '容器 IP' : 'Container IP'}</span>
              <span class="mono text-[var(--ink)]">{activeCt.ip_address ?? '—'}</span>
            </div>
            <div class="flex items-start justify-between gap-4 px-4 py-2.5">
              <span class="shrink-0 text-[var(--ink-muted)]">{i18n.t('containers.col_ports')}</span>
              <span class="mono text-right text-[var(--ink)]">
                {activeCt.ports.length > 0 ? activeCt.ports.join(', ') : '—'}
              </span>
            </div>
            <div class="flex items-center justify-between gap-3 px-4 py-2.5">
              <span class="shrink-0 text-[var(--ink-muted)]">Container ID</span>
              <span class="mono min-w-0 text-right break-all text-[var(--ink-secondary)]">{activeCt.id}</span>
            </div>
          </div>
        </div>
      {:else}
        <div class="mb-3 max-w-sm">
          <GlassFilter bind:value={filter} label={i18n.t('containers.filter_logs')} />
        </div>

        <pre
          bind:this={preEl}
          class="mono min-h-0 flex-1 overflow-auto overscroll-contain rounded-[10px] border border-[var(--border)] bg-[var(--surface-muted)] p-4 text-[11.5px] leading-relaxed text-[var(--ink)]"
        >{filtered.join('\n') || i18n.t('containers.waiting_logs')}</pre>
      {/if}
    </div>
  </div>
{/if}
