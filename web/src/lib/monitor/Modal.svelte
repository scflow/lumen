<script lang="ts">
  import { onMount, type Snippet } from 'svelte';
  import { X } from 'lucide-svelte';
  import GlassSurface from '../liquid-glass/GlassSurface.svelte';
  import { i18n } from '../i18n.svelte';

  let { title, close, children, wide = false, busy = false }: {
    title: string;
    close: () => void;
    children: Snippet;
    wide?: boolean;
    busy?: boolean;
  } = $props();
  let dialog: HTMLDialogElement;
  onMount(() => {
    dialog.showModal();
    return () => dialog.close();
  });
</script>

<svelte:window onkeydown={event => {
  if (busy && event.key === 'Escape') event.preventDefault();
}} />

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions (Escape and focus are handled by the dialog) -->
<dialog class="settings-dialog monitor-dialog" class:wide bind:this={dialog} aria-label={title}
  onclick={event => { if (event.target === dialog && !busy) close(); }}
  oncancel={event => { event.preventDefault(); if (!busy) close(); }}>
  <section class="host-dialog relative flex flex-col overflow-clip">
    <GlassSurface />
    <header data-glass-skip class="card-header shrink-0">
      <h2>{title}</h2>
      <button type="button" class="icon-control" aria-label={i18n.t('common.close')} disabled={busy} onclick={close}>
        <X size={16}/>
      </button>
    </header>
    <div data-glass-skip class="monitor-content">
      {@render children()}
    </div>
  </section>
</dialog>
