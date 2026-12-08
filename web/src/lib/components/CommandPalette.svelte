<script lang="ts">
  import { Search } from 'lucide-svelte';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';
  import type { TabId, TimeRange } from '../types';

  let query = $state('');
  let inputEl: HTMLInputElement | null = $state(null);

  interface CmdItem {
    id: string;
    group: string;
    label: string;
    hint?: string;
    run: () => void;
  }

  let items = $derived.by((): CmdItem[] => {
    const out: CmdItem[] = [];
    out.push({
      id: 'add-host',
      group: i18n.t('cmd.group_action'),
      label: i18n.t('cmd.add_host'),
      run: () => (store.addHostOpen = true),
    });

    const navs: [TabId, string][] = [
      ['overview', i18n.t('nav.overview')],
      ['compute', i18n.t('nav.compute')],
      ['storage', i18n.t('nav.storage')],
      ['diskio', i18n.t('nav.diskio')],
      ['network', i18n.t('nav.network')],
      ['gpu', i18n.t('nav.gpu')],
      ['containers', i18n.t('nav.containers')],
      ['hosts', i18n.t('nav.hosts')],
    ];
    for (const [id, label] of navs) {
      out.push({
        id: `tab-${id}`,
        group: i18n.t('cmd.group_view'),
        label,
        run: () => store.setTab(id),
      });
    }
    for (const h of store.fleet) {
      out.push({
        id: `host-${h.id}`,
        group: i18n.t('cmd.group_host'),
        label: h.id === 'local' ? i18n.t('common.local') : h.name,
        hint: h.online ? i18n.t('status.online') : i18n.t('status.offline'),
        run: () => store.setHost(h.id),
      });
    }
    for (const r of ['15m', '1h', '6h', '24h', '7d'] as TimeRange[]) {
      out.push({
        id: `range-${r}`,
        group: i18n.t('cmd.group_range'),
        label: r,
        run: () => store.setRange(r),
      });
    }
    for (const c of store.snapshot?.docker.items ?? []) {
      out.push({
        id: `ct-${c.id}`,
        group: i18n.t('cmd.group_container'),
        label: c.name,
        hint: c.state,
        run: () => {
          store.setTab('containers');
          store.logContainer = c;
        },
      });
    }
    out.push({
      id: 'toggle-theme',
      group: i18n.t('cmd.group_action'),
      label: i18n.t('cmd.toggle_theme'),
      run: () => store.toggleTheme(),
    });
    out.push({
      id: 'toggle-lang',
      group: i18n.t('cmd.group_action'),
      label: i18n.t('cmd.toggle_lang'),
      run: () => i18n.toggle(),
    });
    if (store.desktopZoomSupported) {
      out.push(
        {
          id: 'zoom-in',
          group: i18n.t('cmd.group_action'),
          label: i18n.lang === 'zh' ? '放大界面' : 'Zoom In',
          hint: 'Ctrl +',
          run: () => store.zoomIn(),
        },
        {
          id: 'zoom-out',
          group: i18n.t('cmd.group_action'),
          label: i18n.lang === 'zh' ? '缩小界面' : 'Zoom Out',
          hint: 'Ctrl -',
          run: () => store.zoomOut(),
        },
        {
          id: 'zoom-reset',
          group: i18n.t('cmd.group_action'),
          label: i18n.lang === 'zh' ? '重置缩放 (100%)' : 'Reset Zoom (100%)',
          hint: 'Ctrl 0',
          run: () => store.resetZoom(),
        },
      );
    }

    const q = query.trim().toLowerCase();
    if (!q) return out.slice(0, 14);
    return out
      .filter((x) => x.label.toLowerCase().includes(q) || x.group.toLowerCase().includes(q))
      .slice(0, 14);
  });

  $effect(() => {
    if (store.commandOpen) {
      query = '';
      setTimeout(() => inputEl?.focus(), 10);
    }
  });

  function close() {
    store.commandOpen = false;
  }

  function exec(item: CmdItem) {
    item.run();
    close();
  }
</script>

{#if store.commandOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="fixed inset-0 z-50 flex items-start justify-center bg-black/45 px-4 pt-[14vh] backdrop-blur-[2px]"
    onclick={close}
    onkeydown={(e) => e.key === 'Escape' && close()}
  >
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
    <div
      role="dialog"
      aria-modal="true"
      tabindex="-1"
      class="w-full max-w-lg overflow-hidden rounded-[14px] border border-[var(--border)] bg-[var(--surface)]"
      style="box-shadow: var(--shadow-modal)"
      onclick={(e) => e.stopPropagation()}
    >
      <div class="flex items-center gap-2.5 border-b border-[var(--border)] px-4 py-3">
        <Search class="h-4 w-4 text-[var(--ink-muted)]" />
        <input
          bind:this={inputEl}
          bind:value={query}
          placeholder={i18n.t('cmd.placeholder')}
          class="w-full bg-transparent text-[13.5px] text-[var(--ink)] outline-none placeholder:text-[var(--ink-muted)]"
          onkeydown={(e) => {
            if (e.key === 'Enter' && items[0]) exec(items[0]);
            if (e.key === 'Escape') close();
          }}
        />
        <span class="mono rounded border border-[var(--border)] px-1.5 py-0.5 text-[10px] text-[var(--ink-muted)]">
          ESC
        </span>
      </div>
      <div class="max-h-80 overflow-y-auto p-1.5">
        {#each items as item}
          <button
            type="button"
            onclick={() => exec(item)}
            class="flex w-full cursor-pointer items-center justify-between rounded-[8px] px-3 py-2 text-left text-[13px] transition hover:bg-[var(--surface-hover)]"
          >
            <div class="flex items-center gap-2.5">
              <span class="w-12 text-[11px] text-[var(--ink-muted)]">{item.group}</span>
              <span class="font-medium text-[var(--ink)]">{item.label}</span>
            </div>
            {#if item.hint}
              <span class="text-xs text-[var(--ink-muted)]">{item.hint}</span>
            {/if}
          </button>
        {/each}
      </div>
    </div>
  </div>
{/if}
