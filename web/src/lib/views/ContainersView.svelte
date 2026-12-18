<script lang="ts">
  import { Box, Boxes, Play, RotateCw, SearchX, Square, Terminal } from 'lucide-svelte';
  import { fmtBytes, fmtElapsedSince, fmtIsoTime } from '../format';
  import { i18n } from '../i18n.svelte';
  import GlassSegments from '../liquid-glass/GlassSegments.svelte';
  import GlassFilter from '../liquid-glass/GlassFilter.svelte';
  import { store } from '../store.svelte';

  let query = $state('');
  let filterState = $state<'all' | 'running' | 'stopped'>('all');
  let busy = $state<Record<string, boolean>>({});
  let actionError = $state<string | null>(null);
  let docker = $derived(store.snapshot?.docker);
  let hasItems = $derived(docker?.available && docker.items.length > 0);
  let statusOptions = $derived([
    { value: 'all', label: i18n.t('containers.all') + ' ' + (docker?.items.length ?? 0) },
    { value: 'running', label: i18n.t('overview.running') + ' ' + (docker?.running ?? 0) },
    { value: 'stopped', label: i18n.t('overview.stopped') + ' ' + (docker?.stopped ?? 0) },
  ] as const);
  let inspectLabel = $derived(i18n.lang === 'zh' ? '详情与日志' : 'Details & logs');
  let policyLabel = $derived(i18n.lang === 'zh' ? '重启策略' : 'Restart policy');
  const statusNames: Record<string, string> = {
    healthy: '健康', unhealthy: '异常', starting: '启动中', running: '运行中',
    exited: '已退出', paused: '已暂停', restarting: '重启中', created: '已创建', dead: '已终止',
  };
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
    const host = store.hostId;
    busy[id] = true;
    actionError = null;
    try {
      await store.containerAction(id, action, host);
    } catch (e) {
      if (store.hostId === host) actionError = e instanceof Error ? e.message : String(e);
    } finally {
      delete busy[id];
    }
  }

  function clearFilters() {
    query = '';
    filterState = 'all';
  }

  $effect(() => {
    void store.hostId;
    actionError = null;
  });
</script>

<section class="card overflow-hidden">
  <div class="card-header">
    <div class="flex flex-wrap items-center gap-2">
      <Box size={17} class="text-[var(--accent)]" />
      <h2>Docker</h2>
      {#if docker?.server_version}
        <span class="num text-[12px] text-[var(--ink-muted)]">{docker.server_version}</span>
      {/if}
      {#if docker?.unhealthy}
        <span class="tag tag-crit num">{docker.unhealthy} {i18n.t('overview.unhealthy')}</span>
      {/if}
    </div>
    {#if hasItems}
      <div class="filters">
        <GlassSegments label={i18n.lang === 'zh' ? '容器状态' : 'Container status'} options={statusOptions}
          value={filterState} onChange={(next) => (filterState = next)} size="sm" />
        <div class="panel-search">
          <GlassFilter bind:value={query} label={i18n.t('containers.search')} />
        </div>
      </div>
    {/if}
  </div>

  {#if actionError}
    <div role="alert" class="wrap-anywhere bg-[var(--crit-soft)] px-[var(--panel-inset)] py-2 text-[13px] text-[var(--crit)]">
      {actionError}
    </div>
  {/if}

  {#if !hasItems || items.length === 0}
    <div class="empty" role="status">
      {#if !docker}
        {i18n.t('common.collecting')}
      {:else if !docker.available}
        <Boxes size={28} strokeWidth={1.5} />
        <strong>{i18n.lang === 'zh' ? 'Docker 不可用' : 'Docker unavailable'}</strong>
        <p>{i18n.lang === 'zh' ? '请检查此主机的 Docker 服务是否运行，以及采集进程是否有访问权限。' : 'Check that Docker is running and the collector has permission to access it.'}</p>
      {:else if !docker.items.length}
        <Box size={28} strokeWidth={1.5} />
        <strong>{i18n.lang === 'zh' ? '此主机还没有容器' : 'No containers on this host'}</strong>
      {:else}
        <SearchX size={26} strokeWidth={1.5} />
        <strong>{i18n.lang === 'zh' ? '没有符合条件的容器' : 'No matching containers'}</strong>
        <button type="button" onclick={clearFilters} class="btn-ghost mt-1">
          {i18n.lang === 'zh' ? '清除筛选' : 'Clear filters'}
        </button>
      {/if}
    </div>
  {:else}
    <table class="tbl containers">
      <thead>
        <tr>
          <th scope="col">{i18n.t('containers.col_name')}</th>
          <th scope="col">{i18n.t('containers.col_state')}</th>
          <th scope="col" class="text-right">CPU / RAM</th>
          <th scope="col">{policyLabel}</th>
          <th scope="col">{i18n.t('containers.col_ports')}</th>
          <th scope="col" class="text-right">{i18n.t('containers.col_actions')}</th>
        </tr>
      </thead>
      <tbody>
        {#each items as c (c.id)}
          {@const running = c.state === 'running'}
          {@const state = c.health ?? c.state}
          {@const ports = c.ports.join(', ')}
          <tr>
            <td class="identity">
              <button type="button" onclick={() => (store.logContainer = c)}
                title={inspectLabel} class="block w-full cursor-pointer text-left hover:text-[var(--accent)]">
                <span class="block truncate text-[13px] font-semibold" title={c.name}>{c.name}</span>
                <span class="mono secondary block truncate" title={c.image}>{c.image}</span>
              </button>
            </td>
            <td class="state">
              <div class="flex flex-wrap items-center gap-1.5">
                <span title={state} class={state === 'unhealthy' ? 'tag tag-crit' : state === 'starting' ? 'tag tag-warn' : running ? 'tag tag-ok' : 'tag tag-neutral'}>
                  {i18n.lang === 'zh' ? statusNames[state] ?? state : state}
                </span>
                {#if !running && c.exit_code != null}<span class="mono secondary">exit {c.exit_code}</span>{/if}
              </div>
              <div class="num secondary mt-1">
                {#if running && c.started_at}
                  <span title={fmtIsoTime(c.started_at)}>
                    {i18n.lang === 'zh' ? '已运行' : 'Up'} {fmtElapsedSince(c.started_at)}
                  </span>
                {:else if !running && c.finished_at}
                  {i18n.lang === 'zh' ? '结束于' : 'Stopped'} {fmtIsoTime(c.finished_at)}
                {:else}
                  {c.status}
                {/if}
              </div>
            </td>
            <td class="resources num text-right">
              <span class="compact-label">CPU / RAM</span>
              {#if running && (c.cpu_pct != null || c.mem_used_bytes != null)}
                <span class="font-semibold">{c.cpu_pct != null ? c.cpu_pct.toFixed(1) + '%' : '—'}</span>
                <span class="memory">{c.mem_used_bytes != null ? fmtBytes(c.mem_used_bytes) : '—'}</span>
              {:else}
                <span class="secondary">—</span>
              {/if}
            </td>
            <td class="policy">
              <span class="compact-label">{policyLabel}</span>
              <span class="mono">{c.restart_policy ?? '—'}</span>
              {#if c.restart_count && c.restart_count > 0}
                <span class="num text-[var(--warn)]">↻ {c.restart_count}</span>
              {/if}
            </td>
            <td class="ports">
              <span class="compact-label">{i18n.t('containers.col_ports')}</span>
              <span class="mono block truncate" title={ports}>{ports || '—'}</span>
            </td>
            <td class="actions">
              <div class="flex items-center justify-end gap-1">
                {#if canControl}
                  {#if running}
                    <button type="button" class="icon-control" disabled={busy[c.id]}
                      onclick={() => act(c.id, 'restart')} title={i18n.lang === 'zh' ? '重启' : 'Restart'}>
                      <RotateCw size={15} />
                    </button>
                    <button type="button" class="icon-control hover:!text-[var(--crit)]" disabled={busy[c.id]}
                      onclick={() => act(c.id, 'stop')} title={i18n.lang === 'zh' ? '停止' : 'Stop'}>
                      <Square size={14} />
                    </button>
                  {:else}
                    <button type="button" class="icon-control hover:!text-[var(--ok)]" disabled={busy[c.id]}
                      onclick={() => act(c.id, 'start')} title={i18n.lang === 'zh' ? '启动' : 'Start'}>
                      <Play size={15} />
                    </button>
                  {/if}
                {/if}
                <button type="button" class="btn-ghost whitespace-nowrap"
                  onclick={() => (store.logContainer = c)}>
                  <Terminal size={14} /> {inspectLabel}
                </button>
              </div>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</section>

<style>
  .filters {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    flex-wrap: wrap;
    flex: 1 1 28rem;
    gap: 10px;
    min-width: 0;
  }

  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: clamp(40px, 10vh, 104px) var(--panel-inset);
    text-align: center;
    color: var(--ink-muted);
    font-size: 13px;
  }

  .empty strong {
    font-size: 15px;
    font-weight: 600;
    color: var(--ink);
  }

  .empty p { max-width: 30rem; }

  .secondary, .memory, .compact-label {
    font-size: 12px;
    color: var(--ink-muted);
  }

  .compact-label { display: none; }
  .memory { display: block; }
  .state { overflow-wrap: anywhere; }
  @container workspace (width > 63rem) {
    .identity { width: 24%; max-width: 1px; }
    .ports { width: 15%; max-width: 1px; }
    .resources, .policy, .actions { white-space: nowrap; }
    .actions { width: 1%; }
  }

  @container workspace (max-width: 63rem) {
    .containers, .containers tbody { display: block; }
    .containers thead { position: absolute; clip-path: inset(50%); width: 1px; height: 1px; overflow: hidden; }
    .containers tbody tr {
      display: grid;
      align-items: center;
      grid-template-columns: minmax(0, 1.2fr) minmax(0, 1fr) minmax(194px, 1fr);
      grid-template-areas: "identity state actions" "resources policy ports";
      padding: 14px var(--panel-inset);
      gap: 12px;
    }
    .containers tbody tr + tr { border-top: 1px solid var(--border); }
    .containers tbody tr td {
      min-width: 0;
      max-width: none;
      width: auto;
      padding: 0;
      border: 0;
      white-space: normal;
      text-align: left;
      overflow-wrap: anywhere;
    }
    .identity { grid-area: identity; }
    .state { grid-area: state; }
    .resources { grid-area: resources; }
    .policy { grid-area: policy; }
    .ports { grid-area: ports; }
    .actions { grid-area: actions; }
    .compact-label { display: block; margin-bottom: 3px; }
    .memory { display: inline; }
    .memory::before { content: ' / '; }
    .ports .mono { white-space: normal; }
  }

  @container workspace (max-width: 35rem) {
    .filters { justify-content: flex-start; }
    .filters .panel-search { max-width: none; }
    .containers tbody tr {
      grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
      grid-template-areas: "identity state" "resources policy" "ports ports" "actions actions";
    }
    .actions > div { justify-content: flex-start; }
    .ports .compact-label { display: inline; margin-right: 6px; }
    .ports .mono { display: inline; }
  }

  @container workspace (max-width: 29rem) {
    .filters { flex-direction: column; align-items: stretch; }
    .filters .panel-search { flex: auto; }
    .filters :global(.glass-segments) { width: 100%; justify-content: space-between; }
    .filters :global([role="radio"]) { flex: auto; padding-inline: 6px; }
  }
</style>
