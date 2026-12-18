<script lang="ts" generics="Value extends string">
  import { createElement } from 'react';
  import { reactHost } from './reactHost';
  import { GlassSelect } from './upstream/glass-select';

  let { label, options, value, onChange, labelHidden = false }: {
    label: string;
    options: ReadonlyArray<{ value: Value; label: string; disabled?: boolean }>;
    value: Value;
    onChange: (value: Value) => void;
    labelHidden?: boolean;
  } = $props();

  let element = $derived(createElement(GlassSelect, {
    label, options: [...options], value, tempo: 'quick',
    onValueChange(next) {
      const option = options.find((option) => option.value === next);
      if (option) onChange(option.value);
    },
    className: labelHidden ? 'glass-select glass-select-compact !w-full' : 'glass-select !w-full',
  }));
</script>

<div class="min-w-0 w-full" use:reactHost={element}></div>
