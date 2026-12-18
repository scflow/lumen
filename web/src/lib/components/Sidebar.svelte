<script lang="ts">
  import {
    Activity,
    Box,
    Cpu,
    Gauge,
    HardDrive,
    LayoutGrid,
    Network,
    Plus,
    Server,
    Settings,
  } from 'lucide-svelte';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';
  import type { TabId } from '../types';

  let { onNavigate }: { onNavigate?: () => void } = $props();

  function navigate(tab: TabId) {
    store.setTab(tab);
    onNavigate?.();
  }

  function addHost() {
    onNavigate?.();
    store.openAddHost('config');
  }

  const navItems: { id: TabId; labelKey: Parameters<typeof i18n.t>[0]; icon: typeof LayoutGrid }[] =
    [
      { id: 'overview', labelKey: 'nav.overview', icon: LayoutGrid },
      { id: 'compute', labelKey: 'nav.compute', icon: Activity },
      { id: 'storage', labelKey: 'nav.storage', icon: HardDrive },
      { id: 'diskio', labelKey: 'nav.diskio', icon: Gauge },
      { id: 'network', labelKey: 'nav.network', icon: Network },
      { id: 'gpu', labelKey: 'nav.gpu', icon: Cpu },
      { id: 'containers', labelKey: 'nav.containers', icon: Box },
      { id: 'hosts', labelKey: 'nav.hosts', icon: Server },
    ];
</script>

<aside
  class="sidebar-panel flex h-full w-full min-w-0 flex-col select-none"
>
  <!-- Brand -->
  <div class="sidebar-brand" data-tauri-drag-region="deep">
    <button
      type="button"
      onclick={() => navigate('overview')}
      class="flex cursor-pointer items-center gap-2 text-left"
    >
      <img src="/favicon.svg" width="30" height="30" alt="" draggable="false" />
      <span class="text-[17px] font-semibold tracking-tight text-[var(--ink)]">Lumen</span>
    </button>
  </div>

  <!-- Navigation -->
  <div class="rail-body">
    <div class="rail-label">
      {i18n.t('sidebar.views')}
    </div>
    <nav class="space-y-0.5" aria-label={i18n.t('sidebar.views')}>
      {#each navItems as item}
        {@const Icon = item.icon}
        {@const active = store.tab === item.id}
        <button
          type="button"
          onclick={() => navigate(item.id)}
          class="sidebar-item"
          data-active={active}
          aria-current={active ? 'page' : undefined}
        >
          <Icon size={17} strokeWidth={1.75} />
          <span>{i18n.t(item.labelKey)}</span>
        </button>
      {/each}
    </nav>

    <!-- Nodes section -->
    <div class="rail-label node-heading">
      <span>
        {i18n.t('sidebar.nodes')}
      </span>
      <button
        type="button"
        onclick={addHost}
        title={i18n.t('sidebar.add_host')}
        class="icon-control"
      >
        <Plus size={15} />
      </button>
    </div>

    <div class="rail-nodes space-y-0.5 overflow-y-auto">
      {#each store.fleet as h (h.id)}
        {@const active = store.hostId === h.id}
        <button
          type="button"
          onclick={() => {
            store.setHost(h.id);
            onNavigate?.();
          }}
          class="sidebar-item node-item"
          title={`${h.name} · ${i18n.t(h.online ? 'status.online' : 'status.offline')}`}
          data-active={active}
          aria-pressed={active}
        >
          <span class="flex items-center gap-2 truncate">
            <span
              class="status-dot"
              class:connected={h.online && store.connected}
              class:offline={!h.online}
            ></span>
            <span class="truncate">{h.id === 'local' ? i18n.t('common.local') : h.name}</span>
          </span>
          <span class="num text-[12px] text-[var(--ink-muted)]" title="CPU">
            {h.online && store.connected && h.cpu_pct != null ? `${h.cpu_pct.toFixed(0)}%` : '—'}
          </span>
        </button>
      {/each}

    </div>
  </div>

  <!-- Preferences -->
  <div class="rail-footer">
    <button
      type="button"
      onclick={() => {
        onNavigate?.();
        store.settingsOpen = true;
      }}
      class="sidebar-item"
    >
      <Settings size={17} strokeWidth={1.75} />
      <span>{i18n.t('settings.title')}</span>
      <span class="ml-auto text-[11px] text-[var(--ink-muted)]" aria-hidden="true">v{store.version}</span>
    </button>
  </div>
</aside>
