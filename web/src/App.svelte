<script lang="ts">
  import { Menu, Plus } from 'lucide-svelte';
  import { onMount } from 'svelte';
  import AddHostModal from './lib/components/AddHostModal.svelte';
  import CommandPalette from './lib/components/CommandPalette.svelte';
  import LogDrawer from './lib/components/LogDrawer.svelte';
  import Sidebar from './lib/components/Sidebar.svelte';
  import { fmtUptime } from './lib/format';
  import { i18n } from './lib/i18n.svelte';
  import { store } from './lib/store.svelte';
  import type { TimeRange } from './lib/types';
  import ComputeView from './lib/views/ComputeView.svelte';
  import ContainersView from './lib/views/ContainersView.svelte';
  import DiskIoView from './lib/views/DiskIoView.svelte';
  import GpuAiView from './lib/views/GpuAiView.svelte';
  import HostsAlertsView from './lib/views/HostsAlertsView.svelte';
  import NetworkView from './lib/views/NetworkView.svelte';
  import OverviewView from './lib/views/OverviewView.svelte';
  import StorageView from './lib/views/StorageView.svelte';

  const ranges: TimeRange[] = ['15m', '1h', '6h', '24h', '7d'];
  let mobileMenuOpen = $state(false);

  let snap = $derived(store.snapshot);
  let activeHostLabel = $derived(
    store.hostId === 'local'
      ? (snap?.hostname ?? i18n.t('common.local'))
      : (store.currentHostSummary?.name ?? store.hostId),
  );

  onMount(() => {
    store.start();
    let lastWheelAt = 0;

    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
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
      window.removeEventListener('keydown', onKey, { capture: true });
      window.removeEventListener('wheel', onWheel, { capture: true });
      store.stop();
    };
  });
</script>

<div class="flex min-h-screen bg-[var(--bg)] text-[var(--ink)]">
  <!-- Desktop Sidebar -->
  <div class="sticky top-0 hidden h-screen md:block">
    <Sidebar />
  </div>

  <!-- Mobile Sidebar Drawer -->
  {#if mobileMenuOpen}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="fixed inset-0 z-40 flex bg-black/45 md:hidden"
      onclick={() => (mobileMenuOpen = false)}
      onkeydown={(e) => e.key === 'Escape' && (mobileMenuOpen = false)}
    >
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
      <div onclick={(e) => e.stopPropagation()}>
        <Sidebar />
      </div>
    </div>
  {/if}

  <!-- Main Workspace -->
  <div class="flex min-w-0 flex-1 flex-col">
    <!-- Clean Context Top Bar -->
    <header class="sticky top-0 z-20 flex h-[52px] items-center justify-between gap-3 border-b border-[var(--border)] bg-[var(--bg)]/90 px-5 backdrop-blur-md">
      <div class="flex min-w-0 items-center gap-3">
        <button
          type="button"
          onclick={() => (mobileMenuOpen = true)}
          class="inline-flex h-8 w-8 cursor-pointer items-center justify-center rounded-[7px] text-[var(--ink-secondary)] hover:bg-[var(--surface-hover)] md:hidden"
        >
          <Menu class="h-4 w-4" />
        </button>

        <div class="flex min-w-0 items-baseline gap-2.5">
          <h1 class="truncate text-[15px] font-semibold tracking-tight text-[var(--ink)]">
            {activeHostLabel}
          </h1>
          {#if snap}
            <span class="hidden truncate text-xs text-[var(--ink-muted)] lg:inline">
              {snap.os_name} · {snap.arch} · {i18n.t('common.uptime')} {fmtUptime(snap.uptime_s)}
            </span>
          {/if}
        </div>
      </div>

      <div class="flex items-center gap-2.5">
        <div class="seg-track">
          {#each ranges as r}
            <button
              type="button"
              class="seg-btn mono !px-2 !text-[11.5px]"
              data-active={store.range === r}
              onclick={() => store.setRange(r)}
            >
              {r}
            </button>
          {/each}
        </div>

        <button
          type="button"
          onclick={() => store.openAddHost('config')}
          class="btn-ghost hidden sm:inline-flex"
        >
          <Plus class="h-3.5 w-3.5" />
          <span>{i18n.t('hosts.add_btn')}</span>
        </button>
      </div>
    </header>

    <!-- Content -->
    <main class="mx-auto w-full max-w-[1260px] flex-1 p-5">
      {#if store.tab === 'overview'}
        <OverviewView />
      {:else if store.tab === 'compute'}
        <ComputeView />
      {:else if store.tab === 'storage'}
        <StorageView />
      {:else if store.tab === 'diskio'}
        <DiskIoView />
      {:else if store.tab === 'network'}
        <NetworkView />
      {:else if store.tab === 'gpu'}
        <GpuAiView />
      {:else if store.tab === 'containers'}
        <ContainersView />
      {:else if store.tab === 'hosts'}
        <HostsAlertsView />
      {/if}
    </main>
  </div>

  <AddHostModal />
  <CommandPalette />
  <LogDrawer />

  {#if store.desktopZoomSupported && store.zoomToastVisible}
    <div
      class="num mono pointer-events-none fixed right-5 bottom-5 z-50 rounded-[9px] border border-[var(--border-strong)] bg-[var(--surface)]/95 px-3 py-1.5 text-xs font-semibold text-[var(--ink)] shadow-lg backdrop-blur-sm"
    >
      {Math.round(store.zoom * 100)}%
    </div>
  {/if}
</div>
