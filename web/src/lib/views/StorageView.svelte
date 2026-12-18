<script lang="ts">
  import { ArrowUp, File, Folder, FolderSearch, HardDrive, Loader2, RefreshCw, X } from 'lucide-svelte';
  import { tick } from 'svelte';
  import { fmtBytes, fmtRelativeTime, sevColor } from '../format';
  import { i18n } from '../i18n.svelte';
  import GlassSegments from '../liquid-glass/GlassSegments.svelte';
  import { store } from '../store.svelte';
  import type { DiskScanResult, MountUsage } from '../types';

  let snap = $derived(store.snapshot);

  let storageView = $state<'readable' | 'raw'>(
    (typeof localStorage !== 'undefined' &&
      (localStorage.getItem('lumen_storage_view') as 'readable' | 'raw')) ||
      'readable',
  );
  let viewOptions = $derived([
    { value: 'readable', label: i18n.lang === 'zh' ? '物理盘' : 'By disk' },
    { value: 'raw', label: i18n.lang === 'zh' ? '挂载点' : 'Mounts' },
  ] as const);
  function setStorageView(mode: 'readable' | 'raw') {
    storageView = mode;
    try {
      localStorage.setItem('lumen_storage_view', mode);
    } catch {}
  }

  let scanPath = $state<string | null>(null);
  let scanLoading = $state(false);
  let scanElapsed = $state('');
  let scanError = $state<string | null>(null);
  let scanData = $state<DiskScanResult | null>(null);

  let explorer = $state<HTMLElement>();
  let request: EventSource | undefined;

  function stopScan() {
    request?.close();
    request = undefined;
    scanLoading = false;
    scanElapsed = '';
  }

  function closeScan() {
    stopScan();
    scanPath = null;
    scanData = null;
    scanError = null;
  }

  function runDiskScan(path: string, refresh = false) {
    closeScan();
    scanPath = path;
    scanLoading = true;
    const startedAt = performance.now();
    const source = new EventSource(
      `/api/v1/hosts/${encodeURIComponent(store.hostId)}/disk-scan?path=${encodeURIComponent(path)}&refresh=${refresh}&stream=true`,
    );
    request = source;
    void tick().then(() => {
      if (request === source) explorer?.scrollIntoView({ block: 'nearest' });
    });
    source.addEventListener('scanning', () => {
      if (request !== source) return;
      const seconds = Math.floor((performance.now() - startedAt) / 1000);
      scanElapsed = `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`;
    });
    source.onmessage = (event) => {
      if (request !== source) return;
      stopScan();
      try {
        const data = JSON.parse(event.data);
        if (!Array.isArray(data?.entries)) {
          throw new Error(data?.error || (i18n.lang === 'zh' ? '无法读取目录占用' : 'Unable to read disk usage'));
        }
        scanData = data;
      } catch (e) {
        scanError = e instanceof Error ? e.message : String(e);
      }
    };
    source.onerror = () => {
      if (request !== source) return;
      // EventSource would otherwise reconnect and start the whole scan again.
      stopScan();
      scanError = i18n.lang === 'zh' ? '扫描连接中断，请重新扫描。' : 'Connection lost. Please rescan.';
    };
  }

  function parentDir(path: string): string | null {
    if (!path || path === '/') return null;
    if (/^[A-Za-z]:\\?$/.test(path)) return null;
    const sep = path.includes('\\') ? '\\' : '/';
    const trimmed = path.replace(/[\\/]+$/, '');
    const idx = trimmed.lastIndexOf(sep);
    if (idx <= 0) return sep;
    return trimmed.slice(0, idx) + (trimmed.slice(0, idx).endsWith(':') ? '\\' : '');
  }

  $effect(() => {
    // Cancel the previous host's scan on switch or when leaving the view.
    void store.hostId;
    return closeScan;
  });

  let realMounts = $derived((snap?.disks ?? []).filter((d) => !d.is_virtual));
  let totalCap = $derived(realMounts.reduce((s, d) => s + d.total_bytes, 0));
  let totalUsed = $derived(realMounts.reduce((s, d) => s + d.used_bytes, 0));
  let canScan = $derived(store.currentHostSummary?.mode !== 'agent');
</script>

{#snippet volume(m: MountUsage, diskName?: string)}
  <div class="volume">
    <div class="min-w-0">
      <div class="flex items-center gap-2">
        <span class="mono truncate font-semibold" title={m.mount}>{m.mount}</span>
        {#if m.is_virtual}
          <span class="tag tag-neutral">{i18n.lang === 'zh' ? '虚拟' : 'Virtual'}</span>
        {/if}
      </div>
      <div class="mono truncate text-[12px] text-[var(--ink-muted)]" title={m.device}>
        {m.fs_type}{#if m.device && m.device !== diskName} · {m.device}{/if}
      </div>
    </div>
    <div class="volume-usage num">
      <div class="mb-1.5 flex flex-wrap items-baseline justify-between gap-x-2 text-[12px]">
        <span class="text-[var(--ink-muted)]">
          <strong class="font-semibold text-[var(--ink)]">{fmtBytes(m.used_bytes)}</strong> / {fmtBytes(m.total_bytes)}
        </span>
        <span class="font-semibold">{m.used_pct.toFixed(0)}%</span>
      </div>
      <div class="meter">
        <div style:width={Math.min(100, m.used_pct) + '%'}
          style:background={m.used_pct >= 72 ? sevColor(m.used_pct) : 'var(--accent)'}></div>
      </div>
    </div>
    {#if canScan}
      <button type="button" class="btn-ghost" onclick={() => runDiskScan(m.mount)}
        disabled={scanLoading && scanPath === m.mount}>
        <FolderSearch size={14} />
        {i18n.lang === 'zh' ? '扫描占用' : 'Analyze'}
      </button>
    {/if}
  </div>
{/snippet}

<div class="view-stack">
  <section class="card overflow-hidden">
    <div class="card-header">
      <div class="flex flex-wrap items-center gap-x-2 gap-y-1">
        <h2>{i18n.t('system.mounts')}</h2>
        {#if snap}
          <span class="tag tag-neutral num">
            {storageView === 'raw'
              ? `${snap.disks.length} ${i18n.lang === 'zh' ? '个挂载点' : 'mounts'}`
              : `${snap.physical_disks.length} ${i18n.lang === 'zh' ? '块物理盘' : 'disks'}`}
          </span>
        {/if}
        {#if totalCap > 0}
          <span class="num text-[12px] text-[var(--ink-muted)]">
            {i18n.t('common.free')} <strong class="font-semibold text-[var(--ink)]">{fmtBytes(totalCap - totalUsed)}</strong>
            {#if realMounts.length > 1}
              · {i18n.t('common.total')} {fmtBytes(totalCap)}
              · {i18n.lang === 'zh' ? '已用' : 'Used'} {fmtBytes(totalUsed)} ({((totalUsed / totalCap) * 100).toFixed(0)}%)
            {/if}
          </span>
        {/if}
      </div>
      <GlassSegments label={i18n.lang === 'zh' ? '存储视图' : 'Storage view'}
        options={viewOptions} value={storageView} onChange={setStorageView} size="sm" />
    </div>

    {#if !snap}
      <div class="storage-message">{i18n.t('common.collecting')}</div>
    {:else if storageView === 'readable' && snap.physical_disks.length}
      <div class="divide-y divide-[var(--border)]">
        {#each snap.physical_disks as disk}
          {@const media = disk.rotational == null ? '' : disk.rotational ? 'HDD' : 'SSD'}
          {@const transport = disk.transport?.toLowerCase() === 'nvme' ? 'NVMe' : disk.transport?.toUpperCase()}
          {@const mediaLabel = [transport !== media && transport, media].filter(Boolean).join(' ')}
          <section class="disk">
            <div class="disk-heading">
              <HardDrive size={21} strokeWidth={1.7} class="shrink-0 text-[var(--accent)]" />
              <div class="min-w-0">
                <div class="flex flex-wrap items-center gap-2">
                  <h3 class="wrap-anywhere text-[15px] font-semibold">{disk.model || disk.name}</h3>
                  {#if mediaLabel && mediaLabel.toLowerCase() !== disk.model?.toLowerCase()}
                    <span class="tag tag-neutral">{mediaLabel}</span>
                  {/if}
                </div>
                <div class="mt-0.5 flex flex-wrap gap-x-2 wrap-anywhere text-[12px] text-[var(--ink-muted)]">
                  {#if disk.model && disk.model !== disk.name}<span class="mono">{disk.name}</span>{/if}
                  {#if disk.serial}<span class="mono">SN {disk.serial}</span>{/if}
                </div>
              </div>
              <div class="num ml-auto text-right">
                <div class="text-[16px] font-semibold tracking-tight">{fmtBytes(disk.size_bytes)}</div>
                {#if disk.temp_c != null}
                  <div class="text-[12px] text-[var(--ink-muted)]">{disk.temp_c.toFixed(0)} °C</div>
                {/if}
              </div>
            </div>
            {#each disk.mounts as m}
              {@render volume(m, disk.name)}
            {:else}
              <p class="pt-3 text-[12px] text-[var(--ink-muted)]">
                {i18n.lang === 'zh' ? '未直接挂载，可能属于 RAID 或 LVM。' : 'No direct mount. This disk may belong to a RAID or LVM group.'}
              </p>
            {/each}
          </section>
        {/each}
      </div>
    {:else}
      <div class="volumes divide-y divide-[var(--border)]">
        {#each storageView === 'raw' ? snap.disks : realMounts as m}
          {@render volume(m)}
        {:else}
          <div class="storage-message">
            <HardDrive size={24} strokeWidth={1.5} />
            {#if storageView === 'readable' && snap.disks.length}
              {i18n.lang === 'zh' ? '未检测到物理盘，可切换到挂载点查看虚拟卷。' : 'No physical disks detected. Choose Mounts to view virtual volumes.'}
            {:else}
              {i18n.lang === 'zh' ? '该主机暂无磁盘数据' : 'No disk data for this host'}
            {/if}
          </div>
        {/each}
      </div>
    {/if}
    {#if !canScan}
      <p class="border-t border-[var(--border)] px-[var(--panel-inset)] py-3 text-[12px] text-[var(--ink-muted)]">
        {i18n.lang === 'zh' ? '仅本机和 SSH 主机支持扫描目录占用。' : 'Directory scans are available on local and SSH hosts.'}
      </p>
    {/if}
  </section>

  {#if scanPath}
    {@const up = parentDir(scanPath)}
    <section class="card overflow-hidden" bind:this={explorer}>
      <div class="card-header">
        <div class="min-w-0">
          <h2 class="mono wrap-anywhere">{scanPath}</h2>
          {#if scanData}
            <div class="num mt-1 text-[12px] text-[var(--ink-muted)]">
              {fmtBytes(scanData.total_bytes)} ·
              {scanData.cached ? (i18n.lang === 'zh' ? '已缓存' : 'Cached') : (i18n.lang === 'zh' ? '已扫描' : 'Scanned')}
              {fmtRelativeTime(Math.floor(scanData.scanned_at_ms / 1000))}{i18n.lang === 'zh' ? ' 前' : ' ago'}
            </div>
          {/if}
        </div>
        <div class="flex flex-wrap items-center gap-1.5">
          {#if up}
            <button type="button" onclick={() => runDiskScan(up)} class="btn-ghost">
              <ArrowUp size={14} /> {i18n.lang === 'zh' ? '上一级' : 'Up'}
            </button>
          {/if}
          <button type="button" disabled={scanLoading} class="btn-ghost"
            onclick={() => scanPath && runDiskScan(scanPath, true)}>
            <RefreshCw size={14} /> {i18n.lang === 'zh' ? '重新扫描' : 'Rescan'}
          </button>
          <button type="button" onclick={closeScan} class="icon-control" aria-label={i18n.t('common.close')}>
            <X size={16} />
          </button>
        </div>
      </div>
      {#if scanLoading}
        <div class="storage-message" role="status">
          <Loader2 class="animate-spin text-[var(--accent)]" size={20} />
          <span>
            {i18n.lang === 'zh' ? '正在扫描目录占用…' : 'Scanning directory usage…'}
            {#if scanElapsed}<span class="num">{scanElapsed}</span>{/if}
          </span>
        </div>
      {:else if scanError}
        <p class="wrap-anywhere p-[var(--panel-inset)] text-[13px] text-[var(--crit)]" role="alert">{scanError}</p>
      {:else if scanData}
        <div class="divide-y divide-[var(--border)]">
          {#each scanData.entries as item}
            <div class="entry">
              {#if item.is_dir}
                <button type="button" onclick={() => runDiskScan(item.path)} title={item.name}
                  class="flex min-w-0 cursor-pointer items-center gap-2 font-medium text-[var(--accent)] hover:underline">
                  <Folder size={15} class="shrink-0" />
                  <span class="truncate">{item.name}</span>
                </button>
              {:else}
                <span class="flex min-w-0 items-center gap-2 text-[var(--ink-secondary)]" title={item.name}>
                  <File size={15} class="shrink-0" />
                  <span class="truncate">{item.name}</span>
                </span>
              {/if}
              <div class="meter">
                <div style:width={Math.min(100, item.pct_of_parent) + '%'}></div>
              </div>
              <div class="num text-right text-[12px]">
                <span class="font-semibold">{fmtBytes(item.size_bytes)}</span>
                <span class="ml-1.5 inline-block w-12 text-[var(--ink-muted)]">{item.pct_of_parent.toFixed(1)}%</span>
              </div>
            </div>
          {:else}
            <p class="storage-message">{i18n.lang === 'zh' ? '目录为空' : 'Empty directory'}</p>
          {/each}
        </div>
      {/if}
    </section>
  {/if}
</div>

<style>
  .disk {
    padding: var(--panel-inset);
  }

  .disk-heading {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    gap: 12px;
    align-items: center;
  }

  .volume, .entry {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(14rem, 1.4fr) auto;
    gap: 8px clamp(14px, 2vw, 32px);
    align-items: center;
    font-size: 13px;
  }

  .volume {
    padding-block: 14px;
  }

  .disk .volume:last-child {
    padding-bottom: 0;
  }

  @container workspace (width > 36rem) {
    .disk .volume {
      padding-left: 33px;
      grid-template-columns: minmax(0, 1fr) minmax(14rem, 2.5fr) auto;
    }
  }

  .volumes {
    padding-inline: var(--panel-inset);
  }

  .entry {
    padding: 11px var(--panel-inset);
  }

  .meter {
    overflow: hidden;
    height: 6px;
    background: var(--surface-hover);
    border-radius: 10px;
  }

  .meter > div {
    height: 100%;
    border-radius: inherit;
    background: var(--accent);
  }

  .storage-message {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    padding: 44px var(--panel-inset);
    font-size: 13px;
    text-align: center;
    color: var(--ink-muted);
  }

  @container workspace (max-width: 36rem) {
    .volume, .entry {
      grid-template-columns: minmax(0, 1fr) auto;
    }

    .volume-usage, .entry .meter {
      grid-column: 1 / -1;
      grid-row: 2;
    }

    .disk-heading {
      gap: 8px;
    }
  }
</style>
