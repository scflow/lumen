<script lang="ts">
  import { Layers, Server } from 'lucide-svelte';
  import { store } from '../store.svelte';
  import PreferenceMenu from './PreferenceMenu.svelte';
  import { host, request, tr } from './common';
  let {section}:{section:'rules'|'notifications'}=$props();
  let busy=$state(false);
  let error=$state(false);
  const id=$derived(store.monitorHost);
  const system=$derived(id==='*');
  const saved=$derived(store.monitorProfiles.find(p=>p.section===section && p.host_id===id));
  const custom=$derived(!!saved?.custom);
  const options=$derived([
    {value:'*',label:tr('系统默认','System defaults')},
    ...store.fleet.map(h=>({value:h.id,label:host(h.id)+(store.monitorOwner(section,h.id)!=='*'?tr(' · 自定义',' · Custom'):'')})),
  ]);
  const modes=$derived([
    {value:'inherit',label:tr('跟随系统','Use system')},
    {value:'custom',label:tr('自定义','Custom')}
  ] as const);
  const hint=$derived(system?
    tr('应用于所有跟随系统的主机。','Applies to hosts using system defaults.'):
    custom?tr('只影响这台主机。切回跟随系统后保留自定义配置。','Changes apply to this host only. Your settings are kept when you switch back.'):
    saved?tr('已跟随系统。选择自定义可恢复之前的配置。','Using system defaults. Choose Custom to restore your saved settings.'):
    tr('选择自定义可单独设置这台主机。','Choose Custom to edit settings just for this host.'));

  async function switchMode(mode:string){
    if(busy||system||custom===(mode==='custom'))return;
    busy=true;error=false;
    try {
      await request('alerts/profiles','POST',{host_id:id,section,custom:mode==='custom'});
      await store.fetchAlerts();
      error=store.alertError;
    }catch{error=true}
    finally{busy=false}
  }
</script>

<section class="card profiles" aria-busy={busy} aria-label={tr('配置范围','Scope')}>
  <div class="scope-name">
    {#if system}<Layers size={17}/>{:else}<Server size={17}/>{/if}
    <div class="min-w-0">
      <strong class="block truncate">{system?tr('系统默认','System defaults'):host(id)}</strong>
      <p class="monitor-note">{hint}</p>
    </div>
  </div>
  <div class="picker">
    <PreferenceMenu label={tr('配置范围','Scope')} labelHidden {options} value={id} disabled={busy}
      onChange={v=>{error=false;store.setMonitorHost(v)}}/>
  </div>
  {#if !system}
    <PreferenceMenu labelHidden disabled={busy} label={tr('配置方式','Configuration mode')} options={modes} value={custom?'custom':'inherit'} onChange={switchMode}/>
  {/if}
  {#if error}
    <span class="text-[var(--crit)]" role="alert">{tr('配置切换失败，请刷新后重试。','Could not switch settings. Refresh and try again.')}</span>
  {/if}
</section>

<style>
  .profiles{display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:10px;padding:13px var(--panel-inset)}
  .scope-name{flex:1;display:flex;min-width:0;gap:12px;align-items:center}
  .scope-name :global(svg){color:var(--ink-muted);flex:none}
  .picker{max-width:100%;display:none}
  :global(.rail-hidden) .picker{display:block}
  :global(.rail-hidden) .scope-name{display:none}
  @media(width < 48rem){.picker{display:block}.scope-name{display:none}}
  @container workspace (width < 34rem){.scope-name{flex:1 1 100%}}
</style>
