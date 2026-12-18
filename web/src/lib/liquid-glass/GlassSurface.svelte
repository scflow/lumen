<script lang="ts">
  import { createElement } from 'react';
  import { store } from '../store.svelte';
  import { reactHost } from './reactHost';
  import { GlassCard } from './upstream/glass-card';

  const surface = createElement(GlassCard, {
    className: 'absolute inset-0 rounded-[var(--radius-overlay)]',
    blur: 10,
    tint: 0.82,
  });
</script>

{#key store.theme}
  <div
    class="glass-surface pointer-events-none absolute inset-0 -z-10"
    aria-hidden="true"
    use:reactHost={surface}
  ></div>
{/key}
