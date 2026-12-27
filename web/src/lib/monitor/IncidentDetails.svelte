<script lang="ts">
  import { store } from '../store.svelte';
  import type { AlertEvent } from '../types';
  import { elapsed, explain, host, request, tr, when } from './common';
  import Modal from './Modal.svelte';
  import GlassButton from '../liquid-glass/GlassButton.svelte';

  let {event,close}:{event:AlertEvent;close:()=>void}=$props();
  let confirm=$state(false), busy=$state(false), error=$state('');
  const metric=$derived(store.alertRules.find(r=>r.id===event.rule_id)?.metric);
  const active=$derived(store.activeAlerts.some(e=>e.id===event.id));
  const journal=$derived(store.journalStatus[event.host_id]);
  const related=$derived([...store.alertEvents.filter(e=>e.host_id===event.host_id && e.id!==event.id &&
    Math.abs(e.ts-event.ts)<=900),event].sort((a,b)=>a.ts-b.ts||a.id-b.id));
  const hint=$derived.by(()=>{
    switch(metric){
      case 'hardware_fault': return tr('打开该主机的「硬件与驱动」，核对变更时间线、原驱动和设备连接。','Check the timeline, previous driver and device connections in Hardware & drivers for this host.');
      case 'offline': return tr('先核对网络和 SSH 或 Agent 的响应，再查看管理口的电源状态。主机失联时，供电状态和故障原因仍需确认。','Check networking and SSH or agent access. Verify power independently through the management controller.');
      case 'reboot': return tr('核对计划重启记录，检查上次启动末尾的内核事件及本次未启动的服务。','Check planned maintenance, the previous boot’s kernel events and services that failed to start.');
      case 'kernel_event': return tr('按事件时间核对主机上的内核日志。这里只有故障摘要，日志停止更新或重启可能导致部分记录缺失。','Check the kernel journal at this time. This is a summary. Interruptions and reboots may leave gaps.');
      case 'root_readonly': case 'disk_latency': return tr('检查对应设备的 I/O 错误、文件系统日志和磁盘健康。高延迟本身无法确认硬盘损坏。','Review device I/O errors, filesystem events and drive health. High latency alone cannot establish drive failure.');
      case 'gpu_missing': return tr('核对 UUID、驱动和 NVML 状态。设备不可见可能由驱动、硬件或设备配置变化造成。','Check the GPU UUID, driver and NVML. Device visibility can change with driver, hardware or configuration issues.');
      case 'gpu_driver': return tr('在「硬件与驱动」核对内核驱动和默认 NVML 版本。兼容库可继续采集，默认 NVML 连续两次正常读取显卡后才解除告警。','Check driver and NVML versions in Hardware & drivers. Fallback keeps monitoring active. Two successful samples from the default library clear this warning.');
      case 'docker_exit': case 'docker_restarting': case 'docker_unhealthy': return tr('检查容器的退出状态、近期日志和健康检查，核对是否有计划内操作。','Check container logs, exit state, health checks and any planned changes.');
      default: return '';
    }
  });

  async function retire(){
    if(!confirm){confirm=true;return}
    busy=true;
    try{
      await request('alerts/events/'+event.id+'/retire-gpu','POST',{});
      await store.fetchAlerts();
      close();
    }catch(e){error=explain((e as Error).message)}
    finally{busy=false}
  }
</script>

<Modal title={tr('事件详情','Event details')} {busy} {close}>
  <div class="monitor-body">
    <div>
      <div class="monitor-line"><strong>{host(event.host_id)}</strong><span class="monitor-note">{when(event.ts)}</span></div>
      <h3>{event.rule_name}</h3>
      <p>{event.subject && !event.message.includes(event.subject)?event.subject+' · ':''}{event.message}</p>
      {#if event.severity==='resolved' && event.started_at}
        <p class="monitor-note">{tr('持续','Duration')} {elapsed(event.ts-event.started_at)}</p>
      {/if}
    </div>
    {#if hint}<p class="advice">{hint}</p>{/if}
    <section>
      <strong>{tr('同一主机前后 15 分钟','Same host within ±15 min')}</strong>
      <p class="monitor-note">{tr('来自最近 100 条事件，按发生时间排列。','From the last 100 events, in chronological order.')}</p>
      <ol>
        {#each related as e (e.id)}
          <li class:current={e.id===event.id}>
            <time class="num">{when(e.ts)}</time>
            <div>{e.rule_name}<p class="monitor-note">{e.message}</p></div>
          </li>
        {/each}
      </ol>
      {#if journal}
        <p class="monitor-note">{tr('最近一次内核日志检查','Last kernel log check')} · {when(journal.checked)} ·
          {journal.status==='ok'?tr('可读','Readable'):journal.status==='gap'?tr('可能有遗漏','Possible gap'):tr('不可读','Unavailable')}</p>
      {/if}
    </section>
    {#if confirm}
      <p role="alert">{tr('仅在确认显卡已拆除或更换时移出监控清单。历史记录会保留，不会发送恢复通知。再次识别到这张卡时自动恢复监控。','Remove this GPU only after a planned removal or replacement. History is kept and no recovery is sent. Monitoring resumes if the same GPU returns.')}</p>
    {/if}
    {#if error}<p class="monitor-error" role="alert">{error}</p>{/if}
  </div>
  <footer>
    {#if active && metric==='gpu_missing'}
      <GlassButton tone={confirm?'danger':'clear'} disabled={busy} onclick={retire} label={confirm?tr('确认移出','Confirm removal'):tr('显卡已更换','GPU replaced')}/>
    {/if}
    <GlassButton disabled={busy} onclick={close} label={tr('关闭','Close')}/>
  </footer>
</Modal>

<style>
  .monitor-body{overflow-wrap:anywhere;line-height:1.6}
  h3{margin:8px 0 2px;font-size:16px;font-weight:600}
  .advice{background:var(--glass-track);border-radius:10px;padding:12px;color:var(--ink-secondary)}
  li{display:grid;grid-template-columns:auto minmax(0,1fr);gap:12px;padding:9px 0;border-bottom:1px solid var(--border)}
  time{font-size:12px;color:var(--ink-muted)}
  .current,.current time{color:var(--nav-active)}
</style>
