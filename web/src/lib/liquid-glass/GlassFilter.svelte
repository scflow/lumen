<script lang="ts">
  import { createElement } from 'react';
  import { i18n } from '../i18n.svelte';
  import { reactHost } from './reactHost';
  import { GlassInput } from './upstream/glass-input';

  let { label, placeholder = label, value = $bindable('') }: {
    label: string;
    placeholder?: string;
    value?: string;
  } = $props();

  const lens = createElement('svg', {
    viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', strokeWidth: 2,
    strokeLinecap: 'round', 'aria-hidden': true,
  }, createElement('circle', { cx: 11, cy: 11, r: 6.5 }),
  createElement('path', { d: 'm16 16 4 4' }));

  let filter = $derived(createElement(GlassInput, {
    'aria-label': label,
    value, placeholder, size: 'sm', start: lens,
    className: 'glass-filter w-full',
    optics: { shadow: 0.2, shadowOffset: 0.35, shadowSoftness: 0.45 },
    autoComplete: 'off',
    clearLabel: i18n.t('common.clear'),
    onValueChange: (next) => (value = next),
  }));
</script>

<div class="min-w-0 w-full" use:reactHost={filter}></div>
