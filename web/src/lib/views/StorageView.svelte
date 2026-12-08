<script lang="ts">
  import { Folder, FolderSearch, HardDrive, Loader2, RefreshCw, X } from 'lucide-svelte';
  import { fmtBytes, fmtRelativeTime, sevColor } from '../format';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';
  import type { DiskScanResult } from '../types';

  let snap = $derived(store.snapshot);

  let storageView = $state<'readable' | 'raw'>(
    (typeof localStorage !== 'undefined' &&
      (localStorage.getItem('lumen_storage_view') as 'readable' | 'raw')) ||
      'readable',
  );
  function setStorageView(mode: 'readable' | 'raw') {
    storageView = mode;
    try {
      localStorage.setItem('lumen_storage_view', mode);
    } catch {}
  }

  let scanPath = $state<string | null>(null);
  let scanLoading = $state(false);
  let scanError = $state<string | null>(null);
  let scanData = $state<DiskScanResult | null>(null);

  async function runDiskScan(path: string, refresh = false) {
    scanPath = path;
    scanLoading = true;
    scanError = null;
    try {
      const r = await fetch(
        `/api/v1/hosts/${encodeURIComponent(store.hostId)}/disk-scan?path=${encodeURIComponent(path)}&refresh=${refresh ? 'true' : 'false'}`,
      );
      const rawText = await r.text();
      let j: (DiskScanResult & { error?: string }) | null = null;
      try {
        j = rawText ? (JSON.parse(rawText) as DiskScanResult & { error?: string }) : null;
      } catch {
        j = null;
      }
      if (!r.ok || !j) {
        scanError = j?.error || rawText || `Scan failed (HTTP ${r.status})`;
        scanData = null;
      } else {
        scanData = j;
      }
    } catch (e) {
      scanError = String(e);
    } finally {
      scanLoading = false;
    }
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
    const _h = store.hostId;
    void _h;
    scanPath = null;
    scanData = null;
    scanError = null;
  });

  let realMounts = $derived((snap?.disks ?? []).filter((d) => !d.is_virtual));
  let totalCap = $derived(realMounts.reduce((s, d) => s + d.total_bytes, 0));
  let totalUsed = $derived(realMounts.reduce((s, d) => s + d.used_bytes, 0));
</script>

<div class="space-y-4">
  <section class="card overflow-hidden">
    <div class="flex flex-wrap items-center justify-between gap-3 border-b border-[var(--border)] px-5 py-3">
      <div class="flex flex-wrap items-center gap-2.5">
        <h3 class="text-[13.5px] font-semibold">
          {i18n.lang === 'zh' ? '物理硬盘与存储卷' : 'Physical Disks & Volumes'}
        </h3>
        {#if snap}
          <span class="tag tag-neutral num">
            {storageView === 'readable'
              ? `${snap.physical_disks.length} ${i18n.lang === 'zh' ? '块物理盘' : 'disks'}`
              : `${snap.disks.length} ${i18n.lang === 'zh' ? '个挂载' : 'mounts'}`}
          </span>
          {#if totalCap > 0}
            <span class="num text-xs text-[var(--ink-muted)]">
              {fmtBytes(totalUsed)} / {fmtBytes(totalCap)} ({((totalUsed / totalCap) * 100).toFixed(0)}%)
            </span>
          {/if}
        {/if}
      </div>

      <div class="seg-track">
        <button
          type="button"
          class="seg-btn"
          data-active={storageView === 'readable'}
          onclick={() => setStorageView('readable')}
        >
          {i18n.lang === 'zh' ? '可读视图（按物理盘）' : 'Readable (By Disk)'}
        </button>
        <button
          type="button"
          class="seg-btn"
          data-active={storageView === 'raw'}
          onclick={() => setStorageView('raw')}
        >
          {i18n.lang === 'zh' ? '原始挂载视图' : 'Raw Mounts'}
        </button>
      </div>
    </div>

    {#if snap}
      {#if storageView === 'readable'}
        {#if snap.physical_disks.length === 0}
          <div class="divide-y divide-[var(--border)]">
            {#each realMounts as m}
              <div class="grid grid-cols-1 items-center gap-3 px-5 py-3 sm:grid-cols-12">
                <div class="sm:col-span-4">
                  <span class="mono text-xs font-semibold">{m.mount}</span>
                  <span class="mono ml-2 text-[11px] text-[var(--ink-muted)]">{m.fs_type}</span>
                </div>
                <div class="sm:col-span-4">
                  <div class="h-[5px] overflow-hidden rounded-full bg-[var(--surface-hover)]">
                    <div
                      class="h-full rounded-full"
                      style="width:{Math.min(100, m.used_pct)}%;background:{sevColor(m.used_pct)}"
                    ></div>
                  </div>
                </div>
                <div class="num flex items-center justify-end gap-3 text-xs sm:col-span-4">
                  <span class="text-[var(--ink-secondary)]">
                    {fmtBytes(m.used_bytes)} / {fmtBytes(m.total_bytes)}
                    <strong class="ml-1 text-[var(--ink)]">{m.used_pct.toFixed(0)}%</strong>
                  </span>
                  <button
                    type="button"
                    onclick={() => runDiskScan(m.mount)}
                    class="btn-ghost !px-2 !py-1 !text-[11px]"
                  >
                    <FolderSearch class="h-3 w-3" /> {i18n.lang === 'zh' ? '扫描占用' : 'Analyze'}
                  </button>
                </div>
              </div>
            {/each}
          </div>
        {:else}
          <div class="divide-y divide-[var(--border)]">
            {#each snap.physical_disks as disk}
              <div class="px-5 py-4">
                <div class="mb-2.5 flex flex-wrap items-center justify-between gap-2">
                  <div class="flex flex-wrap items-center gap-2">
                    <HardDrive class="h-3.5 w-3.5 text-[var(--ink-muted)]" />
                    <span class="mono text-[13px] font-semibold text-[var(--ink)]">{disk.name}</span>
                    {#if disk.model}
                      <span class="text-xs text-[var(--ink-secondary)]">{disk.model}</span>
                    {/if}
                    {#if disk.transport}
                      <span class="tag tag-neutral mono uppercase">{disk.transport}</span>
                    {/if}
                    {#if disk.rotational === false}
                      <span class="tag tag-neutral">SSD</span>
                    {:else if disk.rotational === true}
                      <span class="tag tag-neutral">HDD</span>
                    {/if}
                    {#if disk.serial}
                      <span class="mono text-[11px] text-[var(--ink-muted)]">SN {disk.serial}</span>
                    {/if}
                  </div>
                  <div class="num flex items-center gap-3 text-xs text-[var(--ink-muted)]">
                    {#if disk.temp_c != null}<span>{disk.temp_c.toFixed(0)}°C</span>{/if}
                    <span class="font-medium text-[var(--ink-secondary)]">{fmtBytes(disk.size_bytes)}</span>
                  </div>
                </div>

                {#if disk.mounts.length === 0}
                  <p class="pl-5 text-xs text-[var(--ink-muted)]">
                    {i18n.lang === 'zh' ? '未直接挂载（可能是 RAID / LVM 成员盘）' : 'No direct mount (RAID/LVM member)'}
                  </p>
                {:else}
                  <div class="space-y-2 pl-5">
                    {#each disk.mounts as m}
                      <div class="grid grid-cols-1 items-center gap-2.5 sm:grid-cols-12">
                        <div class="truncate sm:col-span-4">
                          <span class="mono text-xs font-medium text-[var(--ink)]">{m.mount}</span>
                          {#if m.fs_type}
                            <span class="mono ml-1.5 text-[10.5px] text-[var(--ink-muted)]">{m.fs_type}</span>
                          {/if}
                        </div>
                        <div class="sm:col-span-4">
                          <div class="h-[5px] overflow-hidden rounded-full bg-[var(--surface-hover)]">
                            <div
                              class="h-full rounded-full"
                              style="width:{Math.min(100, m.used_pct)}%;background:{sevColor(m.used_pct)}"
                            ></div>
                          </div>
                        </div>
                        <div class="num flex items-center justify-end gap-2.5 text-xs sm:col-span-4">
                          <span class="text-[var(--ink-secondary)]">
                            {fmtBytes(m.used_bytes)} / {fmtBytes(m.total_bytes)}
                            <strong class="ml-1 text-[var(--ink)]">{m.used_pct.toFixed(0)}%</strong>
                          </span>
                          <button
                            type="button"
                            onclick={() => runDiskScan(m.mount)}
                            class="btn-ghost !px-2 !py-1 !text-[11px]"
                          >
                            <FolderSearch class="h-3 w-3" /> {i18n.lang === 'zh' ? '扫描占用' : 'Scan'}
                          </button>
                        </div>
                      </div>
                    {/each}
                  </div>
                {/if}
              </div>
            {/each}
          </div>
        {/if}
      {:else}
        <div class="overflow-x-auto">
          <table class="w-full border-collapse text-left text-xs">
            <thead>
              <tr class="border-b border-[var(--border)] bg-[var(--surface-muted)] text-[11px] font-medium text-[var(--ink-muted)]">
                <th class="px-5 py-2">{i18n.lang === 'zh' ? '挂载点' : 'Mount'}</th>
                <th class="px-3 py-2">{i18n.lang === 'zh' ? '设备' : 'Device'}</th>
                <th class="px-3 py-2">FS</th>
                <th class="px-3 py-2">{i18n.lang === 'zh' ? '使用情况' : 'Usage'}</th>
                <th class="px-5 py-2 text-right">{i18n.lang === 'zh' ? '操作' : 'Action'}</th>
              </tr>
            </thead>
            <tbody class="divide-y divide-[var(--border)]">
              {#each snap.disks as m}
                <tr class="hover:bg-[var(--surface-muted)]" class:opacity-60={m.is_virtual}>
                  <td class="mono px-5 py-2.5 font-medium text-[var(--ink)]">
                    {m.mount}
                    {#if m.is_virtual}
                      <span class="tag tag-neutral ml-1.5">virtual</span>
                    {/if}
                  </td>
                  <td class="mono px-3 py-2.5 text-[11px] text-[var(--ink-muted)]">{m.device}</td>
                  <td class="mono px-3 py-2.5 text-[11px] text-[var(--ink-muted)]">{m.fs_type}</td>
                  <td class="num px-3 py-2.5 text-[var(--ink-secondary)]">
                    {fmtBytes(m.used_bytes)} / {fmtBytes(m.total_bytes)} ({m.used_pct.toFixed(0)}%)
                  </td>
                  <td class="px-5 py-2.5 text-right">
                    <button
                      type="button"
                      onclick={() => runDiskScan(m.mount)}
                      class="btn-ghost !px-2 !py-1 !text-[11px]"
                    >
                      {i18n.lang === 'zh' ? '扫描' : 'Scan'}
                    </button>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    {/if}
  </section>

  <!-- On-Demand Cached Directory Space Analyzer -->
  {#if scanPath}
    <section class="card overflow-hidden">
      <div class="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border)] px-5 py-3">
        <div class="flex flex-wrap items-center gap-2">
          <h3 class="text-[13.5px] font-semibold">
            {i18n.lang === 'zh' ? '目录占用检索' : 'Directory Space Explorer'}
          </h3>
          <code class="mono rounded bg-[var(--surface-muted)] px-2 py-0.5 text-xs text-[var(--ink)]">
            {scanPath}
          </code>
          {#if scanData}
            <span class="tag tag-neutral num">
              {scanData.cached
                ? (i18n.lang === 'zh' ? '已缓存' : 'Cached')
                : (i18n.lang === 'zh' ? '刚扫描' : 'Fresh')}
              · {fmtRelativeTime(Math.floor(scanData.scanned_at_ms / 1000))}
            </span>
          {/if}
        </div>
        <div class="flex items-center gap-1.5">
          {#if parentDir(scanPath)}
            {@const up = parentDir(scanPath)!}
            <button type="button" onclick={() => runDiskScan(up)} class="btn-ghost !py-1 !text-xs">
              .. {i18n.lang === 'zh' ? '上一级' : 'Up'}
            </button>
          {/if}
          <button
            type="button"
            disabled={scanLoading}
            onclick={() => scanPath && runDiskScan(scanPath, true)}
            class="btn-ghost !py-1 !text-xs"
          >
            <RefreshCw class="h-3 w-3" /> {i18n.lang === 'zh' ? '刷新扫描' : 'Rescan'}
          </button>
          <button type="button" onclick={() => (scanPath = null)} class="btn-ghost !px-2 !py-1">
            <X class="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      <div class="p-4">
        {#if scanLoading}
          <div class="flex items-center gap-2 py-6 text-xs text-[var(--ink-muted)]">
            <Loader2 class="h-4 w-4 animate-spin text-[var(--accent)]" />
            {i18n.lang === 'zh' ? '正在按需扫描该目录占用（完成后自动缓存，不会后台轮询）…' : 'Scanning directory usage (cached on completion)…'}
          </div>
        {:else if scanError}
          <p class="py-4 text-xs text-[var(--crit)]">{scanError}</p>
        {:else if scanData}
          <div class="divide-y divide-[var(--border)] rounded-[10px] border border-[var(--border)]">
            {#each scanData.entries as item}
              <div class="grid grid-cols-12 items-center gap-3 px-4 py-2 text-xs">
                <div class="col-span-5 flex items-center gap-2 truncate">
                  {#if item.is_dir}
                    <button
                      type="button"
                      onclick={() => runDiskScan(item.path)}
                      class="inline-flex cursor-pointer items-center gap-1.5 truncate font-medium text-[var(--accent)] hover:underline"
                    >
                      <Folder class="h-3.5 w-3.5 shrink-0" />
                      <span class="truncate">{item.name}</span>
                    </button>
                  {:else}
                    <span class="truncate text-[var(--ink-secondary)]">{item.name}</span>
                  {/if}
                </div>
                <div class="col-span-4">
                  <div class="h-[5px] overflow-hidden rounded-full bg-[var(--surface-hover)]">
                    <div
                      class="h-full rounded-full bg-[var(--accent)]"
                      style="width:{Math.min(100, item.pct_of_parent)}%"
                    ></div>
                  </div>
                </div>
                <div class="num col-span-3 text-right">
                  <span class="font-semibold text-[var(--ink)]">{fmtBytes(item.size_bytes)}</span>
                  <span class="ml-1.5 text-[11px] text-[var(--ink-muted)]">{item.pct_of_parent.toFixed(1)}%</span>
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    </section>
  {/if}
</div>
