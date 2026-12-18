<script lang="ts">
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { onMount } from 'svelte';
  import { i18n } from '../i18n.svelte';

  const desktop = getCurrentWindow();
  let maximized = $state(false);
  let sizeLabel = $derived(i18n.t(maximized ? 'window.restore' : 'window.maximize'));

  onMount(() => {
    // Also follows double-click, Win+Arrow and dragging out of maximized state.
    const update = async () => { maximized = await desktop.isMaximized(); };
    void update();
    window.addEventListener('resize', update);
    return () => window.removeEventListener('resize', update);
  });
</script>

<div class="window-controls" data-tauri-drag-region="false">
  <button type="button" title={i18n.t('window.minimize')} aria-label={i18n.t('window.minimize')}
    onclick={() => desktop.minimize()}>
    <svg viewBox="0 0 12 12" aria-hidden="true"><path d="M1 6.5h10" /></svg>
  </button>
  <button type="button" title={sizeLabel} aria-label={sizeLabel} onclick={() => desktop.toggleMaximize()}>
    <svg viewBox="0 0 12 12" aria-hidden="true">
      {#if maximized}
        <path d="M3.5 3.5v-2h7v7h-2m-7-5h7v7h-7z" />
      {:else}
        <rect x="1.5" y="1.5" width="9" height="9" rx="1" />
      {/if}
    </svg>
  </button>
  <button type="button" class="close" aria-label={i18n.t('common.close')}
    title={i18n.t('window.to_tray')} onclick={() => desktop.close()}>
    <svg viewBox="0 0 12 12" aria-hidden="true"><path d="m1 1 10 10M11 1 1 11" /></svg>
  </button>
</div>

<style>
  .window-controls {
    display: flex;
    align-self: stretch;
    margin-inline-end: calc(-1 * var(--workspace-inset));
  }
  button {
    display: grid;
    place-items: center;
    width: 46px;
    color: var(--ink-secondary);
    transition: background-color 100ms ease;
  }
  button:hover { background: var(--surface-hover); }
  button:active { background: var(--border-strong); }
  button.close:hover { color: white; background: #c42b1c; }
  button.close:active { background: #ad2419; }
  button:focus-visible { outline-offset: -3px; }
  svg { width: 12px; height: 12px; stroke: currentColor; fill: none; }
  @container workspace (max-width: 32rem) {
    button { width: 36px; }
  }
</style>
