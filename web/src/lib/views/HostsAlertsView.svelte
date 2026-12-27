<script lang="ts">
  import { CircleCheck, Loader2, Plug, Server, SlidersHorizontal, Trash2 } from 'lucide-svelte';
  import NotificationIcon from '../components/NotificationIcon.svelte';
  import GlassButton from '../liquid-glass/GlassButton.svelte';
  import GlassFilter from '../liquid-glass/GlassFilter.svelte';
  import GlassSegments from '../liquid-glass/GlassSegments.svelte';
  import { i18n } from '../i18n.svelte';
  import { store } from '../store.svelte';
  import type { AlertEvent, HostTestResult } from '../types';
  import { host, tr, when, request, elapsed } from '../monitor/common';
  import Modal from '../monitor/Modal.svelte';
  import IncidentDetails from '../monitor/IncidentDetails.svelte';
  import '../monitor/monitor.css';

  const scopes = $derived([
    {value:'all', label:tr('全部','All')},
    {value:'issues', label:tr('仅看异常','Issues only')},
  ] as const);
  const periods = $derived([
    {value:'active', label:i18n.t('alerts.active')},
    {value:'history', label:tr('最近 100 条','Latest 100')},
  ] as const);

  let filter = $state('');
  let onlyIssues = $state(false);
  let history = $state(false);
  let details = $state<AlertEvent|null>(null);
  let query = $state('');
  let removing = $state('');
  let busy = $state(false);
  let error = $state('');
  let testing = $state<Record<string, boolean>>({});
  let feedback = $state<Record<string, HostTestResult>>({});
  let records = $derived(Object.fromEntries(store.hostRecords.map(r => [r.id, r])));
  let online = $derived(store.fleet.filter(h=>h.online).length);
  let trouble = $derived(new Set(store.activeAlerts.map(ev=>ev.host_id)));
  let disconnected = $derived(new Set(store.activeAlerts.filter(ev=>ev.subject==='SSH'||ev.subject==='Agent').map(ev=>ev.host_id)));
  let hosts = $derived(store.fleet.filter(h=>(!onlyIssues || !h.online || h.collection_issues?.length || trouble.has(h.id)) &&
    [h.name,h.id,host(h.id),h.os_name,records[h.id]?.address].join(' ').toLowerCase().includes(filter.trim().toLowerCase())));
  let events = $derived((history ? store.alertEvents : store.activeAlerts).filter(e=>
    [e.rule_name,e.message,e.subject,host(e.host_id)].join(' ').toLowerCase().includes(query.trim().toLowerCase())));

  async function retest(id:string) {
    const rec=records[id];
    testing[id]=true;
    delete feedback[id];
    try { feedback[id]=await request<HostTestResult>('hosts/test','POST',{address:rec.address,ssh_key_path:rec.ssh_key_path}) }
    catch {error=tr('连接测试失败','Connection test failed')}
    finally { testing[id]=false }
  }
  async function remove() {
    busy=true;
    try {
      await request('hosts/'+encodeURIComponent(removing),'DELETE');
      await Promise.all([store.fetchFleet(),store.fetchHostRecords(),store.fetchAlerts()]);
      removing='';
    } catch {error=tr('移除主机失败','Failed to remove host');removing=''}
    finally { busy=false }
  }
  function inspect(id:string) {store.setHost(id);store.setTab('overview')}
</script>

{#snippet meter(value:number|null)}
  <div class="meter num"><span>{value==null?'—':Math.round(value)+'%'}</span>
    <i><b style:width={(value??0)+'%'} style:background={(value??0)>=90?'var(--warn-dot)':undefined}></b></i>
  </div>
{/snippet}
<div class="monitor">
  {#if store.alertError || error}
    <div role="alert" class="monitor-error">{error || tr('告警数据加载失败','Could not load alerts')}
      <button class="btn-ghost" onclick={()=>{error='';store.fetchAlerts()}}>{tr('重试','Retry')}</button>
    </div>
  {/if}
  {#if store.alertSection==='fleet'}
    <section class="card overflow-hidden">
      <header class="card-header">
        <div class="monitor-line">
          <Server size={17} class="text-[var(--accent)]"/>
          <h2>{i18n.t('hosts.title')}</h2>
          <span class="tag tag-neutral num">{online} / {store.fleet.length} {i18n.t('status.online')}</span>
        </div>
        <div class="monitor-line fleet-controls">
          <GlassSegments label={tr('主机状态','Host status')} value={onlyIssues?'issues':'all'}
            options={scopes} size="sm" onChange={v=>onlyIssues=v==='issues'} />
          <div class="panel-search">
            <GlassFilter label={tr('搜索主机','Search hosts')} bind:value={filter} />
          </div>
          <div class="flex items-center gap-2 fleet-buttons">
            <GlassButton label={store.sshAutoSync ? tr('SSH 自动同步','SSH auto-sync') : tr('导入 SSH','Import SSH')} onclick={button=>store.openAddHost('config',button)} />
            <GlassButton plus label={i18n.t('hosts.add_btn')} onclick={button=>store.openAddHost('ssh',button)} />
          </div>
        </div>
      </header>
      <div class="fleet-list">
        <div class="fleet-row monitor-head">
          <span>{tr('主机 / 系统','Host / OS')}</span><span>{tr('状态','Status')}</span><span>CPU</span>
          <span>{i18n.t('overview.memory')}</span><span>GPU</span><span class="contact">{tr('最近联系','Last contact')}</span><span></span>
        </div>
        {#each hosts as h (h.id)}
          {@const fb=feedback[h.id]}
          {@const warning=h.online && i18n.collectionIssues(h.collection_issues,h.gpu_fallback_kind)}
          <div class="fleet-row monitor-row">
            <div class="min-w-0">
              <div class="monitor-line">
                <button class="monitor-link truncate" onclick={()=>inspect(h.id)}>{host(h.id)}</button>
                <span class="tag tag-neutral uppercase">{store.syncedIds.includes(h.id) ? tr('SSH 同步','SSH sync') : h.mode}</span>
              </div>
              <p class="monitor-note truncate" title={records[h.id]?.address??h.os_name}>{h.os_name}</p>
            </div>
            <div class="flex flex-wrap gap-x-2 items-center">
              <span class="flex items-center gap-1.5"><i class="status-dot" class:connected={h.online} class:offline={!h.online}></i>
                {i18n.t(h.online?'status.online':(h.last_seen_ms||disconnected.has(h.id))?'status.offline':'status.waiting')}</span>
              {#if trouble.has(h.id)}
                <button class="text-left text-xs text-[var(--warn)] cursor-pointer" onclick={()=>{query=host(h.id);history=false;store.showAlerts('events')}}>
                  {warning || tr('有告警','Alert')}
                </button>
              {:else if warning}
                <span class="text-xs text-[var(--warn)]">{warning}</span>
              {/if}
            </div>
            <div class="stat"><small>CPU</small>{@render meter(h.online?h.cpu_pct:null)}</div>
            <div class="stat"><small>{i18n.t('overview.memory')}</small>{@render meter(h.online?h.mem_pct:null)}</div>
            <div class="stat num"><small>GPU</small>{h.online && h.gpu_count ? h.gpu_count : '—'}</div>
            <div class="monitor-note num contact" title={h.last_seen_ms?when(h.last_seen_ms/1000):''}>
              {h.last_seen_ms?(h.online?new Date(h.last_seen_ms).toLocaleTimeString('en-GB'):when(h.last_seen_ms/1000)):'—'}
            </div>
            <div class="actions monitor-line justify-end !gap-1">
              <button class="icon-control" title={tr('告警与通知','Alerts & notifications')+' '+host(h.id)}
                onclick={()=>store.showSettings('rules',h.id)}><SlidersHorizontal size={15}/></button>
              {#if h.mode==='ssh' && records[h.id]?.address}
                <button class="icon-control px-2 text-xs" disabled={testing[h.id]} onclick={()=>retest(h.id)}
                  aria-label={i18n.t('hosts.test')+' '+host(h.id)} title={i18n.t('hosts.test')}>
                  {#if testing[h.id]}<Loader2 size={14} class="animate-spin"/>{:else}<Plug size={14}/>{/if}
                  <span>{tr('测试','Test')}</span>
                </button>
              {/if}
              {#if h.id!=='local' && !store.syncedIds.includes(h.id)}
                <button class="icon-control" title={i18n.t('common.delete')+' '+h.name} onclick={()=>removing=h.id}><Trash2 size={15}/></button>
              {/if}
            </div>
            {#if fb}
              <p class="monitor-note col-span-full wrap-anywhere" role="status" style:color={fb.ok?'var(--ok)':'var(--crit)'}>
                {fb.ok ? i18n.t('hosts.test_ok')+' · '+fb.latency_ms+' ms · '+(fb.detail??'') : i18n.t('hosts.test_fail')+' '+(fb.error??'')}
              </p>
            {/if}
          </div>
        {:else}<p class="monitor-empty">{tr('没有符合条件的主机','No matching hosts')}</p>{/each}
      </div>
    </section>
  {:else}
    <section class="card overflow-hidden">
      <header class="card-header">
        <div class="monitor-line">
          <NotificationIcon />
          <h2>{tr('告警事件','Incidents')}</h2>
          <span class="tag num" class:tag-crit={store.hasCriticalAlerts}
            class:tag-warn={store.activeAlerts.length > 0 && !store.hasCriticalAlerts}
            class:tag-neutral={!store.activeAlerts.length}>{store.activeAlerts.length}</span>
        </div>
        <div class="monitor-line event-controls">
          <GlassButton label={i18n.t('alerts.rules')} onclick={()=>store.showSettings('rules')}/>
          <GlassSegments label={tr('事件范围','Event history')} value={history?'history':'active'}
            options={periods} size="sm" onChange={v=>history=v==='history'} />
          <div class="panel-search"><GlassFilter label={tr('搜索事件','Search incidents')} bind:value={query}/></div>
        </div>
      </header>
      {#each events as e (e.id)}
        <div class="monitor-row event">
          <span class="tag" class:tag-ok={e.severity==='resolved'} class:tag-warn={e.severity==='warn'} class:tag-crit={e.severity==='crit'}>
            {e.severity==='resolved'?tr('已恢复','Resolved'):e.severity==='warn'?tr('警告','Warning'):tr('严重','Critical')}
          </span>
          <div class="min-w-0 flex-1 wrap-anywhere">
            <button class="monitor-link text-left" onclick={()=>details=e}>{e.rule_name}</button>
            {#if e.one_shot}<span class="monitor-note ml-2">{tr('单次事件','One-time event')}</span>{/if}
            <button class="monitor-link ml-2 !text-[var(--accent)]" disabled={!store.fleet.some(h=>h.id===e.host_id)} onclick={()=>inspect(e.host_id)}>{host(e.host_id)}</button>
            <p class="monitor-note">{e.subject && !e.message.includes(e.subject)?e.subject+' · ':''}{e.message}</p>
          </div>
          <div class="monitor-note num text-right">
            {when(e.ts)}
            {#if e.severity==='resolved' && e.started_at}<p>{tr('持续','Duration')} {elapsed(e.ts-e.started_at)}</p>{/if}
            <button class="monitor-link !text-[var(--nav-active)]" onclick={()=>details=e}>{tr('查看详情','Details')}</button>
          </div>
        </div>
      {:else}
        <div class="monitor-empty">
          <CircleCheck size={26} class="text-[var(--ok)]"/>
          <strong>{query?tr('没有匹配的事件','No matching events'):history?tr('暂无历史记录','No events yet'):tr('当前没有告警','No active alerts')}</strong>
        </div>
      {/each}
    </section>
  {/if}
  {#if details}
    <IncidentDetails event={details} close={()=>details=null}/>
  {/if}
  {#if removing}
    <Modal title={tr('移除主机','Remove host')} {busy} close={()=>removing=''}>
      <p class="monitor-body">{tr('停止监控并移除','Stop monitoring and remove')} {host(removing)}?</p>
      <footer>
        <GlassButton label={i18n.t('common.cancel')} disabled={busy} onclick={()=>removing=''} />
        <GlassButton tone="danger" label={i18n.t('common.delete')} disabled={busy} onclick={remove} />
      </footer>
    </Modal>
  {/if}
</div>

<style>
  .fleet-controls,.event-controls{gap:12px}
  .fleet-controls .panel-search,.event-controls .panel-search{flex:1 1 12rem;max-width:16rem}
  .fleet-list{container:fleet / inline-size}
  @container workspace (width < 56rem){
    .fleet-controls{width:100%}
    .fleet-controls .panel-search{max-width:none;flex-basis:9rem;min-width:min(100%,9rem)}
  }
  @container workspace (width < 39rem){
    .fleet-controls{display:grid;grid-template-columns:auto minmax(0,1fr)}
    .fleet-controls .panel-search{min-width:0}
    .fleet-buttons{grid-column:1/-1;justify-content:end}
    .event-controls{width:100%}
    .event-controls .panel-search{max-width:none;min-width:110px;flex-basis:110px}
  }
  .fleet-row{display:grid;align-items:center;gap:8px 20px;grid-template-columns:minmax(150px,1.5fr) minmax(110px,1fr) repeat(2,minmax(90px,1fr)) 42px 86px 136px}
  .fleet-row .stat{display:flex;align-items:center;gap:5px}
  .stat small{display:none}
  .meter{display:flex;align-items:center;gap:12px;width:100%;font-size:13px}
  .meter span{min-width:34px}
  .meter i{height:4px;background:var(--border);width:min(100%,96px);border-radius:4px;overflow:hidden}
  .meter b{display:block; height:100%;background:var(--chart-1);border-radius:4px}
  .stat:nth-child(4) .meter b{background:var(--chart-2)}
  .event{display:flex;gap:12px;align-items:baseline}
  @container fleet (width < 55rem) {
    .fleet-row{grid-template-columns:minmax(125px,1.5fr) minmax(92px,1fr) 54px 54px 36px 108px;gap:8px}
    .meter i,.contact,.actions span{display:none}
  }
  @container fleet (width < 36rem) {
    .fleet-row{grid-template-columns:1fr 1fr auto;gap:8px}
    .monitor-head{display:none}
    .stat{grid-row:2}
    .stat small{display:inline;flex:none;white-space:nowrap;color:var(--ink-muted)}
    .meter{width:auto}
    .actions{grid-column:3;grid-row:1}
  }
  @container workspace (width < 36rem){.event{flex-wrap:wrap}.event>div:last-child{width:100%;text-align:left}}
</style>
