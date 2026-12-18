<script lang="ts">
  import { isTauri } from '@tauri-apps/api/core';
  import { check } from '@tauri-apps/plugin-updater';
  import { ArrowRight, CheckCircle2, Download, RefreshCw, X } from 'lucide-svelte';
  import { i18n, type I18nKey } from '../i18n.svelte';
  import { store } from '../store.svelte';

  type Release = {
    version: string;
    available: boolean;
    release_url: string;
    notes: string;
  };

  const desktop = isTauri() && '__LUMEN_CAPTION__' in window;
  let dialog: HTMLDialogElement;
  let release = $state<Release | null>(null);
  let error = $state<I18nKey | null>(null);
  let checking = $state(false);
  let installing = $state(false);
  let verifying = $state(false);
  let percent = $state<number | undefined>();

  export function open() {
    if (!dialog.open) dialog.showModal();
    if (!checking && !installing) void checkUpdates();
  }

  async function checkUpdates() {
    checking = true;
    error = null;
    release = null;
    try {
      const response = await fetch('/api/v1/updates/latest', {
        cache: 'no-store',
        signal: AbortSignal.timeout(15_000),
      });
      if (response.ok) {
        release = await response.json();
      } else {
        error = response.status === 404 ? 'updates.none'
          : response.status === 429 ? 'updates.limited' : 'updates.failed';
      }
    } catch {
      error = 'updates.failed';
    } finally {
      checking = false;
    }
  }

  async function install() {
    if (!desktop || !release?.available || installing) return;
    installing = true;
    verifying = false;
    percent = undefined;
    error = null;
    try {
      const update = await check({ timeout: 15_000 });
      try {
        // Never install a different version than the one the user confirmed.
        if (!update || update.version !== release.version) {
          error = 'updates.changed';
          return;
        }
        let total = 0;
        let received = 0;
        await update.downloadAndInstall((event) => {
          if (event.event === 'Started') total = event.data.contentLength ?? 0;
          if (event.event === 'Progress') {
            received += event.data.chunkLength;
            if (total) percent = Math.min(100, Math.floor(received * 100 / total));
          }
          if (event.event === 'Finished') verifying = true;
        }, { timeout: 180_000, restartAfterInstall: true });
      } finally {
        await update?.close().catch(() => {});
      }
    } catch {
      error = 'updates.install_failed';
    } finally {
      installing = false;
    }
  }
</script>

<dialog bind:this={dialog} class="settings-dialog update-dialog" aria-labelledby="update-heading"
  oncancel={(event) => { if (installing) event.preventDefault(); }}>
  <header class="flex items-center justify-between gap-3">
    <h2 id="update-heading" class="flex items-center gap-2 text-lg font-semibold">
      {#if checking}
        <RefreshCw size={18} class="motion-safe:animate-spin" /> {i18n.t('updates.checking')}
      {:else if release?.available}
        <Download size={19} /> {i18n.t('updates.available')}
      {:else if release}
        <CheckCircle2 class="text-[var(--ok)]" size={19} /> {i18n.t('updates.current')}
      {:else}
        {i18n.t('updates.check')}
      {/if}
    </h2>
    <button type="button" class="icon-control" aria-label={i18n.t('common.close')}
      disabled={installing} onclick={() => dialog.close()}><X size={16} /></button>
  </header>

  {#if release}
    <p class="num flex items-center gap-2 text-sm text-[var(--ink-muted)]">
      Lumen v{store.version}
      {#if release.available}
        <ArrowRight size={15} /> <strong class="text-[var(--nav-active)]">v{release.version}</strong>
      {/if}
    </p>
    <section>
      <h3 class="mb-2 font-semibold">{i18n.t('updates.notes')} · v{release.version}</h3>
      <div class="notes overflow-auto">{release.notes.trim() || i18n.t('updates.empty')}</div>
    </section>
    {#if release.available && desktop}
      <p class="text-xs text-[var(--ink-muted)]">{i18n.t('updates.restart')}</p>
    {/if}
  {/if}
  {#if error}
    <p role="alert" class="text-[var(--ink-secondary)]">{i18n.t(error)}</p>
  {/if}
  {#if installing}
    <div role="status" class="text-sm">
      {i18n.t(verifying ? 'updates.installing' : 'updates.downloading')}
      {#if !verifying && percent != null}{percent}%{/if}
      <progress value={percent} max="100" class="mt-2 block h-1.5 w-full accent-[var(--accent)]"></progress>
    </div>
  {:else if !checking}
    <footer class="flex flex-wrap justify-end gap-2">
      <button type="button" class="btn-ghost" onclick={() => dialog.close()}>
        {i18n.t(release?.available ? 'updates.later' : 'common.close')}
      </button>
      {#if error}
        <button type="button" class="btn-primary" onclick={checkUpdates}>{i18n.t('updates.retry')}</button>
      {:else if release?.available}
        {#if desktop}
          <button type="button" class="btn-primary" onclick={install}>{i18n.t('updates.install')}</button>
        {:else}
          <a class="btn-primary" href={release.release_url} target="_blank" rel="noopener noreferrer">
            {i18n.t('updates.release')}
          </a>
        {/if}
      {/if}
    </footer>
  {/if}
</dialog>

<style>
  .update-dialog[open] {
    display: grid;
    gap: 14px;
    padding: 20px;
    background: var(--surface);
    border: 1px solid var(--border);
  }
  .notes {
    max-height: min(40dvh, 320px);
    padding: 14px;
    background: var(--surface-muted);
    border-radius: 12px;
    color: var(--ink-secondary);
    line-height: 1.65;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>
