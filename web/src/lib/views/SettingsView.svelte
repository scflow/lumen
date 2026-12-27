<script lang="ts">
  import { ChevronRight, Languages, Monitor, RefreshCw, SlidersHorizontal, SunMoon, Settings2, History, Send } from 'lucide-svelte';
  import NotificationIcon from '../components/NotificationIcon.svelte';
  import { i18n } from '../i18n.svelte';
  import { store, ZOOM_STEPS } from '../store.svelte';
  import { KeyRound } from 'lucide-svelte';
  import { session } from '../session.svelte';
  import Credentials from '../components/Credentials.svelte';
  import UpdateDialog from '../components/UpdateDialog.svelte';
  import ProfilePicker from '../monitor/ProfilePicker.svelte';
  import PreferenceMenu from '../monitor/PreferenceMenu.svelte';
  import { tr } from '../monitor/common';
  import '../monitor/monitor.css';

  const themes = $derived([
    { value: 'system', label: i18n.t('settings.system') },
    { value: 'light', label: i18n.t('settings.light') },
    { value: 'dark', label: i18n.t('settings.dark') },
  ] as const);
  const languages = [
    { value: 'zh', label: '简体中文' },
    { value: 'en', label: 'English' },
  ] as const;
  const zooms=$derived(Array.from(new Set([...ZOOM_STEPS,store.zoom])).sort((a,b)=>a-b)
    .map(z=>({value:String(z),label:Math.round(z*100)+'%'})));
  const section=$derived(store.settingsSection);
  const defaults=$derived(store.alertRules.filter(r=>r.host_id==='*'));
  const enabled=$derived(defaults.filter(r=>r.enabled).length);
  let changing = $state(false);
  let updated = $state(false);
</script>

<div class="monitor preferences">
  {#if section!=='general' && store.alertError}
    <div role="alert" class="monitor-error">
      {tr('告警数据加载失败', 'Could not load alerts')}
      <button class="btn-ghost" onclick={() => store.fetchAlerts()}>{tr('重试', 'Retry')}</button>
    </div>
  {:else if section==='general'}
      {#if session.current?.enabled}
        <section class="card">
          <div class="preference">
            <span class="label"><KeyRound size={16}/>admin</span>
            <button class="btn-ghost" aria-expanded={changing} onclick={() => { changing = !changing; updated = false; }}>
              {changing ? tr('取消','Cancel') : tr('修改密码','Change password')}
            </button>
          </div>
          {#if changing}
            <div class="max-w-sm px-[var(--panel-inset)] pb-5">
              <p class="monitor-note mb-3">{tr('修改后，其他设备需要重新登录。','Other devices will need to sign in again.')}</p>
              <Credentials mode="password" onChanged={() => { changing = false; updated = true; }} />
            </div>
          {:else if updated}
            <p role="status" class="px-[var(--panel-inset)] pb-4 text-[var(--ok)]">{tr('密码已修改。','Your password has been changed.')}</p>
          {/if}
        </section>
      {/if}
      <section class="card">
        <header class="card-header">
          <div class="monitor-line">
            <Settings2 size={17} class="text-[var(--accent)]"/>
            <h2>{i18n.t('settings.general')}</h2>
          </div>
        </header>
        <div class="preference">
          <span class="label"><SunMoon size={16} />{i18n.t('settings.appearance')}</span>
          <PreferenceMenu labelHidden label={i18n.t('settings.appearance')} options={themes}
            value={store.themeMode} onChange={value => store.setTheme(value)} />
        </div>
        <div class="preference">
          <span class="label"><Languages size={16} />{i18n.t('settings.language')}</span>
          <PreferenceMenu labelHidden label={i18n.t('settings.language')} options={languages}
            value={i18n.lang} onChange={value => i18n.setLanguage(value)} />
        </div>
        {#if store.desktopZoomSupported}
          <div class="preference">
            <span class="label"><Monitor size={16} />{i18n.t('settings.zoom')}</span>
            <PreferenceMenu labelHidden label={i18n.t('settings.zoom')} options={zooms}
              value={String(store.zoom)} onChange={value=>store.setZoom(Number(value),false)}/>
          </div>
        {/if}
      </section>
      <section class="card">
        <div class="preference">
          <span class="label"><RefreshCw size={16} />
            <span>{tr('软件更新','Software update')}<span class="monitor-note block num">Lumen v{store.version}</span></span>
          </span>
          <UpdateDialog />
        </div>
      </section>

      <section class="card overflow-hidden">
        <header class="card-header">
          <div class="monitor-line">
            <NotificationIcon/>
            <h2>{tr('告警与通知','Alerts & notifications')}</h2>
          </div>
        </header>
        <button class="preference link" onclick={()=>store.showSettings('rules')}>
          <SlidersHorizontal size={16}/>
          <span class="grow">{i18n.t('alerts.rules')}
            <span class="monitor-note block">{tr('设置要记录的事件和触发条件','Choose events and thresholds to record')}</span>
          </span>
          {#if !store.alertError}
            <span class="monitor-note num">{enabled} / {defaults.length} {tr('项默认启用','enabled by default')}</span>
          {/if}
          <ChevronRight size={16}/>
        </button>
        <button class="preference link" onclick={()=>store.showSettings('notifications')}>
          <Send size={16}/>
          <span class="grow">{tr('通知','Notifications')}
            <span class="monitor-note block">{tr('选择需要推送的事件，管理渠道和发送记录','Manage delivery, channels and delivery history')}</span>
          </span>
          <ChevronRight size={16}/>
        </button>
        <button class="preference link" onclick={()=>store.showAlerts('events')}>
          <History size={16}/>
          <span class="grow">{tr('告警事件','Incidents')}
            <span class="monitor-note block">{tr('查看当前告警和历史记录','View active alerts and history')}</span>
          </span>
          {#if store.activeAlerts.length}
            <span class="tag num" class:tag-crit={store.hasCriticalAlerts} class:tag-warn={!store.hasCriticalAlerts}>{store.activeAlerts.length}</span>
          {/if}
          <ChevronRight size={16}/>
        </button>
      </section>
  {:else}
    {#key section==='rules'}
      <ProfilePicker section={section==='rules'?'rules':'notifications'}/>
    {/key}
    {#if section==='rules'}
      {#await import('../monitor/Rules.svelte') then {default: Rules}}
        {#key store.monitorHost + ':' + store.monitorOwner('rules')}<Rules />{/key}
      {/await}
    {:else}
      {#await import('../monitor/Channels.svelte') then {default: Channels}}
        {#key store.monitorHost + ':' + store.monitorOwner('notifications')}<Channels />{/key}
      {/await}
    {/if}
  {/if}
</div>

<style>
  .preferences {max-width:920px;margin:0 auto;display:grid;grid-template-columns:minmax(0,1fr);gap:var(--app-gutter)}
  .preference,.label{display:flex;align-items:center;gap:11px}
  .label{font-weight:500}
  .preference{flex-wrap:wrap;justify-content:space-between;padding:11px var(--panel-inset);min-height:56px}
  .preference + .preference{border-top:1px solid var(--border)}
  .link{width:100%;cursor:pointer;text-align:left;flex-wrap:nowrap;font-weight:500}
  .link:hover{background:var(--surface-muted)}
  .label :global(svg), .link :global(svg){flex:none;color:var(--ink-muted)}
  .link .monitor-note{font-weight:400;margin-top:3px}
  @container workspace (width<34rem){.link>.monitor-note{display:none}}
</style>
