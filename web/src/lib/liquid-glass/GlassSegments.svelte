<script lang="ts" generics="Value extends string">
  import { createElement } from 'react';
  import { reactHost } from './reactHost';
  import { GlassTabs, type GlassTabsProps } from './upstream/glass-tabs';

  let { label, value, options, onChange, size, className, fullWidth = false }: {
    label: string;
    value: Value;
    options: GlassTabsProps<Value>['options'];
    onChange: (value: Value) => void;
    size?: GlassTabsProps<Value>['size'];
    className?: string;
    fullWidth?: boolean;
  } = $props();

  let tabs = $derived(createElement(GlassTabs<Value>, {
    'aria-label': label, value, options, onValueChange: onChange, size,
    className: `glass-segments ${className ?? ''}`,
    highlightClassName: 'bg-[var(--glass-selection)]',
  }));
</script>

<div class={fullWidth ? 'block w-full' : 'inline-flex shrink-0'} use:reactHost={tabs}></div>
