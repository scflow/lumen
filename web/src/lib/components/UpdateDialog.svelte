<script lang="ts">
  import { isTauri } from '@tauri-apps/api/core';
  import { check } from '@tauri-apps/plugin-updater';
  import { ArrowRight, CheckCircle2, Download, RefreshCw } from 'lucide-svelte';
  import { onDestroy } from 'svelte';
  import { i18n, type I18nKey } from '../i18n.svelte';
  import GlassButton from '../liquid-glass/GlassButton.svelte';
  import Modal from '../monitor/Modal.svelte';
  import { store } from '../store.svelte';
  import ReleaseNotes from './ReleaseNotes.svelte';

  type Release = {
    version: string;
    available: boolean;
    release_url: string;
    notes: string;
  };

  const desktop = isTauri() && '__LUMEN_CAPTION__' in window;
  let controller: AbortController | undefined;
  let release = $state<Release | null>(null);
  let error = $state<I18nKey | null>(null);
  let checking = $state(false);
  let installing = $state(false);
  let verifying = $state(false);
  let percent = $state<number | undefined>();
  const title = $derived.by(() => {
    if (checking) return i18n.t('updates.checking');
    if (installing) return i18n.t(verifying ? 'updates.installing' : 'updates.downloading');
    if (error) return i18n.t(release ? 'updates.incomplete' : 'updates.check');
    return i18n.t(release?.available ? 'updates.available' : 'updates.current');
  });

  onDestroy(() => controller?.abort());

  function close() {
    controller?.abort();
    release = null;
    error = null;
  }

  async function checkUpdates() {
    if (checking || installing) return;
    checking = true;
    controller = new AbortController();
    try {
      const response = await fetch('/api/v1/updates/latest', {
        cache: 'no-store',
        signal: AbortSignal.any([controller.signal, AbortSignal.timeout(15_000)]),
      });
      if (response.ok) {
        release = await response.json();
        error = null;
      } else {
        release = null;
        error = response.status === 404 ? 'updates.none'
          : response.status === 429 ? 'updates.limited' : 'updates.failed';
      }
    } catch {
      release = null;
      if (!controller.signal.aborted) error = 'updates.failed';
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

<GlassButton label={i18n.t(checking ? 'updates.checking' : 'updates.check')}
  disabled={checking || installing} onclick={checkUpdates} />

{#if release || error}
  <Modal {title} {close} busy={installing}>
    {#if error}<p class="monitor-error" role="alert">{i18n.t(error)}</p>{/if}
    {#if release}
      <div class="monitor-body">
        <p class="num flex flex-wrap items-center gap-2 text-[var(--ink-muted)]">
          {#if checking || installing}
            <RefreshCw size={16} class="motion-safe:animate-spin" />
          {:else if release.available}
            <Download size={16} class="text-[var(--accent)]" />
          {:else}
            <CheckCircle2 size={16} class="text-[var(--ok)]" />
          {/if}
          Lumen v{store.version}
          {#if release.available}
            <ArrowRight size={14} /> <strong class="text-[var(--nav-active)]">v{release.version}</strong>
          {/if}
        </p>
        <ReleaseNotes notes={release.notes} />
        {#if release.available && desktop && !error}
          <p class="monitor-note">{i18n.t('updates.restart')}</p>
        {/if}
      </div>
    {/if}
    <footer>
      {#if installing}
        <div role="status" class="flex w-full items-center gap-3">
          <progress value={verifying ? undefined : percent} max="100" aria-label={title}
            class="h-1.5 min-w-0 flex-1 accent-[var(--accent)]"></progress>
          {#if !verifying && percent != null}<span class="num">{percent}%</span>{/if}
        </div>
      {:else}
        <GlassButton label={i18n.t(release?.available && !error ? 'updates.later' : 'updates.back')} onclick={close} />
        {#if error}
          <GlassButton tone="accent" label={i18n.t('updates.retry')} disabled={checking} onclick={checkUpdates} />
        {:else if release?.available}
          {#if desktop}
            <GlassButton tone="accent" label={i18n.t('updates.install')} onclick={install} />
          {:else}
            <a class="btn-primary" href={release.release_url} target="_blank" rel="noopener noreferrer">
              {i18n.t('updates.release')}
            </a>
          {/if}
        {/if}
      {/if}
    </footer>
  </Modal>
{/if}
