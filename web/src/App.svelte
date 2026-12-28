<script lang="ts">
  import { ChevronLeft, ChevronRight, Menu, PanelLeft, Search, TriangleAlert } from 'lucide-svelte';
  import { onMount, tick } from 'svelte';
  import AddHostModal from './lib/components/AddHostModal.svelte';
  import CommandPalette from './lib/components/CommandPalette.svelte';
  import GlassRange from './lib/components/GlassRange.svelte';
  import NotificationIcon from './lib/components/NotificationIcon.svelte';
  import MonitorSections from './lib/monitor/Sections.svelte';
  import GlassButton from './lib/liquid-glass/GlassButton.svelte';
  import LogDrawer from './lib/components/LogDrawer.svelte';
  import Sidebar from './lib/components/Sidebar.svelte';
  import {tr} from './lib/monitor/common';
  import SettingsView from './lib/views/SettingsView.svelte';
  import WindowControls from './lib/components/WindowControls.svelte';
  import { i18n, type I18nKey } from './lib/i18n.svelte';
  import { store } from './lib/store.svelte';
  import type { TabId } from './lib/types';
  import ComputeView from './lib/views/ComputeView.svelte';
  import ContainersView from './lib/views/ContainersView.svelte';
  import DiskIoView from './lib/views/DiskIoView.svelte';
  import GpuAiView from './lib/views/GpuAiView.svelte';
  import HardwareView from './lib/views/HardwareView.svelte';
  import TemperatureView from './lib/views/TemperatureView.svelte';
  import HostsAlertsView from './lib/views/HostsAlertsView.svelte';
  import NetworkView from './lib/views/NetworkView.svelte';
  import OverviewView from './lib/views/OverviewView.svelte';
  import StorageView from './lib/views/StorageView.svelte';

  const views = {
    hardware: HardwareView,
    temperature: TemperatureView,
    overview: OverviewView, compute: ComputeView, storage: StorageView, diskio: DiskIoView,
    network: NetworkView, gpu: GpuAiView, containers: ContainersView, hosts: HostsAlertsView, settings: SettingsView,
  };
  const historicalViews = new Set<TabId>(['overview', 'compute', 'diskio', 'network', 'gpu', 'temperature']);
  let View = $derived(views[store.tab]);
  const settings = $derived(store.tab==='settings');
  const settingsTitle = $derived({
    general:i18n.t('nav.settings'),rules:i18n.t('alerts.rules'),notifications:tr('通知','Notifications'),
    items:tr('通知项目','Event notifications'),channels:tr('通知渠道','Notification channels'),deliveries:tr('发送记录','Delivery history')
  }[store.settingsSection]);
  const platformOnly = $derived(store.snapshot?.platform_gpus?.length && !store.snapshot.gpus.length);
  let hasHistory = $derived(historicalViews.has(store.tab) && !(store.tab === 'gpu' && platformOnly));
  let hostScoped = $derived(store.tab !== 'hosts' && store.tab !== 'settings');
  let lastView: TabId | undefined;

  function showView(node: HTMLElement, tab: TabId) {
    const changed = lastView !== undefined && tab !== lastView;
    lastView = tab;
    if (!changed) return;

    node.parentElement?.scrollTo(0, 0);
    if (matchMedia('(prefers-reduced-motion: reduce)').matches ||
        document.activeElement?.matches(':focus-visible')) return;

    const animation = node.animate([{ opacity: 0.45, transform: 'translateY(4px)' }, { opacity: 1, transform: 'none' }], {
      duration: 190,
      easing: getComputedStyle(node).getPropertyValue('--ease-out').trim(),
    });
    return { destroy: () => animation.cancel() };
  }

  let mobileMenuOpen = $state(false);
  let railHidden = $state(false);
  const nativeCaption = '__LUMEN_CAPTION__' in window;
  let mobileNav: HTMLDialogElement;
  const commandShortcut = /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘ K' : 'Ctrl K';

  async function openNavigation() {
    mobileMenuOpen = true;
    await tick();
    mobileNav.showModal();
  }

  let snap = $derived(store.snapshot);
  let host = $derived(store.currentHostSummary);
  let hostStatus = $derived<I18nKey>(!store.connected ? 'status.reconnecting' :
    host && !host.online && host.last_seen_ms > 0 ? 'status.offline' :
    !host?.online ? 'status.waiting' : 'status.online');
  let issues = $derived(hostStatus === 'status.online' ? host?.collection_issues : undefined);
  let degraded = $derived(hostStatus === 'status.online' && host?.gpu_fallback_kind === 'matched_nvml');
  let stale = $derived(issues?.some(issue => issue.source === 'system'));
  let activeHostLabel = $derived(
    store.hostId === 'local'
      ? (snap?.hostname ?? i18n.t('common.local'))
      : (store.currentHostSummary?.name ?? store.hostId),
  );

  onMount(() => {
    store.start();
    let lastWheelAt = 0;
    const wide = matchMedia('(min-width: 48rem)');
    const closeWideNav = () => {
      if (wide.matches && mobileNav.open) mobileNav.close();
    };
    wide.addEventListener('change', closeWideNav);

    const onKey = (e: KeyboardEvent) => {
      if(e.altKey && !e.ctrlKey && !e.shiftKey && (e.key==='ArrowLeft'||e.key==='ArrowRight')
          && !document.querySelector('dialog[open]') && !store.commandOpen) {
        if(e.key==='ArrowLeft'?store.canBack:store.canForward){
          e.preventDefault();
          if(e.key==='ArrowLeft')store.back();else store.forward();
        }
        return;
      }
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        if (document.querySelector('.monitor-dialog[open]')) return;
        if (mobileNav.open) mobileNav.close();
        store.commandOpen = !store.commandOpen;
        return;
      }
      if (store.desktopZoomSupported && (e.ctrlKey || e.metaKey) && !e.altKey) {
        if (e.key === '+' || e.key === '=' || e.code === 'NumpadAdd') {
          e.preventDefault();
          store.zoomIn();
        } else if (e.key === '-' || e.key === '_' || e.code === 'NumpadSubtract') {
          e.preventDefault();
          store.zoomOut();
        } else if (e.key === '0' || e.code === 'Numpad0') {
          e.preventDefault();
          store.resetZoom();
        }
      }
    };

    const onWheel = (e: WheelEvent) => {
      if (!store.desktopZoomSupported || !(e.ctrlKey || e.metaKey)) return;
      e.preventDefault();
      const now = Date.now();
      if (now - lastWheelAt < 65) return;
      lastWheelAt = now;
      if (e.deltaY < 0) store.zoomIn();
      else if (e.deltaY > 0) store.zoomOut();
    };

    window.addEventListener('keydown', onKey, { capture: true });
    window.addEventListener('wheel', onWheel, { passive: false, capture: true });
    return () => {
      wide.removeEventListener('change', closeWideNav);
      window.removeEventListener('keydown', onKey, { capture: true });
      window.removeEventListener('wheel', onWheel, { capture: true });
      store.stop();
    };
  });
</script>

<div class="app-shell" class:rail-hidden={railHidden} class:native-caption={nativeCaption}>
  <!-- Desktop Sidebar -->
  <div class="desktop-rail hidden md:block" id="desktop-navigation">
    <Sidebar />
  </div>

  <!-- Mobile Sidebar Drawer -->
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions (native dialog handles Escape) -->
  <dialog
    bind:this={mobileNav}
    class="mobile-navigation"
    id="mobile-navigation"
    aria-label={i18n.t('sidebar.navigation')}
    onclose={() => (mobileMenuOpen = false)}
    onclick={(e) => { if (e.target === mobileNav) mobileNav.close(); }}
  >
    {#if mobileMenuOpen}
      <Sidebar onNavigate={() => mobileNav.close()} />
    {/if}
  </dialog>

  <!-- Main Workspace -->
  <div class="workspace">
    <header class="toolbar-layout" data-tauri-drag-region="deep">
      <div class="toolbar-context">
        <button
          type="button"
          onclick={openNavigation}
          aria-label={i18n.t('sidebar.navigation')}
          aria-expanded={mobileMenuOpen}
          aria-controls="mobile-navigation"
          class="icon-control nav-toggle mobile-only"
        >
          <Menu class="h-4 w-4" />
        </button>

        <button type="button" class="icon-control nav-toggle desktop-only"
          title={i18n.t('sidebar.toggle')} aria-expanded={!railHidden} aria-controls="desktop-navigation"
          onclick={() => (railHidden = !railHidden)}>
          <PanelLeft size={18} strokeWidth={1.7} aria-hidden="true" />
        </button>
        {#if settings || store.canForward || store.fromSettings}
          <div class="navigation-history flex shrink-0" data-tauri-drag-region="false">
            <button class="icon-control" disabled={!store.canBack} aria-label={tr('返回','Back')} title={tr('返回','Back')+' (Alt + ←)'} onclick={()=>store.back()}>
              <ChevronLeft size={19}/>
            </button>
            <button class="icon-control" disabled={!store.canForward} aria-label={tr('前进','Forward')} title={tr('前进','Forward')+' (Alt + →)'} onclick={()=>store.forward()}>
              <ChevronRight size={19}/>
            </button>
          </div>
        {/if}
        <div class="toolbar-identity">
          <h1 id="view-title" class="toolbar-title">
            {settings?settingsTitle:i18n.t(`nav.${store.tab}`)}
          </h1>
          {#if hostScoped}
            <div class="toolbar-host" title={`${activeHostLabel} · ${i18n.t(hostStatus)}`}>
              <span class="status-dot" class:connected={hostStatus === 'status.online'}></span>
              <span class="truncate">{activeHostLabel}</span>
              {#if hostStatus !== 'status.online'}
                <span class="host-warning">{i18n.t(hostStatus)}</span>
              {:else if issues?.length}
                <span class="text-[var(--ok)]">{i18n.t('status.online')}</span>
              {:else if snap?.os_name && store.tab !== 'overview'}
                <span class="toolbar-os truncate">· {snap.os_name}</span>
              {/if}
            </div>
          {/if}
        </div>
        <button type="button" class="icon-control toolbar-search"
          aria-label={i18n.t('sidebar.search')} title={`${i18n.t('sidebar.search')} (${commandShortcut})`}
          onclick={() => (store.commandOpen = true)}>
          <Search size={18} strokeWidth={1.75} aria-hidden="true" />
        </button>
      </div>

      <div class="toolbar-actions" class:toolbar-settings={settings} class:toolbar-history={hasHistory || store.tab==='hosts'} data-tauri-drag-region="false">
        {#if hasHistory}
          <GlassRange />
        {:else if store.tab==='hosts'}
          <MonitorSections />
        {/if}
        {#if store.activeAlerts.length && store.tab !== 'hosts'}
          {@const alertLabel = `${i18n.t('alerts.active')} ${store.activeAlerts.length} · ${i18n.t(store.hasCriticalAlerts ? 'alerts.critical' : 'alerts.warning')}`}
          <button class="icon-control toolbar-alerts num" title={alertLabel} aria-label={alertLabel}
            onclick={() => store.showAlerts('events')}>
            <NotificationIcon size={19} severity={store.hasCriticalAlerts ? 'crit' : 'warn'} />
            {store.activeAlerts.length}
          </button>
        {/if}
        {#if store.tab === 'overview'}
          <div class="overview-add shrink-0">
            <GlassButton plus label={i18n.t('hosts.add_btn')} onclick={(button) => store.openAddHost('config', button)} />
          </div>
        {/if}
      </div>
      {#if nativeCaption}
        <WindowControls />
      {/if}
    </header>

    <!-- Content -->
    <main class="workspace-main" aria-labelledby="view-title">
      {#if hostScoped && (issues?.length || (degraded && store.tab !== 'hardware'))}
        <div role="status" class="mb-3 flex items-center gap-2 rounded-lg bg-[var(--warn-soft)] px-3 py-2 text-[13px] text-[var(--warn)]">
          <TriangleAlert size={16} class="shrink-0" aria-hidden="true" />
          <span>
            {i18n.collectionIssues(issues, host?.gpu_fallback_kind)}
            {#if stale && snap}
              · {i18n.t('probe.last')} {new Date(snap.at_ms).toLocaleString()}
            {/if}
            {#if issues?.length} · {i18n.t('probe.retry')}{/if}
          </span>
          {#if host?.gpu_fallback_kind && store.tab !== 'hardware'}
            <button type="button" class="ml-auto shrink-0 cursor-pointer font-medium text-[var(--accent)]"
              onclick={() => store.setTab('hardware')}>{i18n.t('nav.hardware')}</button>
          {/if}
        </div>
      {/if}
      {#key store.tab}
        <div use:showView={store.tab}>
          {#if hostScoped && stale && !snap && store.tab !== 'temperature' && store.tab !== 'hardware'}
            <div class="card empty">{i18n.t('probe.empty')}</div>
          {:else}
            <View />
          {/if}
        </div>
      {/key}
    </main>
  </div>

  <AddHostModal />
  <CommandPalette />
  <LogDrawer />

  {#if store.desktopZoomSupported && store.zoomToastVisible}
    <div
      class="glass-track num mono pointer-events-none fixed right-5 bottom-5 z-50 px-3 py-1.5 text-xs font-semibold text-[var(--ink)]"
    >
      {Math.round(store.zoom * 100)}%
    </div>
  {/if}
</div>
