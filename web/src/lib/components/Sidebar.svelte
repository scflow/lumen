<script lang="ts">
  import {
    Activity,
    ArrowLeft,
    Box,
    Cpu,
    Gauge,
    HardDrive,
    LayoutGrid,
    Layers,
    Microchip,
    LogOut,
    Network,
    Plus,
    Server,
    Settings,
    SlidersHorizontal,
    Thermometer,
    TriangleAlert,
  } from 'lucide-svelte';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';
  import { signOut, session } from '../session.svelte';
  import NotificationIcon from './NotificationIcon.svelte';
  import { tr } from '../monitor/common';
  import type { TabId } from '../types';

  let { onNavigate }: { onNavigate?: () => void } = $props();
  let logoutError = $state(false);
  const settings=$derived(store.tab==='settings');
  const section=$derived(store.settingsSection==='rules'||store.settingsSection==='general'?store.settingsSection:'notifications');
  const configuring=$derived(settings && section!=='general');
  const categories=$derived([
    {id:'general',icon:Settings,label:i18n.t('settings.general')},
    {id:'rules',icon:SlidersHorizontal,label:i18n.t('alerts.rules')},
    {id:'notifications',icon:NotificationIcon,label:tr('通知','Notifications')}
  ] as const);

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
      { id: 'temperature', labelKey: 'nav.temperature', icon: Thermometer },
      { id: 'hardware', labelKey: 'nav.hardware', icon: Microchip },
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
    {#if settings}
    <div class="rail-label">{i18n.t('nav.settings')}</div>
    <nav class="space-y-0.5" aria-label={tr('设置分类','Settings categories')}>
      {#each categories as item}
        {@const Icon=item.icon}
        <button class="sidebar-item" aria-current={section===item.id?'page':undefined}
          onclick={()=>{store.showSettings(item.id);onNavigate?.()}}>
          <Icon size={17}/><span>{item.label}</span>
        </button>
      {/each}
    </nav>
    {:else}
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
    {/if}

    <!-- Nodes section -->
    {#if !settings || configuring}
    {#if configuring}
    <div class="rail-label node-heading">{tr('配置范围','Scope')}</div>
    <button class="sidebar-item node-item" aria-pressed={store.monitorHost==='*'}
      onclick={()=>{store.setMonitorHost('*');onNavigate?.()}}>
      <span class="flex items-center"><Layers size={14}/>{tr('系统默认','System defaults')}</span>
    </button>
    {:else}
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
    {/if}

    <div class="rail-nodes space-y-0.5 overflow-y-auto">
      {#each store.fleet as h (h.id)}
        {@const active = (configuring?store.monitorHost:store.hostId) === h.id}
        {@const warning = h.online && store.connected ? i18n.collectionIssues(h.collection_issues, h.gpu_fallback_kind) : ''}
        <button
          type="button"
          onclick={() => {
            if(configuring) store.setMonitorHost(h.id);
            else store.setHost(h.id);
            onNavigate?.();
          }}
          class="sidebar-item node-item"
          title={[h.name, i18n.t(h.online ? 'status.online' : 'status.offline'), warning].filter(Boolean).join(' · ')}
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
            {#if warning}
              <TriangleAlert size={13} class="shrink-0 text-[var(--warn)]" aria-label={warning} />
            {/if}
          </span>
          {#if configuring}
            {#if store.monitorOwner(section==='rules'?'rules':'notifications',h.id)!=='*'}
              <span class="text-[11px] text-[var(--ink-muted)] shrink-0">{tr('自定义','Custom')}</span>
            {/if}
          {:else}
          <span class="num text-[12px] text-[var(--ink-muted)]" title="CPU">
            {h.online && store.connected && h.cpu_pct != null ? `${h.cpu_pct.toFixed(0)}%` : '—'}
          </span>
          {/if}
        </button>
      {/each}

    </div>
    {/if}
  </div>

  <!-- Preferences -->
  <div class="rail-footer">
    {#if session.current?.enabled}
      {#if logoutError}
        <p class="px-2 text-xs text-[var(--crit)]" role="alert">{tr('退出失败，请重试','Sign out failed. Try again.')}</p>
      {/if}
      <button class="sidebar-item" onclick={() => signOut().catch(() => logoutError = true)}>
        <LogOut size={17}/><span>{tr('退出登录','Sign out')}</span>
      </button>
    {/if}
    {#if settings}
    <button class="sidebar-item" onclick={()=>{store.leaveSettings();onNavigate?.()}}>
      <ArrowLeft size={17}/><span>{tr('返回监控','Back to monitoring')}</span>
    </button>
    {:else}
    <button
      type="button"
      onclick={() => { store.showSettings(); onNavigate?.(); }}
      class="sidebar-item"
    >
      <Settings size={17} strokeWidth={1.75} />
      <span>{i18n.t('nav.settings')}</span>
      <span class="ml-auto text-[11px] text-[var(--ink-muted)]" aria-hidden="true">v{store.version}</span>
    </button>
    {/if}
  </div>
</aside>
