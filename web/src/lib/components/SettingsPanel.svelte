<script lang="ts">
  import { Download, Languages, Minus, Monitor, Plus, RefreshCw, SunMoon, X } from 'lucide-svelte';
  import { i18n } from '../i18n.svelte';
  import GlassSegments from '../liquid-glass/GlassSegments.svelte';
  import GlassSurface from '../liquid-glass/GlassSurface.svelte';
  import UpdateDialog from './UpdateDialog.svelte';
  import { store } from '../store.svelte';

  let dialog: HTMLDialogElement;
  let updater: UpdateDialog;
  let themes = $derived([
    { value: 'system', label: i18n.t('settings.system') },
    { value: 'light', label: i18n.t('settings.light') },
    { value: 'dark', label: i18n.t('settings.dark') },
  ] as const);
  const languages = [
    { value: 'zh', label: '简体中文' },
    { value: 'en', label: 'English' },
  ] as const;

  $effect(() => {
    if (store.settingsOpen && !dialog.open) dialog.showModal();
    if (!store.settingsOpen && dialog.open) dialog.close();
  });
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions (Escape and keyboard focus are native dialog behavior) -->
<dialog
  bind:this={dialog}
  class="settings-dialog"
  aria-labelledby="settings-title"
  onclose={() => (store.settingsOpen = false)}
  onclick={(event) => { if (event.target === dialog) dialog.close(); }}
>
  {#if store.settingsOpen}
    <section class="host-dialog settings-panel">
      <GlassSurface />
      <header data-glass-skip class="settings-heading">
        <h2 id="settings-title">{i18n.t('settings.title')}</h2>
        <button type="button" class="icon-control" aria-label={i18n.t('common.close')} onclick={() => dialog.close()}>
          <X class="h-4 w-4" />
        </button>
      </header>
      <div data-glass-skip class="settings-list">
        <div class="settings-row">
          <span class="settings-label"><SunMoon class="h-4 w-4" /> {i18n.t('settings.appearance')}</span>
          <GlassSegments label={i18n.t('settings.appearance')} options={themes}
            value={store.themeMode} onChange={(next) => store.setTheme(next)} size="sm" />
        </div>
        <div class="settings-row">
          <span class="settings-label"><Languages class="h-4 w-4" /> {i18n.t('settings.language')}</span>
          <GlassSegments label={i18n.t('settings.language')} options={languages}
            value={i18n.lang} onChange={(next) => i18n.setLanguage(next)} size="sm" />
        </div>
        {#if store.desktopZoomSupported}
          <div class="settings-row">
            <span class="settings-label"><Monitor class="h-4 w-4" /> {i18n.t('settings.zoom')}</span>
            <div class="glass-track flex items-center gap-1 p-0.5">
              <button type="button" class="icon-control" aria-label={i18n.t('settings.zoom_out')}
                disabled={store.zoom <= 0.51} onclick={() => store.zoomOut()}><Minus class="h-3.5 w-3.5" /></button>
              <button type="button" class="icon-control num mono min-w-13" aria-label={i18n.t('settings.zoom_reset')}
                title={i18n.t('settings.zoom_reset')} onclick={() => store.resetZoom()}>{Math.round(store.zoom * 100)}%</button>
              <button type="button" class="icon-control" aria-label={i18n.t('settings.zoom_in')}
                disabled={store.zoom >= 1.99} onclick={() => store.zoomIn()}><Plus class="h-3.5 w-3.5" /></button>
            </div>
          </div>
        {/if}
        <div class="settings-row">
          <span class="settings-label"><Download class="h-4 w-4" /> Lumen v{store.version}</span>
          <button type="button" class="btn-ghost" onclick={() => updater.open()}>
            <RefreshCw size={13} />
            {i18n.t('updates.check')}
          </button>
        </div>
      </div>
    </section>
  {/if}
</dialog>

<UpdateDialog bind:this={updater} />
