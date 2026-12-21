<script lang="ts">
  import { createElement } from 'react';
  import { reactHost } from './reactHost';
  import { GlassButton } from './upstream/glass-button';

  let { label, accessibleLabel, onclick, plus = false, disabled = false, type = 'button', tone = 'clear' }: {
    label: string;
    accessibleLabel?: string;
    onclick?: (button: HTMLElement) => void;
    plus?: boolean;
    disabled?: boolean;
    type?: 'button' | 'submit';
    tone?: 'clear' | 'accent' | 'danger';
  } = $props();

  const plusIcon = createElement('svg', {
    viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', strokeWidth: 2,
    strokeLinecap: 'round', 'aria-hidden': true,
  }, createElement('path', { d: 'M12 5v14M5 12h14' }));

  let button = $derived(createElement(GlassButton, {
    'aria-label': accessibleLabel ?? label,
    size: 'sm', type, disabled,
    material: tone === 'clear' ? 'clear' : 'tinted',
    className: tone === 'clear' ? '' : tone === 'accent' ? 'bg-[var(--accent)] text-white' : 'bg-[var(--crit)] text-white',
    icon: plus ? plusIcon : undefined,
    iconPosition: 'start', onClick: (event) => onclick?.(event.currentTarget),
  }, label));
</script>

<div class="inline-flex" use:reactHost={button}></div>
