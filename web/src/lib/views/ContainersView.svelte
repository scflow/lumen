<script lang="ts">
  import { Play, RotateCw, Search, Square, Terminal } from 'lucide-svelte';
  import { fmtBytes, fmtElapsedSince, fmtIsoTime } from '../format';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';

  let query = $state('');
  let filterState = $state<'all' | 'running' | 'stopped'>('all');
  let busyId = $state<string | null>(null);
  let actionError = $state<string | null>(null);

  let docker = $derived(store.snapshot?.docker);
  let canControl = $derived(
    store.hostId === 'local' || store.currentHostSummary?.mode === 'ssh',
  );

  let items = $derived.by(() => {
    const list = docker?.items ?? [];
    const q = query.trim().toLowerCase();
    return list.filter((c) => {
      if (filterState === 'running' && c.state !== 'running') return false;
      if (filterState === 'stopped' && c.state === 'running') return false;
      if (!q) return true;
      return c.name.toLowerCase().includes(q) || c.image.toLowerCase().includes(q);
    });
  });

  async function act(id: string, action: 'start' | 'stop' | 'restart') {
    busyId = id;
    actionError = null;
    try {
      await store.containerAction(id, action, store.hostId);
    } catch (e) {
      actionError = e instanceof Error ? e.message : String(e);
    } finally {
      busyId = null;
    }
  }
</script>

<section class="card overflow-hidden">
  <div class="flex flex-wrap items-center justify-between gap-3 border-b border-[var(--border)] px-5 py-3.5">
    <div class="flex flex-wrap items-center gap-2.5">
      <div class="relative">
        <Search class="pointer-events-none absolute top-2.5 left-2.5 h-3.5 w-3.5 text-[var(--ink-muted)]" />
        <input
          bind:value={query}
          placeholder={i18n.t('containers.search')}
          class="field w-60 !py-1.5 !pl-8 !text-xs"
        />
      </div>
      <div class="seg-track">
        {#each (['all', 'running', 'stopped'] as const) as st}
          <button
            type="button"
            class="seg-btn"
            data-active={filterState === st}
            onclick={() => (filterState = st)}
          >
            {st === 'all'
              ? i18n.t('containers.all')
              : st === 'running'
                ? i18n.t('overview.running')
                : i18n.t('overview.stopped')}
          </button>
        {/each}
      </div>
    </div>
    {#if docker?.available}
      <div class="num text-xs text-[var(--ink-muted)]">
        {#if docker.server_version}Docker {docker.server_version} · {/if}
        {docker.running} {i18n.t('overview.running')} · {docker.stopped} {i18n.t('overview.stopped')}
      </div>
    {/if}
  </div>

  {#if actionError}
    <div class="border-b border-[var(--border)] bg-[var(--crit-soft)] px-5 py-2 text-xs text-[var(--crit)]">
      {actionError}
    </div>
  {/if}

  {#if !docker?.available || items.length === 0}
    <div class="px-5 py-12 text-center text-xs text-[var(--ink-muted)]">
      {i18n.t('containers.empty')}
    </div>
  {:else}
    <div class="overflow-x-auto">
      <table class="w-full border-collapse text-left text-xs">
        <thead>
          <tr class="border-b border-[var(--border)] bg-[var(--surface-muted)] text-[11px] font-medium text-[var(--ink-muted)]">
            <th class="px-5 py-2.5">{i18n.t('containers.col_name')}</th>
            <th class="px-3 py-2.5">{i18n.lang === 'zh' ? '状态 / 生命周期' : 'State & Lifecycle'}</th>
            <th class="px-3 py-2.5 text-right">{i18n.lang === 'zh' ? 'CPU / 内存' : 'CPU / Mem'}</th>
            <th class="px-3 py-2.5">{i18n.lang === 'zh' ? '重启策略' : 'Policy'}</th>
            <th class="px-3 py-2.5">{i18n.t('containers.col_ports')}</th>
            <th class="px-5 py-2.5 text-right">{i18n.t('containers.col_actions')}</th>
          </tr>
        </thead>
        <tbody class="divide-y divide-[var(--border)]">
          {#each items as c (c.id)}
            {@const running = c.state === 'running'}
            <tr class="transition hover:bg-[var(--surface-muted)]">
              <td class="px-5 py-3">
                <button
                  type="button"
                  onclick={() => (store.logContainer = c)}
                  class="cursor-pointer text-left"
                >
                  <div class="font-semibold text-[var(--ink)] hover:text-[var(--accent)]">
                    {c.name}
                  </div>
                  <div class="mono max-w-[220px] truncate text-[11px] text-[var(--ink-muted)]">
                    {c.image}
                  </div>
                </button>
              </td>
              <td class="px-3 py-3">
                <div class="flex items-center gap-1.5">
                  <span
                    class={c.health === 'unhealthy'
                      ? 'tag tag-crit'
                      : running
                        ? 'tag tag-ok'
                        : 'tag tag-neutral'}
                  >
                    {c.health ?? c.state}
                  </span>
                  {#if !running && c.exit_code != null}
                    <span class="mono text-[10.5px] text-[var(--ink-muted)]">
                      exit {c.exit_code}
                    </span>
                  {/if}
                </div>
                <div class="num mt-1 text-[11px] text-[var(--ink-muted)]">
                  {#if running && c.started_at}
                    {i18n.lang === 'zh' ? '已运行' : 'Up'} {fmtElapsedSince(c.started_at)}
                    · <span class="mono">{fmtIsoTime(c.started_at).slice(5, 16)}</span>
                  {:else if !running && c.finished_at}
                    {i18n.lang === 'zh' ? '结束于' : 'Stopped'} <span class="mono">{fmtIsoTime(c.finished_at)}</span>
                  {:else}
                    {c.status}
                  {/if}
                </div>
              </td>
              <td class="num px-3 py-3 text-right">
                {#if running && (c.cpu_pct != null || c.mem_used_bytes != null)}
                  <div class="font-semibold text-[var(--ink)]">
                    {c.cpu_pct != null ? `${c.cpu_pct.toFixed(1)}%` : '—'}
                  </div>
                  <div class="text-[11px] text-[var(--ink-muted)]">
                    {c.mem_used_bytes != null ? fmtBytes(c.mem_used_bytes) : '—'}
                  </div>
                {:else}
                  <span class="text-[var(--ink-muted)]">—</span>
                {/if}
              </td>
              <td class="mono px-3 py-3 text-[11px] text-[var(--ink-secondary)]">
                <div>{c.restart_policy ?? '—'}</div>
                {#if c.restart_count && c.restart_count > 0}
                  <div class="text-[10.5px] text-[var(--warn)]">↻ {c.restart_count}</div>
                {/if}
              </td>
              <td class="mono max-w-[180px] truncate px-3 py-3 text-[11px] text-[var(--ink-muted)]">
                {c.ports.slice(0, 2).join(', ') || '—'}
              </td>
              <td class="px-5 py-3 text-right">
                <div class="inline-flex items-center gap-1">
                  {#if canControl}
                    {#if running}
                      <button
                        type="button"
                        disabled={busyId === c.id}
                        onclick={() => act(c.id, 'restart')}
                        title={i18n.lang === 'zh' ? '重启' : 'Restart'}
                        class="btn-ghost !px-2 !py-1.5"
                      >
                        <RotateCw class="h-3.5 w-3.5" />
                      </button>
                      <button
                        type="button"
                        disabled={busyId === c.id}
                        onclick={() => act(c.id, 'stop')}
                        title={i18n.lang === 'zh' ? '停止' : 'Stop'}
                        class="btn-ghost !px-2 !py-1.5 hover:!text-[var(--crit)]"
                      >
                        <Square class="h-3.5 w-3.5" />
                      </button>
                    {:else}
                      <button
                        type="button"
                        disabled={busyId === c.id}
                        onclick={() => act(c.id, 'start')}
                        title={i18n.lang === 'zh' ? '启动' : 'Start'}
                        class="btn-ghost !px-2 !py-1.5 hover:!text-[var(--ok)]"
                      >
                        <Play class="h-3.5 w-3.5" />
                      </button>
                    {/if}
                  {/if}
                  <button
                    type="button"
                    onclick={() => (store.logContainer = c)}
                    class="btn-ghost !px-2.5 !py-1 !text-xs"
                  >
                    <Terminal class="h-3 w-3" /> {i18n.lang === 'zh' ? '详情 / 日志' : 'Inspect / Logs'}
                  </button>
                </div>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
</section>
