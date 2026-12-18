<script lang="ts">
  import { ArrowDown, ArrowUp, Cable, Network, Radio, Shield, Wifi } from 'lucide-svelte';
  import SyncChart from '../components/SyncChart.svelte';
  import { fmtBytes, fmtLinkSpeed, fmtSpeed } from '../format';
  import { i18n } from '../i18n.svelte';
  import GlassFilter from '../liquid-glass/GlassFilter.svelte';
  import { store } from '../store.svelte';

  let network = $derived(store.snapshot?.network);
  let hist = $derived(store.history);
  let portSearch = $state('');
  let filteredPorts = $derived.by(() => {
    const list = network?.listening_ports ?? [];
    const q = portSearch.trim().toLowerCase();
    if (!q) return list;
    return list.filter((p) =>
      [p.port, p.address, p.process, p.pid, p.proto].some((v) => v?.toString().toLowerCase().includes(q)),
    );
  });
</script>

<div class="view-stack">
  <SyncChart
    title={i18n.t('system.network')}
    timestamps={hist?.timestamps ?? []}
    height={210}
    series={[
      {
        label: i18n.lang === 'zh' ? '接收' : 'RX',
        data: hist?.net_rx ?? [],
        current: network?.rx_mb_s,
        stroke: 'var(--chart-3)',
        fill: 'var(--chart-fill-3)',
        unit: ' MB/s',
      },
      {
        label: i18n.lang === 'zh' ? '发送' : 'TX',
        data: hist?.net_tx ?? [],
        current: network?.tx_mb_s,
        stroke: 'var(--chart-2)',
        fill: 'var(--chart-fill-2)',
        unit: ' MB/s',
        dash: [4, 3],
      },
    ]}
  />

  {#if network}
    <section class="card overflow-hidden">
      <div class="card-header">
        <div class="flex items-center gap-2">
          <h3>{i18n.lang === 'zh' ? '网络接口' : 'Network Interfaces'}</h3>
          <span class="tag tag-neutral num">{network.ifaces.length}</span>
        </div>
        <div class="num flex min-w-0 flex-wrap gap-x-4 gap-y-1 text-[12px] wrap-anywhere text-[var(--ink-muted)]">
          {#if network.primary_ip}<span>IP {network.primary_ip}</span>{/if}
          {#if network.gateway}<span>{i18n.lang === 'zh' ? '网关' : 'Gateway'} {network.gateway}</span>{/if}
          {#if network.dns.length > 0}<span>DNS {network.dns.join(', ')}</span>{/if}
        </div>
      </div>

      <ul class="divide-y divide-[var(--border)]">
        {#each network.ifaces as nif}
          {@const Icon = nif.kind === 'wifi' ? Wifi : nif.kind === 'vpn' ? Shield : nif.kind === 'ethernet' ? Cable : Network}
          <li class="interface-row num">
            <div class="flex min-w-0 items-center gap-3">
              <Icon size={19} strokeWidth={1.75} class="shrink-0 text-[var(--ink-muted)]" aria-hidden="true" />
              <div class="min-w-0">
                <div class="flex flex-wrap items-center gap-x-2 gap-y-1">
                  <strong class="text-[14px] font-semibold">{nif.name}</strong>
                  <span class="inline-flex items-center gap-1.5 text-[12px] text-[var(--ink-muted)]">
                    <span class="size-1.5 rounded-full" style:background={nif.state === 'up' ? 'var(--ok-dot)' : 'var(--ink-muted)'}></span>
                    {nif.state}
                  </span>
                </div>
                <div class="mt-0.5 text-[12px] text-[var(--ink-muted)]">
                  {nif.kind}{#if nif.speed_mbps} · {fmtLinkSpeed(nif.speed_mbps)}{/if}
                </div>
              </div>
            </div>

            <div class="addresses mono">
              {#each nif.ipv4 as address}<div>{address}</div>{/each}
              {#each nif.ipv6 as address}<div class="text-[var(--ink-muted)]">{address}</div>{/each}
              {#if !nif.ipv4.length && !nif.ipv6.length}
                <span class="text-[var(--ink-muted)]">{i18n.lang === 'zh' ? '无 IP 地址' : 'No IP address'}</span>
              {/if}
            </div>

            <div class="hardware mono text-[var(--ink-muted)]">
              {#if nif.mac}<span>{nif.mac}</span>{/if}
              {#if nif.mtu}<span>MTU {nif.mtu}</span>{/if}
            </div>

            <div class="traffic">
              <div>
                <div class="rate">
                  <ArrowDown size={15} strokeWidth={2.3} class="shrink-0 text-[var(--chart-3)]" aria-hidden="true" />
                  <span class="sr-only">RX</span>{fmtSpeed(nif.rx_mb_s)}
                </div>
                {i18n.t('common.total')} {fmtBytes(nif.total_rx_bytes)}
              </div>
              <div>
                <div class="rate">
                  <ArrowUp size={15} strokeWidth={2.3} class="shrink-0 text-[var(--chart-2)]" aria-hidden="true" />
                  <span class="sr-only">TX</span>{fmtSpeed(nif.tx_mb_s)}
                </div>
                {i18n.t('common.total')} {fmtBytes(nif.total_tx_bytes)}
              </div>
            </div>
          </li>
        {:else}
          <li class="py-8 text-center text-[13px] text-[var(--ink-muted)]">
            {i18n.lang === 'zh' ? '当前节点未上报网络接口' : 'No network interfaces reported'}
          </li>
        {/each}
      </ul>
    </section>

    <section class="card overflow-hidden">
      <div class="card-header">
        <div class="flex items-center gap-2">
          <h3>{i18n.lang === 'zh' ? '监听端口' : 'Listening Ports'}</h3>
          {#if network.listening_ports.length}
            <span class="tag tag-neutral num">{filteredPorts.length}</span>
          {/if}
        </div>
        {#if network.listening_ports.length || portSearch}
          <div class="panel-search">
            <GlassFilter
              bind:value={portSearch}
              label={i18n.lang === 'zh' ? '过滤端口或进程' : 'Filter ports or processes'}
              placeholder={i18n.lang === 'zh' ? '搜索端口、地址或进程…' : 'Search port, address or process…'}
            />
          </div>
        {/if}
      </div>

      {#if filteredPorts.length === 0}
        <div class="flex items-center justify-center gap-2 px-5 py-8 text-[13px] text-[var(--ink-muted)]">
          <Radio size={17} aria-hidden="true" />
          {#if network.listening_ports.length}
            {i18n.t('cmd.empty')}
          {:else}
            {i18n.lang === 'zh' ? '当前节点未上报监听端口' : 'No listening ports reported by this host'}
          {/if}
        </div>
      {:else}
        <div class="max-h-[420px] overflow-auto">
          <table class="tbl num ports">
            <thead class="sticky top-0">
              <tr>
                <th>{i18n.lang === 'zh' ? '端口' : 'Port'}</th>
                <th>{i18n.lang === 'zh' ? '绑定地址' : 'Bind address'}</th>
                <th>{i18n.lang === 'zh' ? '进程 / PID' : 'Process / PID'}</th>
              </tr>
            </thead>
            <tbody>
              {#each filteredPorts as lp}
                <tr>
                  <td>
                    <strong class="font-semibold">{lp.port}</strong>
                    <span class="protocol text-[12px] uppercase text-[var(--ink-muted)]">{lp.proto}</span>
                  </td>
                  <td class="mono text-[var(--ink-secondary)]">{lp.address}</td>
                  <td>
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

<style>
  .interface-row {
    display: grid;
    grid-template-columns: 1fr 1.3fr minmax(136px, 0.75fr) minmax(238px, 1.1fr);
    align-items: center;
    gap: 20px;
    padding: 15px var(--panel-inset);
    font-size: 12.5px;
    overflow-wrap: anywhere;
  }

  .hardware {
    display: flex;
    flex-direction: column;
  }

  .traffic {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
    text-align: end;
    font-size: 12px;
    color: var(--ink-muted);
  }

  .rate {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 4px;
    margin-bottom: 2px;
    font-size: 14px;
    font-weight: 600;
    color: var(--ink);
  }

  .ports {
    table-layout: fixed;
    overflow-wrap: anywhere;
  }

  .ports th:first-child { width: 23%; }
  .protocol { margin-inline-start: 6px; }

  @container workspace (max-width: 820px) {
    .interface-row {
      grid-template-columns: 1fr minmax(230px, 1fr);
      gap: 12px 16px;
    }

    .traffic { grid-area: 1 / 2; }
    .hardware { text-align: end; }
  }

  @container workspace (max-width: 500px) {
    .interface-row {
      grid-template-columns: minmax(0, 1fr);
      gap: 6px;
    }

    .hardware {
      text-align: start;
      flex-flow: row wrap;
      gap: 4px 12px;
    }

    .hardware:empty { display: none; }
    .traffic { grid-area: auto; margin-top: 6px; text-align: start; }
    .rate { justify-content: flex-start; }
    .panel-search { flex-basis: 100%; max-width: none; }
    .ports :is(th, td) { padding-inline: 8px; white-space: normal; }
    .protocol { display: block; margin-inline-start: 0; }
  }
</style>
