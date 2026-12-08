<script lang="ts">
  import {
    Activity,
    Box,
    Cpu,
    Gauge,
    HardDrive,
    Languages,
    LayoutGrid,
    Minus,
    Moon,
    Network,
    Plus,
    Search,
    Server,
    Sun,
  } from 'lucide-svelte';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';
  import type { TabId } from '../types';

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
  class="flex h-screen w-[232px] shrink-0 flex-col border-r border-[var(--border)] bg-[var(--sidebar)] select-none"
>
  <!-- Brand -->
  <div class="flex h-[52px] items-center justify-between border-b border-[var(--border)] px-4">
    <button
      type="button"
      onclick={() => store.setTab('overview')}
      class="flex cursor-pointer items-center gap-2 text-left"
    >
      <span
        class="flex h-5 w-5 items-center justify-center rounded-[6px] border border-[var(--border-strong)] bg-[var(--surface)]"
      >
        <span class="h-2 w-2 rounded-full bg-[var(--accent)]"></span>
      </span>
      <span class="text-[14px] font-semibold tracking-tight text-[var(--ink)]">Lumen</span>
      <span class="mono text-[10.5px] text-[var(--ink-muted)]">v{store.version}</span>
    </button>

    <span
      class="h-2 w-2 rounded-full"
      style="background:{store.connected ? 'var(--ok-dot)' : 'var(--warn-dot)'}"
      title={store.connected ? i18n.t('status.live') : i18n.t('status.reconnecting')}
    ></span>
  </div>

  <!-- Navigation -->
  <div class="flex-1 overflow-y-auto px-2.5 py-3">
    <div class="mb-1.5 px-2 text-[11px] font-medium text-[var(--ink-muted)]">
      {i18n.t('sidebar.views')}
    </div>
    <nav class="space-y-0.5" aria-label="Primary">
      {#each navItems as item}
        {@const Icon = item.icon}
        {@const active = store.tab === item.id}
        <button
          type="button"
          onclick={() => store.setTab(item.id)}
          class="flex w-full cursor-pointer items-center gap-2.5 rounded-[8px] px-2.5 py-1.5 text-[13px] transition"
          style="background:{active ? 'var(--surface-active)' : 'transparent'};color:{active
            ? 'var(--ink)'
            : 'var(--ink-secondary)'};font-weight:{active ? 500 : 400}"
        >
          <Icon class="h-4 w-4 shrink-0 opacity-75" strokeWidth={1.75} />
          <span>{i18n.t(item.labelKey)}</span>
        </button>
      {/each}
    </nav>

    <!-- Nodes section -->
    <div class="mt-6 mb-1.5 flex items-center justify-between px-2">
      <span class="text-[11px] font-medium text-[var(--ink-muted)]">
        {i18n.t('sidebar.nodes')}
      </span>
      <button
        type="button"
        onclick={() => store.openAddHost('config')}
        title={i18n.t('sidebar.add_host')}
        class="inline-flex h-5 w-5 cursor-pointer items-center justify-center rounded-[5px] text-[var(--ink-muted)] transition hover:bg-[var(--surface-hover)] hover:text-[var(--ink)]"
      >
        <Plus class="h-3.5 w-3.5" />
      </button>
    </div>

    <div class="space-y-0.5">
      {#each store.fleet as h}
        {@const active = store.hostId === h.id}
        <button
          type="button"
          onclick={() => store.setHost(h.id)}
          class="flex w-full cursor-pointer items-center justify-between gap-2 rounded-[8px] px-2.5 py-1.5 text-[13px] transition"
          style="background:{active ? 'var(--surface-active)' : 'transparent'};color:{active
            ? 'var(--ink)'
            : 'var(--ink-secondary)'};font-weight:{active ? 500 : 400}"
        >
          <span class="flex items-center gap-2 truncate">
            <span
              class="h-1.5 w-1.5 shrink-0 rounded-full"
              style="background:{h.online ? 'var(--ok-dot)' : 'var(--ink-muted)'}"
            ></span>
            <span class="truncate">{h.id === 'local' ? i18n.t('common.local') : h.name}</span>
          </span>
          <span class="num mono text-[11px] text-[var(--ink-muted)]">
            {h.cpu_pct != null ? `${h.cpu_pct.toFixed(0)}%` : '—'}
          </span>
        </button>
      {/each}

      <button
        type="button"
        onclick={() => store.openAddHost('config')}
        class="mt-1 flex w-full cursor-pointer items-center gap-2 rounded-[8px] px-2.5 py-1.5 text-[12.5px] text-[var(--ink-muted)] transition hover:bg-[var(--surface-hover)] hover:text-[var(--ink)]"
      >
        <Plus class="h-3.5 w-3.5" />
        <span>{i18n.t('sidebar.add_host')}</span>
      </button>
    </div>
  </div>

  <!-- Footer controls -->
  <div class="border-t border-[var(--border)] p-2.5">
    <button
      type="button"
      onclick={() => (store.commandOpen = true)}
      class="mb-2 flex w-full cursor-pointer items-center justify-between rounded-[8px] border border-[var(--border)] bg-[var(--surface)] px-2.5 py-1.5 text-xs text-[var(--ink-muted)] transition hover:border-[var(--border-strong)] hover:text-[var(--ink)]"
    >
      <span class="inline-flex items-center gap-1.5">
        <Search class="h-3.5 w-3.5" />
        {i18n.t('sidebar.search')}
      </span>
      <span class="mono text-[10.5px]">⌘K</span>
    </button>

    {#if store.desktopZoomSupported}
      <div
        class="mb-2 flex items-center justify-between rounded-[8px] border border-[var(--border)] bg-[var(--surface)] px-1 py-0.5 text-xs"
      >
        <button
          type="button"
          onclick={() => store.zoomOut()}
          disabled={store.zoom <= 0.51}
          title={i18n.lang === 'zh' ? '缩小 (Ctrl -)' : 'Zoom out (Ctrl -)'}
          class="inline-flex h-6 w-7 cursor-pointer items-center justify-center rounded-[6px] text-[var(--ink-secondary)] transition hover:bg-[var(--surface-hover)] hover:text-[var(--ink)] disabled:cursor-not-allowed disabled:opacity-35"
        >
          <Minus class="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onclick={() => store.resetZoom()}
          title={i18n.lang === 'zh' ? '重置为 100% (Ctrl 0)' : 'Reset to 100% (Ctrl 0)'}
          class="num mono flex-1 cursor-pointer rounded-[6px] py-0.5 text-center text-[11.5px] font-medium text-[var(--ink-secondary)] transition hover:bg-[var(--surface-hover)] hover:text-[var(--ink)]"
        >
          {Math.round(store.zoom * 100)}%
        </button>
        <button
          type="button"
          onclick={() => store.zoomIn()}
          disabled={store.zoom >= 1.99}
          title={i18n.lang === 'zh' ? '放大 (Ctrl +)' : 'Zoom in (Ctrl +)'}
          class="inline-flex h-6 w-7 cursor-pointer items-center justify-center rounded-[6px] text-[var(--ink-secondary)] transition hover:bg-[var(--surface-hover)] hover:text-[var(--ink)] disabled:cursor-not-allowed disabled:opacity-35"
        >
          <Plus class="h-3.5 w-3.5" />
        </button>
      </div>
    {/if}

    <div class="flex items-center justify-between gap-1.5">
      <button
        type="button"
        onclick={() => store.toggleTheme()}
        class="flex flex-1 cursor-pointer items-center justify-center gap-1.5 rounded-[7px] py-1.5 text-xs text-[var(--ink-secondary)] transition hover:bg-[var(--surface-hover)] hover:text-[var(--ink)]"
        title={i18n.t('cmd.toggle_theme')}
      >
        {#if store.theme === 'dark'}
          <Sun class="h-3.5 w-3.5" />
          <span>浅色</span>
        {:else}
          <Moon class="h-3.5 w-3.5" />
          <span>深色</span>
        {/if}
      </button>
      <div class="h-3.5 w-px bg-[var(--border)]"></div>
      <button
        type="button"
        onclick={() => i18n.toggle()}
        class="flex flex-1 cursor-pointer items-center justify-center gap-1.5 rounded-[7px] py-1.5 text-xs text-[var(--ink-secondary)] transition hover:bg-[var(--surface-hover)] hover:text-[var(--ink)]"
        title={i18n.t('cmd.toggle_lang')}
      >
        <Languages class="h-3.5 w-3.5" />
        <span>{i18n.lang === 'zh' ? 'EN' : '中文'}</span>
      </button>
    </div>
  </div>
</aside>
