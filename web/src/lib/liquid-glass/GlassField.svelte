<script lang="ts">
  import { createElement } from 'react';
  import { reactHost } from './reactHost';
  import { GlassInput } from './upstream/glass-input';
  import { i18n } from '../i18n.svelte';

  let {
    label, value = $bindable(), type = 'text', required = false,
    placeholder, min, max, step, maxLength, onchange,
  }: {
    label: string;
    value?: string | number | null;
    type?: 'text' | 'password' | 'number';
    required?: boolean;
    placeholder?: string;
    min?: number;
    max?: number;
    step?: number;
    maxLength?: number;
    onchange?: () => void;
  } = $props();

  const id = $props.id();
  const field = $derived(createElement(GlassInput, {
    id, type, required, placeholder, min, max, step, maxLength,
    value: value == null ? '' : String(value),
    onValueChange: (next) => {
      value = type === 'number' ? (next === '' ? undefined : Number(next)) : next;
      onchange?.();
    },
    clearLabel: i18n.t('common.clear'),
    clearable: type === 'text',
    autoComplete: type === 'password' ? 'new-password' : 'off',
    spellCheck: false,
    className: 'glass-filter w-full',
    inputClassName: 'sm:!text-[13px]',
    optics: { shadow: 0.2, shadowOffset: 0.35, shadowSoftness: 0.45 },
  }));
</script>

<div class="min-w-0 w-full">
  <label class="mb-1 block text-xs font-medium text-[var(--ink-secondary)]" for={id}>{label}</label>
  <div use:reactHost={field}></div>
</div>
