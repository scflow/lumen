<script lang="ts">
  import { ChevronRight, CircuitBoard, Cpu, HardDrive, History, Network, TriangleAlert } from 'lucide-svelte';
  import GlassSegments from '../liquid-glass/GlassSegments.svelte';
  import { i18n } from '../i18n.svelte';
  import { tr } from '../monitor/common';
  import { store } from '../store.svelte';

  type Group = 'gpu' | 'network' | 'disk' | 'controller';
  type Fields = Record<string, string>;
  type Device = { name: string; fields: Fields; issue: string | null; good: Fields | null };
  type Change = {
    at_ms: number; group: Group | null; name: string; device_id?: string;
    action: 'changed' | 'added' | 'fault' | 'recovered'; issue?: string;
    before: Fields; after: Fields;
  };
  type Report = {
    baseline: {
      since_ms: number; changed_ms: number; system: Fields; good_system: Fields | null;
      groups: Partial<Record<Group, Record<string, Device>>>;
    };
    scan_ms: number | null; good_ms: number | null; complete: Group[]; history: Change[];
  };

  let report = $state<Report | null>(null);
  let loading = $state(true);
  let error = $state(false);
  let tab = $state<'inventory' | 'history'>('inventory');
  let limit = $state(30);
  const system = $derived(report?.baseline.system ?? {});
  const groups = $derived([
    { key: 'gpu', title: tr('显示设备', 'Display adapters'), icon: Cpu },
    { key: 'network', title: tr('物理网卡', 'Network adapters'), icon: Network },
    { key: 'disk', title: tr('物理磁盘', 'Physical disks'), icon: HardDrive },
    { key: 'controller', title: tr('存储控制器', 'Storage controllers'), icon: CircuitBoard },
  ] as const);
  const options = $derived([
    {value: 'inventory', label: tr('设备清单', 'Inventory')},
    {value: 'history', label: tr('变更时间线', 'Timeline')},
  ] as const);
  const labels: Fields = $derived({
    id: tr('标识','Identifier'), name: tr('名称','Name'), model: tr('型号','Model'),
    kernel: tr('运行内核', 'Running kernel'), boot_id: tr('启动标识', 'Boot ID'),
    installed_kernels: tr('已安装内核', 'Installed kernels'), arch: tr('架构','Architecture'),
    nvidia_driver: tr('NVIDIA 驱动', 'NVIDIA driver'), default_nvml: tr('默认 NVML', 'Default NVML'),
    telemetry: tr('GPU 采集', 'GPU telemetry'), gpu_uuids: 'NVIDIA UUID',
    nvml: tr('NVML 路径','NVML path'), cuda: tr('CUDA 驱动库','CUDA driver library'),
    level_zero: 'Intel Level Zero', hip: 'AMD HIP', rocm: 'ROCm',
    pci: 'PCI / Bus', mac: 'MAC', uuid: 'UUID', vendor: tr('厂商','Vendor'), device_id: tr('设备 ID','Device ID'),
    driver: tr('驱动','Driver'), version: tr('驱动版本','Driver version'), firmware: tr('固件','Firmware'),
    module_srcversion: tr('内核模块源码标识','Module source version'),
    vbios: 'VBIOS', serial: tr('序列号','Serial'), wwid: 'WWID', node: tr('设备名','Device'),
    speed_mbps: tr('协商速率','Link speed'), state: tr('设备状态','Device state'),
  });
  const status: Fields = $derived({
    native: tr('默认 NVML','Default NVML'), matched_nvml: tr('兼容 NVML','Driver-matched NVML'),
    driver_mismatch: tr('版本不匹配','Version mismatch'), nvml_unavailable: tr('NVML 不可用','NVML unavailable'),
    missing: tr('设备不可见','Device missing'), unbound: tr('驱动未绑定','Driver unbound'),
    link_down: tr('链路已断开','Link down'), link_slower: tr('速率下降','Speed reduced'),
    device_error: tr('设备报告异常','Device error'), changed: tr('配置变更','Changed'),
    added: tr('新增设备','Added'), recovered: tr('已恢复','Recovered'),
    up: tr('已连接','Connected'), down: tr('未连接','Disconnected'),
  });
  const advice: Fields = $derived({
    missing: tr('核对设备连接、插槽和计划更换记录。','Check connections, slots and planned replacements.'),
    unbound: tr('核对当前内核的驱动模块和设备绑定。','Check the driver module and device binding for the running kernel.'),
    link_down: tr('检查网线、接口与交换机端口。','Check cabling, interface and switch port.'),
    link_slower: tr('核对网线规格与两端的速率协商设置。','Check cabling and link negotiation at both ends.'),
    device_error: tr('检查设备状态、固件和系统日志。','Review device state, firmware and system logs.'),
    matched_nvml: tr('驱动版本仍不匹配。兼容 NVML 正在继续采集，请在维护窗口统一驱动与默认 NVML 版本。','Driver mismatch persists. Monitoring continues with a compatible NVML library. Align the driver and default NVML during maintenance.'),
    driver_mismatch: tr('核对内核与默认 NVML 版本。先确认训练任务已保存，再安排驱动维护。','Check the driver and default NVML versions. Save running jobs before driver maintenance.'),
    nvml_unavailable: tr('检查 NVML 库、内核模块和设备访问权限。','Check NVML, the kernel module and device permissions.'),
  });
  const time = (ms: number) => new Date(ms).toLocaleString(i18n.lang === 'zh' ? 'zh-CN' : 'en-GB', { hour12:false });
  const format = (k:string, v?:string) => !v ? '—' : k==='speed_mbps' ? v+' Mbps'
    : ['telemetry','state','driver'].includes(k) ? status[v] ?? v : v;

  $effect(() => {
    const id = store.hostId;
    const controller = new AbortController();
    report = null;
    loading = true;
    error = false;
    limit = 30;
    let busy = false;
    async function update() {
      if (busy) return;
      busy = true;
      try {
        const response = await fetch('/api/v1/hosts/' + encodeURIComponent(id) + '/hardware', {signal: controller.signal});
        if (!response.ok) throw new Error();
        const data = await response.json();
        if (!controller.signal.aborted) { report = data; error = false; }
      } catch {
        if (!controller.signal.aborted) error = true;
      } finally {
        if (!controller.signal.aborted) loading = false;
        busy = false;
      }
    }
    void update();
    const timer = window.setInterval(() => { if (!document.hidden) void update(); }, 10000);
    return () => { controller.abort(); clearInterval(timer); };
  });
</script>

{#snippet details(fields: Fields, previous: Fields | null = null)}
  <dl>
    {#each Object.entries(fields) as [k,v]}
      <dt>{labels[k] ?? k}</dt>
      <dd class="mono">
        {#if previous?.[k] && previous[k] !== v}<span class="muted">{format(k,previous[k])} → </span>{/if}
        {format(k,v)}
      </dd>
    {/each}
  </dl>
{/snippet}

<div class="view-stack hardware">
  {#if error}<p class="warning" role="alert">{tr('无法刷新硬件记录，将自动重试。','Could not refresh hardware records. Retrying automatically.')}</p>{/if}
  {#if !report}
    <div class="card empty">{loading ? i18n.t('common.collecting') : tr('等待首次有效采样','Waiting for the first valid sample')}</div>
  {:else}
    {@const baseline = report.baseline}
    {@const prior = baseline.good_system}
    <section class="card">
      <div class="card-header">
        <h2>{tr('系统与驱动','System & drivers')}</h2>
        <span class="muted">{tr('基线建立于 ','Baseline since ')}{time(baseline.since_ms)}</span>
      </div>
      <div class="specs">
        {#each ['kernel','arch','nvidia_driver','default_nvml','telemetry'].filter(k => system[k]) as key}
          <div><span class="muted">{labels[key]}</span><strong class="num">{format(key,system[key])}</strong></div>
        {/each}
      </div>
      {#if advice[system.telemetry]}
        <div class="warning">
          <TriangleAlert size={16} class="shrink-0" />
          <div>{advice[system.telemetry]}
            {#if prior?.nvidia_driver && report.good_ms}
              <p>{tr('上次正常采集','Last working configuration')} · {time(report.good_ms)} · NVIDIA {prior.nvidia_driver}</p>
            {/if}
          </div>
          <button type="button" class="link" onclick={() => store.setTab('gpu')}>{tr('查看显卡','View GPUs')}</button>
        </div>
      {/if}
      <details>
        <summary><ChevronRight size={15}/>{tr('版本、库路径与设备标识','Versions, library paths & identifiers')}</summary>
        {@render details(system, prior)}
      </details>
    </section>

    <div class="controls">
      <GlassSegments size="sm" label={i18n.t('nav.hardware')} {options} value={tab} onChange={value => tab = value}/>
      <span class="muted">
        {#if tab === 'history'}
          {tr('只记录变化，保留最近 200 条','Changes only · latest 200')}
        {:else if !store.currentHostSummary?.online || !store.connected}
          {tr('主机离线，显示已保存的清单','Offline · saved inventory')}
        {:else if report.scan_ms}
          {tr('最近检查 ','Last check ')}{time(report.scan_ms)} · {tr('每 5 分钟','Every 5 min')}
        {:else}
          {tr('等待设备清单','Waiting for inventory')}
        {/if}
      </span>
    </div>
    {#if tab === 'history'}
      <section class="card">
        {#if !report.history.length}
          <div class="blank"><History size={24}/>{tr('基线建立后尚无变更','No changes since the baseline was recorded')}</div>
        {:else}
          <ol>
            {#each report.history.slice(0,limit) as event}
              <li class:problem={event.action === 'fault'} class:restored={event.action === 'recovered'}>
                <time class="num muted">{time(event.at_ms)}</time>
                <div class="entry">
                  <strong>{event.name || tr('系统与驱动','System & drivers')}</strong>
                  <span class="tag" class:tag-warn={event.action==='fault'} class:tag-ok={event.action==='recovered'}
                    class:tag-neutral={!['fault','recovered'].includes(event.action)}>
                    {status[event.issue ?? event.action]}
                  </span>
                  {#each [...new Set([...Object.keys(event.before), ...Object.keys(event.after)])] as k}
                    <p><span class="muted">{labels[k] ?? k}</span>
                      {#if event.before[k]}<span class="mono muted">{format(k,event.before[k])} →</span>{/if}
                      <span class="mono">{format(k,event.after[k])}</span>
                    </p>
                  {/each}
                  {#if event.device_id && event.action==='fault'}<p class="mono muted">{event.device_id}</p>{/if}
                </div>
              </li>
            {/each}
          </ol>
          {#if limit < report.history.length}
            <button class="link more" onclick={() => limit+=30}>{tr('显示更多','Show more')}</button>
          {/if}
        {/if}
      </section>
    {:else}
      {#if !Object.keys(baseline.groups).length}
        <p class="card blank">{tr('尚无详细设备清单。Linux 需要 Python 3，Windows 需要 CIM 访问权限。','No detailed inventory yet. Linux requires Python 3 and Windows requires CIM access.')}</p>
      {:else if report.scan_ms && report.complete.length < groups.length}
        <p class="warning">{tr('部分清单未能读取，保留上次识别的设备。','Some device groups could not be read. Showing the last known inventory.')}</p>
      {/if}
      {#each groups as group}
        {@const items = Object.entries(baseline.groups[group.key] ?? {})}
        {@const Icon = group.icon}
        {#if items.length}
          <section class="card">
            <div class="card-header">
              <h2 class="flex items-center gap-2"><Icon size={17}/>{group.title}
                <span class="tag tag-neutral num">{items.filter(([,d])=>d.issue!=='missing').length}</span>
              </h2>
              {#if !report.complete.includes(group.key)}<span class="muted">{tr('上次清单','Saved inventory')}</span>{/if}
            </div>
            {#each items as [id, d] (id)}
              <details>
                <summary class="device">
                  <ChevronRight size={15}/>
                  <div><strong>{d.name}</strong><small>{d.fields.pci || d.fields.node || d.fields.mac || id}</small></div>
                  <div><span>{format('driver', d.fields.driver)}</span><small>{d.fields.version ?? ''}</small></div>
                  <div>
                    {#if d.issue}<span class="tag tag-warn">{status[d.issue]}</span>
                    {:else if group.key==='network'}{d.fields.state === 'down' || !d.fields.speed_mbps ? format('state', d.fields.state) : format('speed_mbps', d.fields.speed_mbps)}
                    {:else if d.fields.firmware || d.fields.vbios}<small>{d.fields.firmware ? labels.firmware : 'VBIOS'}</small>{d.fields.firmware ?? d.fields.vbios}
                    {:else}<span class="muted">{d.fields.vendor ?? '—'}</span>{/if}
                  </div>
                </summary>
                {#if d.issue}<p class="warning">{advice[d.issue]}</p>{/if}
                {@render details({id, ...d.fields},d.good)}
              </details>
            {/each}
          </section>
        {/if}
      {/each}
    {/if}
  {/if}
</div>

<style>
  .hardware { font-size:13px; overflow-wrap:anywhere; }
  .muted, small, dt { color:var(--ink-muted); font-size:12px; }
  .controls, .specs, .warning, summary { display:flex; align-items:center; gap:10px; }
  .controls { justify-content:space-between; flex-wrap:wrap; }
  .specs { flex-wrap:wrap; gap:16px 40px; padding:18px var(--panel-inset); }
  .specs strong { display:block; margin-top:4px; font-size:15px; font-weight:580; }
  .warning { padding:12px var(--panel-inset); background:var(--warn-soft); color:var(--warn); }
  .warning p { margin-top:4px; }
  .link { color:var(--accent); cursor:pointer; flex:none; font-weight:550; margin-left:auto; }
  .more { display:block; margin:0 auto 18px; }
  .blank { min-height:140px; display:flex; align-items:center; justify-content:center; flex-direction:column; gap:10px; color:var(--ink-muted); padding:24px; }
  details + details, .specs ~ details { border-top:1px solid var(--border); }
  summary { list-style:none; padding:12px var(--panel-inset); cursor:pointer; color:var(--ink-secondary); }
  summary::-webkit-details-marker { display:none; }
  summary:hover { background:var(--surface-hover); }
  summary :global(svg) { color:var(--ink-muted); }
  details[open] summary :global(svg) { transform:rotate(90deg); }
  .device { display:grid; grid-template-columns:16px minmax(0,1.8fr) minmax(0,1fr) minmax(0,1fr); }
  .device > div:last-child { text-align:right; }
  strong { color:var(--ink); font-weight:580; }
  small { display:block; margin-top:2px; }
  dl { display:grid; grid-template-columns:minmax(80px, 22%) 1fr; gap:8px 16px; padding:14px var(--panel-inset) 18px; font-size:12px; }
  ol { padding:22px var(--panel-inset) 0; }
  li { display:grid; grid-template-columns:155px 1fr; gap:12px; }
  .entry { position:relative; border-left:1px solid var(--border); padding:0 0 24px 20px; }
  .entry::before { content:''; position:absolute; left:-4.5px; top:6px; border-radius:50%; width:8px; height:8px; background:var(--accent); }
  li:last-child .entry { border-color:transparent; }
  .problem .entry::before { background:var(--warn-dot); }
  .restored .entry::before { background:var(--ok-dot); }
  .entry .tag { margin-left:8px; }
  .entry p { display:flex; flex-wrap:wrap; gap:4px 10px; margin-top:6px; font-size:12px; }
  @container workspace (max-width:36rem) {
    .device { grid-template-columns:14px 1fr minmax(60px,30%); }
    .device > div:nth-child(2) { grid-column:2 / -1; }
    .device > div:nth-child(3) { grid-column:2; }
    li { grid-template-columns:1fr; gap:4px; }
    .warning { flex-wrap:wrap; }
  }
</style>
