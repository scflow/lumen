<script lang="ts">
  import { onMount } from 'svelte';
  import { Database, Cpu, Gauge, ChevronRight, Trash2, Thermometer, Unplug, Activity, Boxes, MemoryStick, Microchip, RotateCcw, Plug, ScrollText, HardDrive, CircleStop, RefreshCw } from 'lucide-svelte';
  import { store } from '../store.svelte';
  import { i18n } from '../i18n.svelte';
  import type { AlertRule } from '../types';
  import { duration, explain, host, request, tr, when } from './common';
  import GlassButton from '../liquid-glass/GlassButton.svelte';
  import GlassField from '../liquid-glass/GlassField.svelte';
  import PreferenceMenu from './PreferenceMenu.svelte';
  import Scope from './Scope.svelte';
  import Modal from './Modal.svelte';
  import Toggle from './Toggle.svelte';

  const options=$derived([
    {key:'offline',icon:Unplug,title:tr('主机失联','Host unreachable'),hint:tr('SSH 或 Agent 连续无响应','Missing SSH or agent responses')},
    {key:'first_online',icon:Plug,title:tr('主机首次上线','First connection'),hint:tr('新接入的远程主机首次采集成功','First sample from a new remote host')},
    {key:'reboot',icon:RotateCcw,title:tr('主机重启','Host reboot'),hint:tr('启动标识变化或运行时间明显回退','Boot ID change or uptime reset')},
    {key:'kernel_event',icon:ScrollText,title:tr('Linux 内核异常','Linux kernel events'),hint:tr('Linux SSH · 磁盘、内核、OOM、PCIe 与 GPU Xid','Linux SSH · disk, kernel, OOM, PCIe and GPU Xid')},
    {key:'hardware_fault',icon:Microchip,title:tr('硬件状态异常','Hardware fault'),hint:tr('连续两次清单确认设备、驱动绑定或链路异常。仅版本变化不告警。','Two inventories confirm a device, driver binding or link fault. Version changes alone stay in the timeline.')},
    {key:'root_readonly',icon:HardDrive,title:tr('根分区转为只读','Read-only root'),hint:tr('Linux 根分区从可写变为只读','Linux root mount changes from writable to read-only')},
    {key:'disk_latency',icon:Activity,title:tr('磁盘读写延迟','Disk I/O latency'),hint:tr('物理磁盘读写延迟较高值','Higher of read and write latency per physical disk')},
    {key:'gpu_missing',icon:Microchip,title:tr('GPU 不可见','GPU missing'),hint:tr('已识别的显卡不再可见，按 UUID 跟踪','Previously seen GPU missing by UUID')},
    {key:'gpu_driver',icon:Microchip,title:tr('GPU 驱动异常','GPU driver issue'),hint:tr('默认 NVML 异常或版本不匹配。使用兼容库时保持告警','Default NVML failure or driver mismatch. Stays active during fallback.')},
    {key:'docker_exit',icon:CircleStop,title:tr('容器异常退出','Container exit'),hint:tr('运行中的容器以非零退出码停止','Running container stops with a non-zero exit code')},
    {key:'docker_restarting',icon:RefreshCw,title:tr('容器持续重启','Container restarting'),hint:tr('容器持续处于 restarting 状态','Container stays in restarting state')},
    {key:'collection',icon:Activity,title:tr('采集异常','Collection failure'),hint:tr('主机在线，整轮或分项采集失败','Online with failed or timed-out probes')},
    {key:'docker_unhealthy',icon:Boxes,title:tr('容器健康检查失败','Unhealthy container'),hint:tr('按容器检查 unhealthy 状态','Each container reporting unhealthy')},
    {key:'gpu_thermal',icon:Thermometer,title:tr('GPU 持续热降频','GPU thermal throttling'),hint:tr('逐卡检测热降频标记','Thermal throttle flag per GPU')},
    {key:'mem_pct',icon:MemoryStick,title:tr('内存使用率','Memory usage'),hint:tr('内存使用率','Memory used')},
    {key:'disk_pct',icon:Database,title:tr('磁盘空间','Disk space'),hint:tr('单个非虚拟挂载点','Per non-virtual mount')},
    {key:'cpu_pct',icon:Cpu,title:tr('CPU 使用率','CPU usage'),hint:tr('CPU 使用率','CPU usage')},
    {key:'gpu_temp_c',icon:Thermometer,title:tr('GPU 温度','GPU temperature'),hint:tr('单卡温度','Per GPU')},
    {key:'vram_pct',icon:Microchip,title:tr('显存使用率','VRAM usage'),hint:tr('单卡显存占用','VRAM per GPU')},
    {key:'gpu_util_pct',icon:Gauge,title:tr('GPU 使用率','GPU utilization'),hint:tr('单卡核心占用','Utilization per GPU')},
  ]);
  const signal = $derived(options.find(o=>o.key===draft?.metric));
  const signals = $derived(options.map(o=>({ value:o.key, label:o.title })));
  let draft=$state<AlertRule|null>(null);
  let deleting=$state<AlertRule|null>(null);
  let clearWebhook=$state(false);
  let busy=$state(false);
  let error=$state('');
  const instant=(metric:string)=>['reboot','first_online','kernel_event','hardware_fault','docker_exit'].includes(metric);
  const binary=(metric:string)=>instant(metric)||['offline','collection','docker_unhealthy','gpu_thermal','root_readonly','gpu_missing','gpu_driver','docker_restarting'].includes(metric);
  const builtIn=(r:AlertRule)=>r.id.startsWith('builtin-');
  const unit=(m:string)=>m==='gpu_temp_c'?' °C':m==='disk_latency'?' ms':'%';
  const owner=$derived(store.monitorOwner('rules'));
  const inherited=$derived(owner!==store.monitorHost);
  const rules=$derived(store.alertRules.filter(r=>r.host_id===owner));
  const count=$derived(rules.filter(r=>r.enabled).length);
  const groups=$derived([
    {title:tr('自定义规则','Custom rules'), rules:rules.filter(r=>!builtIn(r))},
    ...[
      {title:tr('主机与系统','Host & system'),keys:['offline','first_online','reboot','collection','hardware_fault','kernel_event']},
      {title:tr('处理器、内存与磁盘','CPU, memory & disks'),keys:['cpu_pct','mem_pct','disk_pct','root_readonly','disk_latency']},
      {title:tr('显卡','GPU'),keys:['gpu_driver','gpu_missing','gpu_thermal','gpu_temp_c','vram_pct','gpu_util_pct']},
      {title:tr('容器','Containers'),keys:['docker_exit','docker_restarting','docker_unhealthy']},
    ].map(g=>({title:g.title,rules:rules.filter(r=>builtIn(r)&&g.keys.includes(r.metric)).sort((a,b)=>g.keys.indexOf(a.metric)-g.keys.indexOf(b.metric))}))
  ]);
  const kernelRules=$derived(rules.filter(r=>r.metric==='kernel_event'&&r.enabled));
  const linuxHosts=$derived(store.fleet.filter(h=>h.mode==='ssh'&&h.os_family!=='openwrt'));
  const monitored=$derived(linuxHosts.filter(h=>store.monitorHost==='*'?store.monitorOwner('rules',h.id)==='*':store.monitorHost===h.id));
  const coverage=$derived(monitored.filter(h=>h.online&&store.journalStatus[h.id]?.status==='ok').length);
  onMount(()=>{
    const timer=setInterval(()=>{if(kernelRules.length&&!document.hidden&&!busy)store.fetchAlerts()},12000);
    return ()=>clearInterval(timer);
  });

  function close(){draft=null;deleting=null;error='';clearWebhook=false}
  function create(){close();draft={id:'',name:'',host_id:owner,severity:'warn',metric:'cpu_pct',threshold:90,duration_s:300,enabled:true}}
  async function apply(r:AlertRule,remove=false) {
    if(busy||inherited||r.host_id!==owner)return;
    busy=true;error='';
    try {
      if(remove) await request('alerts/rules/'+encodeURIComponent(r.id),'DELETE');
      else await request('alerts/rules','POST',{...r,id:r.id||undefined,duration_s:instant(r.metric)?0:r.duration_s,threshold:binary(r.metric)?1:r.threshold,clear_webhook:clearWebhook});
      await store.fetchAlerts();close();
    }catch(e){error=explain((e as Error).message)}
    finally{busy=false}
  }
</script>

<div class="rule-groups">
  <header class="monitor-line justify-between">
    <span class="monitor-note num">{tr('正在记录','Recording')} {count} / {rules.length} {tr('项','events')}</span>
    {#if !inherited}<GlassButton plus label={tr('新建规则','New rule')} onclick={create} disabled={busy}/>{/if}
  </header>
  {#if error && !draft && !deleting}<div role="alert" class="monitor-error">{error}</div>{/if}
  {#each groups as section}
    {@const group=section.rules}
    {#if group.length}
      <section>
      <h3>{section.title}</h3>
      <div class="card overflow-hidden">
      {#each group as r (r.id)}
        {@const option=options.find(o=>o.key===r.metric)}
        {@const Icon=option?.icon??Activity}
        <div class="monitor-row rule-row">
          <div class="symbol"><Icon size={17}/></div>
          <div class="rule-main min-w-0">
            {#if inherited}<strong class="wrap-anywhere">{r.name}</strong>
            {:else}<button class="monitor-link text-left wrap-anywhere" onclick={()=>{close();draft={...r}}}>{r.name}</button>{/if}
            <p class="monitor-note">{option?.hint??r.metric} {binary(r.metric)?'':'≥ '+r.threshold+unit(r.metric)} · {instant(r.metric)?tr('单次事件','One-time event'):duration(r.duration_s)}
              {#if r.has_webhook} · Webhook{/if}
            </p>
          </div>
          <span class="tag" class:tag-crit={r.severity==='crit'} class:tag-warn={r.severity==='warn'}>
            {r.severity==='crit'?tr('严重','Critical'):tr('警告','Warning')}
          </span>
          <div class="flex items-center justify-end gap-1">
            <Toggle disabled={busy||inherited} checked={r.enabled} label={r.name} change={()=>apply({...r,enabled:!r.enabled})}/>
            {#if !inherited}
            <button class="icon-control" title={tr('编辑','Edit')+' '+r.name} onclick={()=>{close();draft={...r}}}><ChevronRight size={16}/></button>
            {#if !builtIn(r)}<button class="icon-control" title={i18n.t('common.delete')+' '+r.name} onclick={()=>{close();deleting=r}}><Trash2 size={15}/></button>{/if}
            {/if}
          </div>
        </div>
        {#if builtIn(r) && r.metric==='kernel_event' && kernelRules.length}
          <details class="journal">
            <summary>{tr('内核日志可用主机','Hosts with kernel logs')} · {coverage} / {monitored.length}</summary>
            {#each monitored as h (h.id)}
              {@const check=store.journalStatus[h.id]}
              <div class="monitor-line justify-between">
                <strong>{host(h.id)}</strong>
                <span>{!h.online?tr('主机离线','Offline'):!check?tr('等待下一次采集','Waiting for sample'):
                  check.status==='ok'?tr('正常','Available'):check.status==='gap'?tr('部分记录可能缺失','Possible gap'):tr('无法读取，请检查日志权限及依赖','Check journal permissions and dependencies')}
                  {check?' · '+when(check.checked):''}</span>
              </div>
            {:else}
              <p>{tr('当前范围内没有 Linux SSH 主机。','No Linux SSH hosts in scope.')}</p>
            {/each}
          </details>
        {/if}
      {/each}
      </div>
      </section>
    {/if}
  {/each}
</div>

{#if draft}
  <Modal {close} {busy} title={draft.id?tr('编辑规则','Edit rule'):tr('新建规则','New rule')}>
    <form onsubmit={e=>{e.preventDefault();if(draft)apply(draft)}}>
      <div class="monitor-body">
        <GlassField label={tr('规则名称','Rule name')} required maxLength={50} bind:value={draft.name}
          placeholder={tr('例如，训练节点内存不足','e.g. Low memory on trainer')}/>
        <div>
          <PreferenceMenu label={tr('监控项目','Signal')} disabled={builtIn(draft)} options={signals}
            value={draft.metric} onChange={v=>{
              if(!draft)return;
              draft.metric=v;
              if(v==='offline')draft.duration_s=Math.max(30,draft.duration_s);
              if(!binary(v))draft.threshold=v==='disk_latency'?100:90;
            }}/>
          {#if signal && signal.hint!==signal.title}<p class="monitor-note">{signal.hint}</p>{/if}
        </div>
        <Scope hostId={draft.host_id} severity={draft.severity} onchange={v=>{if(draft)draft.severity=v}} />
        {#if draft.metric==='kernel_event'}
          <p class="monitor-note">{tr('仅通过 Linux SSH 读取，需 Python 3、journalctl 和内核日志读取权限。首次采集建立基线，后续从最近 256 条记录中筛选 15 分钟内的新故障，仅保留类型、时间和数量。','Linux SSH requires Python 3, journalctl and access to the kernel journal. After a baseline, check the latest 256 entries for new faults within 15 minutes. Only category, time and count are retained.')}</p>
        {/if}
        {#if !instant(draft.metric)}
        <div class:pair={!binary(draft.metric)}>
          {#if !binary(draft.metric)}
            <GlassField label={tr('阈值 ≥','Threshold ≥')+' ('+unit(draft.metric).trim()+')'}
              type="number" min={0} step={0.1} max={draft.metric==='gpu_temp_c'?150:draft.metric==='disk_latency'?60000:100}
              required bind:value={draft.threshold}/>
          {/if}
          <GlassField label={tr('持续时间（秒）','Duration (seconds)')} type="number"
            min={draft.metric==='offline'?30:0} max={604800} required bind:value={draft.duration_s}/>
        </div>
        {/if}
        <div class="monitor-switches">
          <Toggle showLabel checked={draft.enabled} label={tr('启用这条规则','Enable this rule')}
            change={()=>{if(draft)draft.enabled=!draft.enabled}} />
          {#if draft.has_webhook}
            <Toggle showLabel checked={clearWebhook} label={tr('移除原规则单独绑定的 Webhook','Remove legacy rule webhook')}
              change={()=>clearWebhook=!clearWebhook}/>
          {/if}
        </div>
        <p class="monitor-note">{instant(draft.metric)?tr('发生时记录一次，保留在事件历史中。','Recorded once in history, with no recovery needed.'):tr('连续两次采集正常后标记恢复。','Resolves after two normal samples.')}</p>
      </div>
      {#if error}<p class="monitor-error" role="alert">{error}</p>{/if}
      <footer>
        <GlassButton label={i18n.t('common.cancel')} onclick={close} disabled={busy}/>
        <GlassButton type="submit" tone="accent" label={i18n.t('common.save')} disabled={busy||!draft.name.trim()}/>
      </footer>
    </form>
  </Modal>
{:else if deleting}
  <Modal {close} {busy} title={tr('删除规则','Delete rule')}>
    <p class="monitor-body">{deleting.name}</p>
    {#if error}<p class="monitor-error" role="alert">{error}</p>{/if}
    <footer>
      <GlassButton label={i18n.t('common.cancel')} disabled={busy} onclick={close}/>
      <GlassButton tone="danger" label={i18n.t('common.delete')} disabled={busy} onclick={()=>deleting && apply(deleting,true)}/>
    </footer>
  </Modal>
{/if}
<style>
  .rule-groups{display:grid;gap:16px;grid-template-columns:minmax(0,1fr)}
  .rule-groups h3{font-weight:600;font-size:14px;padding:0 4px 7px}
  .rule-groups header{padding-inline:4px 9px;margin-bottom:-9px}
  .rule-row{font-size:13px;padding-block:10px}
  .rule-row .tag{background:transparent}

  .journal{padding:0 var(--panel-inset) 14px;color:var(--ink-muted);font-size:12px}
  .journal summary{cursor:pointer;color:var(--nav-active)}
  .journal .monitor-line,.journal p{margin-top:8px}
  .rule-main{flex:1}
  .symbol {display:grid;place-items:center;width:32px;height:32px;border-radius:50%;background:var(--glass-track);color:var(--ink-secondary)}
  .rule-row>div:last-child{min-width:38px}
  @container workspace (width >= 40rem) {
    .rule-row>div:last-child{justify-content:flex-start}
  }
  @container workspace (width < 40rem){
    .symbol{display:none}
    .rule-row{display:grid;grid-template-columns:1fr auto auto;gap:5px !important}
    .rule-main{grid-column:1/-1}
    .rule-row>div:last-child{width:auto}
  }
</style>
