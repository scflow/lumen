<script lang="ts">
  import { createElement } from 'react';
  import GlassSegments from '../liquid-glass/GlassSegments.svelte';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';
  import { tr } from './common';

  function section(name: string, compact: string, count = 0) {
    return createElement('span', { className: 'flex items-center justify-center gap-1.5' },
      createElement('span', { className: 'section-long' }, name),
      createElement('span', { className: 'section-short' }, compact),
      count > 0 && createElement('span', {
        className: `section-count num ${store.hasCriticalAlerts ? 'tag-crit' : 'tag-warn'}`,
      }, count),
    );
  }

  const hosts = $derived([
    { value: 'fleet', label: tr('主机', 'Hosts') },
    { value: 'events', label: section(tr('告警事件', 'Incidents'), tr('事件', 'Alerts'), store.activeAlerts.length) },
  ] as const);
</script>

  <GlassSegments label={i18n.t('nav.hosts')} value={store.alertSection}
    options={hosts} onChange={value => store.showAlerts(value)} className="monitor-sections" />

<style>
  :global(.monitor-sections .section-short) { display: none; }
  :global(.monitor-sections .section-count) {
    border-radius: 999px;
    font-size: 11px;
    min-width: 17px;
    line-height: 17px;
    padding-inline: 4px;
  }
  @container workspace (width < 49rem) {
    :global(.monitor-sections .section-short) { display: inline; }
    :global(.monitor-sections .section-long) { display: none; }
    :global(.monitor-sections [role="radio"]) { font-size: 12px; padding-inline: 10px; }
  }
  @container workspace (width <= 36rem) {
    :global(.monitor-sections) {
      width: 100%;
    }
    :global(.monitor-sections [role="radio"]) { flex: 1 1 0; padding-inline: 2px; height: 28px; }
  }
</style>
