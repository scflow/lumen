<script lang="ts">
  import { createElement } from 'react';
  import { reactHost } from './reactHost';
  import { GlassButton } from './upstream/glass-button';

  let { label, onclick, plus = false }: {
    label: string;
    onclick: (button: HTMLElement) => void;
    plus?: boolean;
  } = $props();

  const plusIcon = createElement('svg', {
    viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', strokeWidth: 2,
    strokeLinecap: 'round', 'aria-hidden': true,
  }, createElement('path', { d: 'M12 5v14M5 12h14' }));

  let button = $derived(createElement(GlassButton, {
    'aria-label': label,
    size: 'sm', material: 'clear', icon: plus ? plusIcon : undefined,
    iconPosition: 'start', onClick: (event) => onclick(event.currentTarget),
  }, label));
</script>

<div class="inline-flex" use:reactHost={button}></div>
