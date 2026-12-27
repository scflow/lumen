<script lang="ts">
  import { createElement } from 'react';
  import { i18n } from '../i18n.svelte';
  import { reactHost } from '../liquid-glass/reactHost';
  import { GlassSearch, type GlassSearchItem } from '../liquid-glass/upstream/glass-search';
  import { store } from '../store.svelte';
  import type { TabId, TimeRange } from '../types';

  let dialog: HTMLDialogElement;
  const views: TabId[] = ['overview', 'compute', 'storage', 'diskio', 'network', 'gpu', 'temperature', 'hardware', 'containers', 'hosts'];
  const ranges: TimeRange[] = ['15m', '1h', '6h', '24h', '7d'];

  function icon(path: string) {
    return createElement('svg', {
      viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', strokeWidth: 1.7,
      strokeLinecap: 'round', strokeLinejoin: 'round', 'aria-hidden': true,
    }, createElement('path', { d: path }));
  }

  const viewIcon = icon('M3 4h18v16H3zM3 9h18M9 9v11');
  const hostIcon = icon('M4 4h16v6H4zM4 14h16v6H4zM7 7h.01M7 17h.01');
  const containerIcon = icon('m12 3 9 5v8l-9 5-9-5V8zM3 8l9 5 9-5M12 13v8');
  const actionIcon = icon('m13 2-8 12h7l-1 8 8-12h-7z');

  type Command = GlassSearchItem & { run: () => void };
  let sources = $derived.by(() => {
    const actions: Command[] = [
      { value: 'add-host', label: i18n.t('cmd.add_host'), run: () => store.openAddHost() },
      { value: 'settings', label: i18n.t('nav.settings'), keywords: ['Settings', 'Preferences'], run: () => store.showSettings() },
      { value: 'rules', label: i18n.t('alerts.rules'), keywords: ['Alerts', 'Rules'], run: () => store.showSettings('rules') },
      { value: 'notifications', label: i18n.lang==='zh'?'通知':'Notifications', keywords: ['Notifications', '静音'], run: () => store.showSettings('notifications') },
      { value: 'channels', label: i18n.lang==='zh'?'通知渠道':'Notification channels', keywords: ['飞书', 'Telegram', 'Webhook'], run: () => store.showSettings('channels') },
      { value: 'theme', label: i18n.t('cmd.toggle_theme'), run: () => store.toggleTheme() },
      { value: 'theme-system', label: i18n.lang === 'zh' ? '外观跟随系统' : 'Use System Appearance', run: () => store.setTheme('system') },
      { value: 'language', label: i18n.t('cmd.toggle_lang'), run: () => i18n.toggle() },
      ...ranges.map((range) => ({
        value: `range-${range}`, label: range, keywords: [i18n.t('cmd.group_range')],
        run: () => store.setRange(range),
      })),
    ];
    if (store.desktopZoomSupported) {
      actions.push(
        { value: 'zoom-in', label: i18n.t('settings.zoom_in'), description: 'Ctrl +', run: () => store.zoomIn() },
        { value: 'zoom-out', label: i18n.t('settings.zoom_out'), description: 'Ctrl -', run: () => store.zoomOut() },
        { value: 'zoom-reset', label: i18n.t('settings.zoom_reset'), description: 'Ctrl 0', run: () => store.resetZoom() },
      );
    }
    return [
      {
        value: 'views', label: i18n.t('cmd.group_view'), icon: viewIcon,
        items: views.map((tab) => ({ value: tab, label: i18n.t(`nav.${tab}`), run: () => store.setTab(tab) })),
      },
      {
        value: 'hosts', label: i18n.t('cmd.group_host'), icon: hostIcon,
        items: store.fleet.map((host) => ({
          value: host.id,
          label: host.id === 'local' ? i18n.t('common.local') : host.name,
          description: i18n.t(host.online ? 'status.online' : 'status.offline'),
          keywords: [host.name, host.id],
          run: () => {
            store.setHost(host.id);
            if (store.tab === 'settings') store.setTab('overview');
          },
        })),
      },
      {
        value: 'containers', label: i18n.t('cmd.group_container'), icon: containerIcon,
        items: (store.snapshot?.docker.items ?? []).map((container) => ({
          value: container.id, label: container.name, description: container.state,
          run: () => {
            store.setTab('containers');
            store.logContainer = container;
          },
        })),
      },
      { value: 'actions', label: i18n.t('cmd.group_action'), icon: actionIcon, items: actions },
    ];
  });

  let search = $derived(createElement(GlassSearch, {
    layers: sources.filter((source) => source.items.length > 0),
    label: i18n.t('sidebar.search'),
    placeholder: i18n.t('cmd.placeholder'),
    empty: i18n.t('cmd.empty'),
    limit: 20,
    tempo: 'quick',
    layersAfter: 450,
    arrive: true,
    className: '!w-full',
    onAction(item, layer) {
      dialog.close();
      sources.find((source) => source.value === layer.value)?.items
        .find((command) => command.value === item.value)?.run();
    },
  }));

  function focusSearch(node: HTMLElement) {
    const observer = new MutationObserver(() => {
      const field = node.querySelector('input');
      if (!field) return;
      field.focus({ preventScroll: true });
      observer.disconnect();
    });
    observer.observe(node, { childList: true, subtree: true });
    return { destroy: () => observer.disconnect() };
  }

  $effect(() => {
    if (store.commandOpen && !dialog.open) dialog.showModal();
    if (!store.commandOpen && dialog.open) dialog.close();
  });
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions (Escape and keyboard focus are native dialog behavior) -->
<dialog
  bind:this={dialog}
  class="command-dialog"
  aria-label={i18n.t('sidebar.search')}
  onclose={() => (store.commandOpen = false)}
  onclick={(event) => { if (event.target === dialog) dialog.close(); }}
>
  {#if store.commandOpen}
    <div class="command-search" use:focusSearch use:reactHost={search}></div>
  {/if}
</dialog>
