<script lang="ts">
  import { Check, Copy, Loader2, RefreshCw, X } from 'lucide-svelte';
  import { i18n } from '../i18n.svelte';
  import GlassSegments from '../liquid-glass/GlassSegments.svelte';
  import GlassSelect from '../liquid-glass/GlassSelect.svelte';
  import GlassSurface from '../liquid-glass/GlassSurface.svelte';
  import { focusPanel, hostDialog, scrim } from '../overlay';
  import { store } from '../store.svelte';
  import type {
    HostTestResult,
    SshConfigCandidate,
    SshConfigDiscovery,
    SshConfigImportResult,
  } from '../types';

  let name = $state('');
  let address = $state('');
  let sshKeyPath = $state('');
  let osFamily = $state<'auto' | 'linux' | 'openwrt'>('auto');

  let testing = $state(false);
  let saving = $state(false);
  let testResult = $state<HostTestResult | null>(null);
  let submitError = $state<string | null>(null);
  let copied = $state(false);

  // SSH Config auto-import state
  let loadingConfig = $state(false);
  let discovery = $state<SshConfigDiscovery | null>(null);
  let selected = $state<Record<string, boolean>>({});
  let importing = $state(false);
  let importResult = $state<SshConfigImportResult | null>(null);

  let mode = $derived(store.addHostTab);
  let hostModes = $derived([
    { value: 'config', label: store.sshAutoSync ? i18n.t('hosts.sync') : i18n.t('hosts.mode_config') },
    { value: 'ssh', label: i18n.t('hosts.mode_ssh') },
    { value: 'agent', label: i18n.t('hosts.mode_agent') },
  ] as const);
  let osOptions = $derived([
    { value: 'auto', label: i18n.t('hosts.os_auto') },
    { value: 'linux', label: i18n.t('hosts.os_linux') },
    { value: 'openwrt', label: i18n.t('hosts.os_openwrt') },
  ] as const);
  let origin = $derived(typeof window !== 'undefined' ? window.location.origin : 'http://HUB:9800');
  let hostSlug = $derived.by(() => {
    const raw = name
      .trim()
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-|-$/g, '');
    return raw || 'remote-node';
  });
  let agentCmd = $derived(`LUMEN_HUB_URL=${origin} LUMEN_HOST_ID=${hostSlug} ./lumen-agent`);

  let selectedAliases = $derived(
    Object.entries(selected)
      .filter(([, on]) => on)
      .map(([alias]) => alias),
  );

  $effect(() => {
    if (store.addHostOpen && store.addHostTab === 'config') {
      loadSshConfig();
    }
  });

  async function loadSshConfig() {
    loadingConfig = true;
    importResult = null;
    try {
      const r = await fetch('/api/v1/hosts/ssh-config');
      if (!r.ok) return;
      const data = (await r.json()) as SshConfigDiscovery;
      discovery = data;
      const nextSel: Record<string, boolean> = {};
      for (const c of data.entries) {
        if (!c.already_added && !c.skip_reason) {
          nextSel[c.alias] = true;
        }
      }
      selected = nextSel;
    } finally {
      loadingConfig = false;
    }
  }

  function selectAllImportable(on: boolean) {
    const next: Record<string, boolean> = {};
    for (const c of discovery?.entries ?? []) {
      if (!c.already_added && !c.skip_reason) {
        next[c.alias] = on;
      }
    }
    selected = next;
  }

  async function runConfigImport() {
    if (selectedAliases.length === 0) return;
    importing = true;
    importResult = null;
    try {
      const r = await fetch('/api/v1/hosts/import-ssh-config', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ aliases: selectedAliases }),
      });
      if (!r.ok) return;
      importResult = (await r.json()) as SshConfigImportResult;
      await Promise.all([store.fetchFleet(), store.fetchHostRecords()]);
      // Refresh discovery state so newly imported hosts show as added
      const fresh = await fetch('/api/v1/hosts/ssh-config');
      if (fresh.ok) {
        discovery = (await fresh.json()) as SshConfigDiscovery;
        const nextSel: Record<string, boolean> = {};
        for (const c of discovery.entries) {
          if (!c.already_added && !c.skip_reason && selected[c.alias]) {
            nextSel[c.alias] = true;
          }
        }
        selected = nextSel;
      }
    } finally {
      importing = false;
    }
  }

  function formatCandidateTarget(c: SshConfigCandidate): string {
    const u = c.user ? `${c.user}@` : '';
    const h = c.hostname ?? c.alias;
    const p = c.port && c.port !== 22 ? `:${c.port}` : '';
    return `${u}${h}${p}`;
  }

  function close() {
    store.addHostOpen = false;
    testResult = null;
    submitError = null;
    importResult = null;
  }

  async function runTest() {
    if (!address.trim()) return;
    testing = true;
    testResult = null;
    submitError = null;
    try {
      const r = await fetch('/api/v1/hosts/test', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          address: address.trim(),
          ssh_key_path: sshKeyPath.trim() || null,
        }),
      });
      const res = (await r.json()) as HostTestResult;
      testResult = res;
      if (res.ok) {
        if (!name.trim() && res.hostname) name = res.hostname;
        if (osFamily === 'auto' && (res.os_family === 'openwrt' || res.os_family === 'linux')) {
          osFamily = res.os_family;
        }
      }
    } catch (e) {
      testResult = {
        ok: false,
        latency_ms: 0,
        os_name: null,
        os_family: null,
        hostname: null,
        has_docker: false,
        has_gpu: false,
        detail: null,
        error: String(e),
      };
    } finally {
      testing = false;
    }
  }

  async function submitManual(e: Event) {
    e.preventDefault();
    submitError = null;
    if (!name.trim()) {
      submitError = i18n.lang === 'zh' ? '请填写主机名称' : 'Display name is required';
      return;
    }
    if (mode === 'ssh' && !address.trim()) {
      submitError = i18n.lang === 'zh' ? '请填写 SSH 地址' : 'SSH address is required';
      return;
    }
    saving = true;
    try {
      const r = await fetch('/api/v1/hosts', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          name: name.trim(),
          mode,
          address: mode === 'ssh' ? address.trim() : null,
          ssh_key_path: mode === 'ssh' && sshKeyPath.trim() ? sshKeyPath.trim() : null,
          os_family:
            mode === 'ssh' ? (osFamily === 'auto' ? testResult?.os_family : osFamily) : null,
        }),
      });
      const j = await r.json();
      if (!r.ok) {
        submitError = j.error || 'Request failed';
        return;
      }
      await Promise.all([store.fetchFleet(), store.fetchHostRecords()]);
      name = '';
      address = '';
      sshKeyPath = '';
      osFamily = 'auto';
      close();
    } catch (err) {
      submitError = String(err);
    } finally {
      saving = false;
    }
  }

  async function copyAgentCmd() {
    try {
      await navigator.clipboard.writeText(agentCmd);
      copied = true;
      setTimeout(() => (copied = false), 1800);
    } catch {}
  }
</script>

{#if store.addHostOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="fixed inset-0 z-50 flex items-center justify-center p-3 sm:p-5"
    onclick={(event) => { if (event.target === event.currentTarget) close(); }}
    onkeydown={(e) => e.key === 'Escape' && close()}
  >
    <div class="glass-scrim pointer-events-none absolute inset-0" aria-hidden="true" transition:scrim></div>
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="add-host-title"
      tabindex="-1"
      class="overlay-panel host-dialog relative flex max-h-full min-w-0 w-full max-w-[540px] flex-col overflow-hidden"
      transition:hostDialog={store.addHostOrigin}
      use:focusPanel
      onclick={(e) => e.stopPropagation()}
    >
      <!-- Header -->
      <GlassSurface />
      <div data-glass-skip class="flex shrink-0 items-center justify-between border-b border-[var(--border)] px-5 py-3.5">
        <h2 id="add-host-title" class="text-[15px] font-semibold text-[var(--ink)]">{i18n.t('hosts.modal_title')}</h2>
        <button
          type="button"
          onclick={close}
          aria-label={i18n.lang === 'zh' ? '关闭' : 'Close'}
          class="inline-flex h-7 w-7 cursor-pointer items-center justify-center rounded-[7px] text-[var(--ink-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--ink)]"
        >
          <X class="h-4 w-4" />
        </button>
      </div>

      <div data-glass-skip class="min-h-0 space-y-4 overflow-y-auto overscroll-contain p-4 sm:p-5">
        <GlassSegments
          label={i18n.lang === 'zh' ? '接入方式' : 'Connection method'}
          value={mode}
          options={hostModes}
          onChange={(next) => {
            store.addHostTab = next;
            submitError = null;
          }}
          fullWidth
          className="w-full !grid grid-cols-3 [&_[role=radio]]:!px-1 [&_[role=radio]]:!whitespace-normal"
        />

        {#if mode === 'config'}
          <!-- SSH Config Auto-Discovery & Batch Import -->
          <div class="space-y-3">
            <div class="flex items-center justify-between gap-2 text-xs text-[var(--ink-muted)]">
              <span class="mono truncate">
                {discovery?.config_path ?? '~/.ssh/config'}
              </span>
              <div class="flex shrink-0 items-center gap-2">
                {#if !store.sshAutoSync && (discovery?.entries.length ?? 0) > 0}
                  <button
                    type="button"
                    onclick={() => selectAllImportable(true)}
                    class="cursor-pointer text-[var(--accent)] hover:underline"
                  >
                    {i18n.t('hosts.config_select_all')}
                  </button>
                  <button
                    type="button"
                    onclick={() => selectAllImportable(false)}
                    class="cursor-pointer text-[var(--ink-muted)] hover:text-[var(--ink)]"
                  >
                    {i18n.t('hosts.config_none')}
                  </button>
                {/if}
                <button
                  type="button"
                  onclick={loadSshConfig}
                  class="inline-flex h-6 w-6 cursor-pointer items-center justify-center rounded hover:bg-[var(--surface-hover)] hover:text-[var(--ink)]"
                  title="Reload"
                >
                  <RefreshCw class="h-3.5 w-3.5" />
                </button>
              </div>
            </div>

            <p class="text-xs leading-relaxed text-[var(--ink-secondary)]">
              {store.sshAutoSync ? i18n.t('hosts.sync_tip') : i18n.t('hosts.config_tip')}
            </p>

            {#if loadingConfig}
              <div class="flex items-center justify-center gap-2 rounded-[10px] border border-[var(--border)] bg-[var(--surface-muted)] py-8 text-xs text-[var(--ink-muted)]">
                <Loader2 class="h-4 w-4 animate-spin" />
                {i18n.t('hosts.config_scanning')}
              </div>
            {:else if !discovery?.config_path}
              <div class="rounded-[10px] border border-[var(--border)] bg-[var(--surface-muted)] px-4 py-8 text-center text-xs text-[var(--ink-muted)]">
                {i18n.t('hosts.config_not_found')}
              </div>
            {:else if discovery.entries.length === 0}
              <div class="rounded-[10px] border border-[var(--border)] bg-[var(--surface-muted)] px-4 py-8 text-center text-xs text-[var(--ink-muted)]">
                {i18n.t('hosts.config_empty')}
              </div>
            {:else}
              <div class="max-h-60 divide-y divide-[var(--border)] overflow-y-auto rounded-[10px] border border-[var(--border)]">
                {#each discovery.entries as c}
                  {@const disabled = store.sshAutoSync || c.already_added || !!c.skip_reason}
                  <label
                    class="flex items-center justify-between gap-3 px-3.5 py-2.5 text-xs transition"
                    class:opacity-55={store.sshAutoSync ? !!c.skip_reason : disabled}
                    class:cursor-pointer={!disabled}
                    class:hover:bg-[var(--surface-muted)]={!disabled}
                  >
                    <div class="flex min-w-0 items-center gap-2.5">
                      {#if !store.sshAutoSync}
                      <input
                        type="checkbox"
                        {disabled}
                        checked={!!selected[c.alias]}
                        onchange={(e) => {
                          selected = {
                            ...selected,
                            [c.alias]: (e.currentTarget as HTMLInputElement).checked,
                          };
                        }}
                        class="h-3.5 w-3.5 accent-[var(--accent)]"
                      />
                      {/if}
                      <div class="min-w-0">
                        <div class="flex items-center gap-1.5">
                          <span class="font-semibold text-[var(--ink)]">{c.alias}</span>
                          {#if c.proxy_jump}
                            <span class="tag tag-neutral mono">jump:{c.proxy_jump}</span>
                          {/if}
                        </div>
                        <div class="mono truncate text-[11px] text-[var(--ink-muted)]">
                          {formatCandidateTarget(c)}
                        </div>
                      </div>
                    </div>
                    <div class="shrink-0">
                      {#if store.sshAutoSync && !c.skip_reason && !c.already_added}
                        <span class="tag tag-neutral">{i18n.t('hosts.sync_pending')}</span>
                      {:else if c.already_added}
                        <span class="tag tag-ok">{i18n.t('hosts.config_added')}</span>
                      {:else if c.skip_reason}
                        <span class="tag tag-neutral">{c.skip_reason}</span>
                      {/if}
                    </div>
                  </label>
                {/each}
              </div>
            {/if}

            {#if importing}
              <div class="flex items-center gap-2 rounded-[10px] border border-[var(--border)] bg-[var(--surface-muted)] px-3.5 py-2.5 text-xs text-[var(--ink-secondary)]">
                <Loader2 class="h-3.5 w-3.5 animate-spin text-[var(--accent)]" />
                {i18n.t('hosts.config_importing')}
              </div>
            {/if}

            {#if importResult}
              <div class="rounded-[10px] border border-[var(--border)] bg-[var(--surface-muted)] p-3 text-xs">
                <div class="mb-2 flex items-center gap-2 font-medium">
                  <span class="tag tag-ok num">
                    {i18n.t('hosts.config_imported')} {importResult.imported}
                  </span>
                  <span class="tag tag-neutral num">
                    {i18n.t('hosts.config_skipped')} {importResult.skipped}
                  </span>
                </div>
                <div class="max-h-32 space-y-1 overflow-y-auto">
                  {#each importResult.items as it}
                    <div class="flex items-center justify-between gap-2 text-[11.5px]">
                      <span class="font-medium text-[var(--ink)]">{it.alias}</span>
                      {#if it.status === 'imported'}
                        <span class="truncate text-[var(--ok)]">{it.detail ?? 'OK'}</span>
                      {:else}
                        <span class="truncate text-[var(--ink-muted)]">{it.reason}</span>
                      {/if}
                    </div>
                  {/each}
                </div>
              </div>
            {/if}

            <div class="flex items-center justify-end gap-2 border-t border-[var(--border)] pt-3.5">
              <button type="button" onclick={close} class="btn-ghost">
                {i18n.t('common.cancel')}
              </button>
              {#if !store.sshAutoSync}
              <button
                type="button"
                disabled={importing || selectedAliases.length === 0}
                onclick={runConfigImport}
                class="btn-primary"
              >
                {#if importing}
                  <Loader2 class="h-3.5 w-3.5 animate-spin" />
                {/if}
                {i18n.t('hosts.config_submit')} ({selectedAliases.length})
              </button>
              {/if}
            </div>
          </div>
        {:else}
          <!-- Manual SSH or Agent Form -->
          <form onsubmit={submitManual} class="space-y-4">
            <div>
              <label for="host-name" class="mb-1 block text-xs font-medium text-[var(--ink-secondary)]">
                {i18n.t('hosts.name_label')}
              </label>
              <input
                id="host-name"
                bind:value={name}
                placeholder={i18n.t('hosts.name_ph')}
                class="field"
              />
            </div>

            {#if mode === 'ssh'}
              <div>
                <label for="host-addr" class="mb-1 block text-xs font-medium text-[var(--ink-secondary)]">
                  {i18n.t('hosts.addr_label')}
                </label>
                <input
                  id="host-addr"
                  bind:value={address}
                  placeholder={i18n.t('hosts.addr_ph')}
                  class="field mono"
                />
              </div>

              <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
                <div>
                  <GlassSelect label={i18n.t('hosts.os_label')} options={osOptions} value={osFamily}
                    onChange={(next) => (osFamily = next)} />
                </div>
                <div>
                  <label for="host-key" class="mb-1 block text-xs font-medium text-[var(--ink-secondary)]">
                    {i18n.t('hosts.key_label')}
                  </label>
                  <input
                    id="host-key"
                    bind:value={sshKeyPath}
                    placeholder={i18n.t('hosts.key_ph')}
                    class="field mono min-h-10"
                  />
                </div>
              </div>

              {#if testResult}
                <div
                  class="rounded-[10px] border px-3.5 py-2.5 text-xs"
                  style="border-color:{testResult.ok
                    ? 'var(--ok-soft)'
                    : 'var(--crit-soft)'};background:{testResult.ok
                    ? 'var(--ok-soft)'
                    : 'var(--crit-soft)'};color:{testResult.ok ? 'var(--ok)' : 'var(--crit)'}"
                >
                  {#if testResult.ok}
                    <div class="flex items-center justify-between font-medium">
                      <span>{i18n.t('hosts.test_ok')} · {testResult.detail}</span>
                      <span class="num mono">{testResult.latency_ms} ms</span>
                    </div>
                    <div class="mt-1 flex gap-2 text-[11px] opacity-90">
                      <span>Docker: {testResult.has_docker ? 'Yes' : 'No'}</span>
                      <span>· GPU: {testResult.has_gpu ? 'Yes' : 'No'}</span>
                    </div>
                  {:else}
                    <div class="font-medium">{i18n.t('hosts.test_fail')}</div>
                    <div class="mono mt-0.5 break-all text-[11px] opacity-90">{testResult.error}</div>
                  {/if}
                </div>
              {/if}
            {:else}
              <div class="rounded-[10px] border border-[var(--border)] bg-[var(--surface-muted)] p-3.5">
                <p class="mb-2 text-xs text-[var(--ink-secondary)]">{i18n.t('hosts.agent_tip')}</p>
                <div class="flex items-start justify-between gap-2 rounded-[8px] border border-[var(--border)] bg-[var(--surface)] p-2.5">
                  <code class="mono break-all text-[11.5px] text-[var(--ink)]">{agentCmd}</code>
                  <button
                    type="button"
                    onclick={copyAgentCmd}
                    class="inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-[6px] px-2 py-1 text-[11.5px] text-[var(--accent)] hover:bg-[var(--accent-soft)]"
                  >
                    {#if copied}
                      <Check class="h-3.5 w-3.5" /> {i18n.t('common.copied')}
                    {:else}
                      <Copy class="h-3.5 w-3.5" /> {i18n.t('common.copy')}
                    {/if}
                  </button>
                </div>
              </div>
            {/if}

            {#if submitError}
              <div class="rounded-[8px] bg-[var(--crit-soft)] px-3 py-2 text-xs text-[var(--crit)]">
                {submitError}
              </div>
            {/if}

            <div class="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--border)] pt-3.5">
              <div>
                {#if mode === 'ssh'}
                  <button
                    type="button"
                    onclick={runTest}
                    disabled={testing || !address.trim()}
                    class="btn-ghost"
                  >
                    {#if testing}
                      <Loader2 class="h-3.5 w-3.5 animate-spin" />
                      {i18n.t('hosts.testing')}
                    {:else}
                      {i18n.t('hosts.test')}
                    {/if}
                  </button>
                {/if}
              </div>
              <div class="flex items-center gap-2">
                <button type="button" onclick={close} class="btn-ghost">
                  {i18n.t('common.cancel')}
                </button>
                <button type="submit" disabled={saving} class="btn-primary">
                  {mode === 'ssh' ? i18n.t('hosts.submit_ssh') : i18n.t('hosts.submit_agent')}
                </button>
              </div>
            </div>
          </form>
        {/if}
      </div>
    </div>
  </div>
{/if}
