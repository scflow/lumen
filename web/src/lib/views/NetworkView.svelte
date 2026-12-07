<script lang="ts">
  import SyncChart from '../components/SyncChart.svelte';
  import { fmtBytes, fmtLinkSpeed, fmtSpeed } from '../format';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';

  let snap = $derived(store.snapshot);
  let hist = $derived(store.history);
  let ts = $derived(hist?.timestamps ?? []);

  let portSearch = $state('');

  let filteredPorts = $derived.by(() => {
    const list = snap?.network.listening_ports ?? [];
    const q = portSearch.trim().toLowerCase();
    if (!q) return list;
    return list.filter(
      (p) =>
        String(p.port).includes(q) ||
        p.address.toLowerCase().includes(q) ||
        (p.process ?? '').toLowerCase().includes(q),
    );
  });
</script>

<div class="space-y-4">
  <SyncChart
    title={i18n.t('system.network')}
    subtitle={snap
      ? `RX ${fmtSpeed(snap.network.rx_mb_s)} · TX ${fmtSpeed(snap.network.tx_mb_s)}`
      : ''}
    timestamps={ts}
    height={200}
    series={[
      {
        label: 'RX',
        data: hist?.net_rx ?? [],
        stroke: '#28cd41',
        fill: 'rgba(40, 205, 65, 0.09)',
        unit: ' MB/s',
      },
      {
        label: 'TX',
        data: hist?.net_tx ?? [],
        stroke: '#8e8e93',
        fill: 'rgba(142, 142, 147, 0.07)',
        unit: ' MB/s',
        dash: [4, 3],
      },
    ]}
  />

  {#if snap}
    <section class="card overflow-hidden">
      <div class="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border)] px-5 py-3">
        <div class="flex items-center gap-2">
          <h3 class="text-[13.5px] font-semibold">
            {i18n.lang === 'zh' ? '网络接口详情' : 'Network Interfaces'}
          </h3>
          <span class="tag tag-neutral num">{snap.network.ifaces.length}</span>
        </div>
        <div class="mono flex flex-wrap gap-3 text-xs text-[var(--ink-muted)]">
          {#if snap.network.primary_ip}<span>IP {snap.network.primary_ip}</span>{/if}
          {#if snap.network.gateway}<span>GW {snap.network.gateway}</span>{/if}
          {#if snap.network.dns.length > 0}<span>DNS {snap.network.dns.join(', ')}</span>{/if}
        </div>
      </div>

      <div class="overflow-x-auto">
        <table class="w-full border-collapse text-left text-xs">
          <thead>
            <tr class="border-b border-[var(--border)] bg-[var(--surface-muted)] text-[11px] font-medium text-[var(--ink-muted)]">
              <th class="px-5 py-2.5">{i18n.lang === 'zh' ? '接口' : 'Interface'}</th>
              <th class="px-3 py-2.5">{i18n.lang === 'zh' ? '状态 / 速率' : 'Link'}</th>
              <th class="px-3 py-2.5">IPv4 / IPv6</th>
              <th class="px-3 py-2.5">MAC / MTU</th>
              <th class="px-3 py-2.5 text-right">{i18n.lang === 'zh' ? '实时下载 / 上传' : 'Live RX / TX'}</th>
              <th class="px-5 py-2.5 text-right">{i18n.lang === 'zh' ? '累计流量' : 'Total'}</th>
            </tr>
          </thead>
          <tbody class="divide-y divide-[var(--border)]">
            {#each snap.network.ifaces as nif}
              <tr class="hover:bg-[var(--surface-muted)]">
                <td class="px-5 py-2.5">
                  <div class="flex items-center gap-1.5">
                    <span class="mono font-semibold text-[var(--ink)]">{nif.name}</span>
                    <span class="tag tag-neutral">{nif.kind}</span>
                  </div>
                </td>
                <td class="px-3 py-2.5">
                  <span class={nif.state === 'up' ? 'tag tag-ok' : 'tag tag-neutral'}>
                    {nif.state}
                  </span>
                  {#if nif.speed_mbps}
                    <span class="num mono ml-1.5 text-[11px] text-[var(--ink-muted)]">
                      {fmtLinkSpeed(nif.speed_mbps)}
                    </span>
                  {/if}
                </td>
                <td class="mono px-3 py-2.5 text-[11px]">
                  {#if nif.ipv4.length > 0}
                    <div class="text-[var(--ink)]">{nif.ipv4.join(', ')}</div>
                  {/if}
                  {#if nif.ipv6.length > 0}
                    <div class="max-w-[240px] truncate text-[var(--ink-muted)]">{nif.ipv6[0]}</div>
                  {/if}
                  {#if nif.ipv4.length === 0 && nif.ipv6.length === 0}
                    <span class="text-[var(--ink-muted)]">—</span>
                  {/if}
                </td>
                <td class="mono px-3 py-2.5 text-[11px] text-[var(--ink-muted)]">
                  <div>{nif.mac ?? '—'}</div>
                  {#if nif.mtu}<div>MTU {nif.mtu}</div>{/if}
                </td>
                <td class="num px-3 py-2.5 text-right">
                  <div class="font-semibold text-[var(--ink)]">↓ {fmtSpeed(nif.rx_mb_s)}</div>
                  <div class="text-[11px] text-[var(--ink-secondary)]">↑ {fmtSpeed(nif.tx_mb_s)}</div>
                </td>
                <td class="num px-5 py-2.5 text-right text-[11px] text-[var(--ink-muted)]">
                  <div>↓ {fmtBytes(nif.total_rx_bytes)}</div>
                  <div>↑ {fmtBytes(nif.total_tx_bytes)}</div>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    </section>

    <section class="card overflow-hidden">
      <div class="flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border)] px-5 py-3">
        <div class="flex items-center gap-2">
          <h3 class="text-[13.5px] font-semibold">
            {i18n.lang === 'zh' ? '监听端口与进程归属' : 'Listening Ports'}
          </h3>
          <span class="tag tag-neutral num">{snap.network.listening_ports.length}</span>
        </div>
        <input
          bind:value={portSearch}
          placeholder={i18n.lang === 'zh' ? '过滤端口或进程…' : 'Filter port or process…'}
          class="field w-56 !py-1 !text-xs"
        />
      </div>

      {#if filteredPorts.length === 0}
        <p class="px-5 py-8 text-center text-xs text-[var(--ink-muted)]">
          {i18n.lang === 'zh' ? '当前节点暂无监听端口数据' : 'No listening ports reported'}
        </p>
      {:else}
        <div class="max-h-[420px] overflow-auto">
          <table class="w-full border-collapse text-left text-xs">
            <thead class="sticky top-0 bg-[var(--surface-muted)]">
              <tr class="border-b border-[var(--border)] text-[11px] font-medium text-[var(--ink-muted)]">
                <th class="px-5 py-2">{i18n.lang === 'zh' ? '协议' : 'Proto'}</th>
                <th class="px-3 py-2">{i18n.lang === 'zh' ? '端口' : 'Port'}</th>
                <th class="px-3 py-2">{i18n.lang === 'zh' ? '绑定地址' : 'Bind Address'}</th>
                <th class="px-5 py-2">{i18n.lang === 'zh' ? '进程 / PID' : 'Process / PID'}</th>
              </tr>
            </thead>
            <tbody class="divide-y divide-[var(--border)]">
              {#each filteredPorts as lp}
                <tr class="hover:bg-[var(--surface-muted)]">
                  <td class="mono px-5 py-2 uppercase text-[var(--ink-muted)]">{lp.proto}</td>
                  <td class="num mono px-3 py-2 font-semibold text-[var(--ink)]">{lp.port}</td>
                  <td class="mono px-3 py-2 text-[var(--ink-secondary)]">{lp.address}</td>
                  <td class="mono px-5 py-2 text-[var(--ink-secondary)]">
                    {lp.process ?? '—'}{#if lp.pid} <span class="text-[var(--ink-muted)]">#{lp.pid}</span>{/if}
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    </section>
  {/if}
</div>
