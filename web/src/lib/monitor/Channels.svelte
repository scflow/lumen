<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { ChevronRight, ListChecks, CheckCircle2, CircleAlert, MessagesSquare, Pencil, History, RefreshCw, Send, ShieldCheck, Trash2, Webhook } from 'lucide-svelte';
  import { store } from '../store.svelte';
  import { i18n } from '../i18n.svelte';
  import { tr, host, when, request, explain } from './common';
  import GlassButton from '../liquid-glass/GlassButton.svelte';
  import GlassField from '../liquid-glass/GlassField.svelte';
  import PreferenceMenu from './PreferenceMenu.svelte';
  import Scope from './Scope.svelte';
  import Modal from './Modal.svelte';
  import Toggle from './Toggle.svelte';
  import NotificationIcon from '../components/NotificationIcon.svelte';
  import ChannelGuide from './ChannelGuide.svelte';

  type Kind='feishu'|'telegram'|'webhook';
  type Channel={id:string;kind:Kind;name:string;chat_id:string;thread_id?:number|null;signed:boolean;enabled:boolean;resolved:boolean;remind?:boolean;critical_only:boolean;host_id:string};
  type Receipt={id:number;channel_id:string;name:string;title:string;result:string;ts:number;hosts?:string[]};
  type Chat={id:string;type:string;name?:string|null;thread_id?:number|null};
  type Config={mutes?:{host_id:string;key:string}[];channels:Channel[];log:Receipt[];protected:boolean;retrying?:number};
  const providers=$derived({
    feishu:{icon:MessagesSquare,label:tr('飞书','Feishu'),description:tr('通过群机器人接收告警卡片','Send alert cards to a group bot')},
    telegram:{icon:Send,label:'Telegram',description:tr('发送到私聊、群组或指定话题','Send to a chat, group or topic')},
    webhook:{icon:Webhook,label:'Webhook',description:tr('连接 n8n 或自建接收服务','Connect n8n or your own service')}
  });
  let config=$state<Config>({channels:[],log:[],protected:false});
  let ready=$state(false);
  let draft=$state<Channel|null>(null);
  let deleting=$state<Channel|null>(null);
  let endpoint=$state(''),secret=$state('');
  let chats=$state<Chat[]|null>(null);
  let phase=$state<1|2|3>(1);
  const tokenFormat = /^\d+:[a-zA-Z0-9_-]{16,}$/;
  let manual=$state(false);
  let formBody=$state<HTMLDivElement>();
  const steps=$derived([tr('连接渠道','Connect'),tr('通知范围','Preferences'),tr('发送测试','Test')]);
  const selected=$derived(chats?.find(c=>c.id===draft?.chat_id && c.thread_id==draft?.thread_id));
  const owner=$derived(store.monitorOwner('notifications'));
  const inherited=$derived(owner!==store.monitorHost);
  const channels=$derived(config.channels.filter(c=>c.host_id===owner));
  const muted=$derived(new Set((config.mutes??[]).filter(m=>m.host_id===owner).map(m=>m.key)));
  const allowed=$derived(!muted.has('*'));
  const activeRules=$derived(store.alertRules.filter(r=>r.host_id===store.monitorOwner('rules') && r.enabled));
  const wanted=(id:string)=>!muted.has(id.split('@')[0]);
  const enabledChannels=$derived(channels.filter(c=>c.enabled).length);
  function toggleDelivery(enabled:boolean,rule_id?:string){
    if(inherited||!ready||loadError)return;
    return act('delivery',async()=>{
      await request('notifications/delivery','POST',{host_id:owner,rule_id,enabled});
      await refresh();
    });
  }
  const hasSecret=$derived(channels.some(c=>c.id===draft?.id && c.signed));
  let busy=$state('');
  let result=$state(''),error=$state(''),loadError=$state(false);
  let logFilter=$state('');
  const receipts=$derived(config.log.filter(row=>store.monitorHost==='*'||row.hosts?.includes(store.monitorHost)||
    (!row.hosts?.length && channels.some(c=>c.host_id===store.monitorHost && c.id===row.channel_id))));
  const entries=$derived([
    {id:'items',icon:ListChecks,label:tr('通知项目','Event notifications'),
      value:tr('已选择 ','Selected ')+activeRules.filter(r=>wanted(r.id)).length+' / '+activeRules.length},
    {id:'channels',icon:Send,label:tr('通知渠道','Notification channels'),
      value:channels.length?enabledChannels+tr(' 个已启用',' enabled'):tr('未配置','Not configured')},
    {id:'deliveries',icon:History,label:tr('发送记录','Delivery history'),
      value:receipts.length?when(receipts[0].ts):tr('暂无记录','No deliveries')}
  ] as const);
  let log=$derived(receipts.filter(row=>!logFilter||row.channel_id===logFilter));
  const destinations=$derived([
    {value:'all',label:tr('全部渠道','All channels')},
    ...channels.map(c=>({value:c.id,label:c.name})),
  ]);
  let credentialHint=$derived(draft?.id?tr('已保存，留空保留原值','Saved. Leave blank to keep.'):'');
  let epoch=0;

  async function refresh(){
    const id=++epoch;
    try {
      const data=await request<Config>('notifications');
      if(id===epoch){config=data;ready=true;loadError=false}
    }catch{if(id===epoch)loadError=true}
  }
  onMount(()=>{
    refresh();
    const timer=setInterval(()=>{if(!document.hidden && !busy && !draft && !deleting)refresh()},10000);
    return ()=>clearInterval(timer);
  });

  function dialogTitle(kind:Kind, editing:boolean) {
    const provider=providers[kind].label;
    const name=kind==='feishu'?provider:' '+provider+' ';
    return tr((editing?'编辑':'添加')+name+'通知',(editing?'Edit ':'Add ')+provider+' notifications');
  }
  function close(){
    draft=null;deleting=null;endpoint='';secret='';error='';result='';chats=null;
    phase=1;manual=false;
  }
  function create(kind:Kind){
    close();
    draft={id:'',name:providers[kind].label,kind,host_id:owner,chat_id:'',thread_id:null,signed:false,critical_only:false,resolved:true,enabled:true};
  }
  async function go(next:1|2|3){
    phase=next;error='';result='';
    await tick();
    formBody?.scrollTo(0,0);
    formBody?.focus({preventScroll:true});
  }
  function connectionError(c:Channel){
    const value=endpoint.trim();
    if(c.kind==='telegram'){
      if((value||!c.id)&&!tokenFormat.test(value))return tr('请从 BotFather 复制完整令牌，包含数字、冒号和后面的字符。','Copy the full token from BotFather, including the digits, colon and key.');
      if(!/^(-?\d+|@[a-zA-Z0-9_]{2,})$/.test(c.chat_id.trim())||Number(c.chat_id)===0)
        return tr('请查找并选择一个会话，或手动填写 Chat ID。','Find and select a chat or enter the chat ID manually.');
    }else if(value||!c.id){
      let url:URL;
      try { url=new URL(value) } catch { return tr('请粘贴完整接收地址，包含 https:// 前缀。','Paste the complete receiver URL including https://.') }
      if(c.kind==='feishu' && !/^https:\/\/open\.(feishu\.cn|larksuite\.com)\/open-apis\/bot\/v2\/hook\/[a-zA-Z0-9-]+$/.test(url.origin + url.pathname))
        return tr('请复制飞书自定义机器人的 Webhook，地址中应包含 /open-apis/bot/v2/hook/。','Use the custom bot webhook containing /open-apis/bot/v2/hook/.');
      if(!['http:','https:'].includes(url.protocol)||url.username||url.password||url.hash)
        return tr('请使用不含账号、密码或 # 片段的 HTTP 或 HTTPS 地址。','Use HTTP or HTTPS without credentials or a URL fragment.');
    }
    if(c.signed && !hasSecret && !secret.trim())return tr('请填写飞书签名密钥，或确认未启用签名校验。','Enter the Feishu signing secret or confirm signing is disabled.');
    return '';
  }
  function submit(c:Channel){
    if(busy)return;
    if(phase===1){
      error=connectionError(c);
      if(!error)void go(2);
    }else if(phase===2 && c.name.trim())void save(c,true);
  }
  async function act(mode:string,task:()=>Promise<void>){
    if(busy)return;
    error='';result='';busy=mode;
    try{await task()}catch(e){error=explain((e as Error).message)}
    finally{busy=''}
  }
  async function save(c:Channel,editing=false){
    if(inherited||c.host_id!==owner)return;
    await act('save',async()=>{
      const saved=await request<Channel>('notifications','POST',{...c,endpoint:editing?endpoint:'',secret:editing?secret:''});
      if(editing){
        draft=saved;endpoint='';secret='';chats=null;manual=true;
        await go(3);
      }else{
        result=saved.enabled?tr('渠道已启用','Channel enabled'):tr('渠道已暂停','Channel paused');
      }
      await refresh();
    });
  }
  function deliveryError(code:string){
    if(!/^HTTP \d{3}$/.test(code))return explain(code);
    let hint:string;
    switch(code){
      case 'HTTP 401':
      case 'HTTP 403':
        hint=tr('接收端拒绝访问。请核对地址、发送权限和 IP 白名单。','Access denied. Check the URL, posting permissions and IP allowlist.');
        break;
      case 'HTTP 404':
        hint=tr('找不到接收地址。请重新复制完整地址。使用 n8n 时，确认已发布工作流并复制 Production URL。','Endpoint not found. Copy the full URL again. In n8n, publish the workflow and copy the Production URL.');
        break;
      case 'HTTP 405':
        hint=tr('此地址不接受 POST 请求。请检查接收端的 HTTP Method 是否设为 POST。','This URL rejects POST requests. Set the receiver’s HTTP Method to POST.');
        break;
      default:
        hint=code.startsWith('HTTP 5')?tr('接收服务出现异常，请检查服务日志后重试。','The receiver reported a server error. Check its logs before retrying.'):
          tr('请核对接收地址，并在接收端查看请求记录。','Check the receiver URL and request log.');
    }
    return code+' · '+hint;
  }
  async function test(c:Channel){
    await act('test-'+c.id,async()=>{
      const data=await request<{result:string}>('notifications/'+c.id+'/test','POST',{});
      if(data.result==='ok') result=c.name+' · '+tr('平台已接收测试消息','Provider accepted the test message');
      else error=c.name+' · '+deliveryError(data.result);
      await refresh();
    });
  }
  async function remove(id:string){
    await act('delete',async()=>{
      await request('notifications/'+id,'DELETE');
      close();logFilter='';await refresh();
    });
  }
  async function findChats(){
    chats=null;
    const token=endpoint.trim();
    if(!tokenFormat.test(token)){
      error=tr('请粘贴 BotFather 提供的完整 Bot Token。','Paste the complete token provided by BotFather.');
      return;
    }
    await act('lookup',async()=>{
      const response=await request<{chats:Chat[]}>('notifications/telegram/chats','POST',{token});
      if(endpoint.trim()===token)chats=response.chats;
    });
  }
</script>

{#snippet badge(kind:Kind)}
  {@const Icon=providers[kind].icon}
  <span class={'provider '+kind}><Icon size={19} strokeWidth={1.9}/></span>
{/snippet}

<div class="view-stack">
  {#if loadError}
    <div role="alert" class="monitor-error">{tr('通知配置加载失败','Failed to load notification settings')}
      <button class="btn-ghost" onclick={refresh}>{tr('重试','Retry')}</button>
    </div>
  {/if}
  {#if !ready}
    {#if !loadError}<div class="monitor-empty">{tr('正在读取通知设置…','Loading notifications…')}</div>{/if}
  {:else if store.settingsSection==='notifications' || store.settingsSection==='items'}
    {#if error}<p role="alert" class="monitor-error">{error}</p>{/if}
    {#if store.settingsSection==='notifications'}
      <section class="card">
        <div class="monitor-row">
          <NotificationIcon/>
          <div class="grow">
            <strong>{tr('允许通知','Allow notifications')}</strong>
            <p class="monitor-note" role="status">
              {#if !allowed}
                {tr('只记录事件。恢复通知后不会补发。','Recording only. Missed notifications will not be replayed.')}
              {:else if !enabledChannels && !activeRules.some(r=>r.has_webhook && owner==='*')}
                {tr('尚未启用渠道，当前只记录事件。','Recording only until a channel is enabled.')}
              {:else if !activeRules.some(r=>wanted(r.id))}
                {tr('没有选中的通知项目。','No events selected for delivery.')}
              {:else}
                {tr('关闭后仍会记录告警和恢复事件。','Alerts and recoveries are still recorded when notifications are off.')}
              {/if}
            </p>
          </div>
          <Toggle label={tr('允许通知','Allow notifications')} checked={allowed}
            disabled={inherited||!!busy||loadError} change={()=>toggleDelivery(!allowed)}/>
        </div>
      </section>
      <section class="card overflow-hidden">
        {#each entries as e}
          {@const Icon=e.icon}
          <button class="monitor-row drill" onclick={()=>store.showSettings(e.id)}>
            <Icon size={16}/>
            <span class="grow">{e.label}</span>
            <span class="monitor-note num">{e.value}</span><ChevronRight size={16}/>
          </button>
        {/each}
      </section>
    {:else}
      <section class="card overflow-hidden">
        <header class="card-header">
          <div class="monitor-line"><ListChecks size={17} class="text-[var(--accent)]"/><h2>{tr('通知项目','Event notifications')}</h2></div>
          <span class="monitor-note">{allowed?tr('关闭单项推送后仍记录事件。','Events are recorded even when muted.'):tr('通知已关闭。以下选择在开启后生效。','Notifications are off. Your choices apply once enabled.')}</span>
        </header>
        {#each activeRules as rule (rule.id)}
          {@const selected=wanted(rule.id)}
          <div class="monitor-row item">
            <span class="grow min-w-0 wrap-anywhere">{rule.name}</span>
            <span class="monitor-note">{!selected||!allowed?tr('仅记录','Record only'):tr('通知','Notify')}</span>
            <Toggle label={rule.name} checked={selected} disabled={inherited||!!busy||loadError}
              change={()=>toggleDelivery(!selected,rule.id)}/>
          </div>
        {:else}
          <div class="monitor-empty">{tr('暂无启用的规则，请先在「告警规则」中选择要记录的事件。','Enable rules in Alert rules to start recording events.')}</div>
        {/each}
      </section>
    {/if}
  {:else if store.settingsSection==='channels'}
  <section class="card overflow-hidden">
    <header class="card-header">
      <div class="monitor-line"><Send size={17} class="text-[var(--accent)]"/><h2>{tr('通知渠道','Notification channels')}</h2>
        <span class="tag tag-neutral num">{enabledChannels} {tr('个已启用','enabled')}</span>
      </div>
    </header>
    {#if !allowed}<div class="monitor-head">{tr('自动通知已关闭。仍可手动发送测试消息。','Automatic delivery is off. Manual tests are still available.')}</div>{/if}
    {#if !draft && !deleting}
      {#if result}<p class="feedback" role="status"><CheckCircle2 size={15}/>{result}</p>{/if}
      {#if error}<p class="feedback fail" role="alert"><CircleAlert size={15}/>{error}</p>{/if}
    {/if}

      {#each channels as c (c.id)}
        {@const last=receipts.find(l=>l.channel_id===c.id)}
        <div class="monitor-row destination">
          {@render badge(c.kind)}
          <div class="grow min-w-0 wrap-anywhere">
            <div class="monitor-line"><strong>{c.name}</strong><span class="monitor-note">{providers[c.kind].label}</span></div>
            <p class="monitor-note">{c.critical_only?tr('仅严重','Critical only'):tr('警告及严重','Warnings & critical')}
              {#if c.resolved} · {tr('含恢复','With recovery')}{/if}
              {#if c.remind} · {tr('30 分钟提醒','30 min reminder')}{/if}
            </p>
          </div>
          {#if last}
            <span class="monitor-note" style:color={last.result==='ok'?'var(--ok)':'var(--crit)'}>
              {last.result==='ok'?tr('上次成功','Last sent'):tr('上次失败','Delivery failed')}
            </span>
          {/if}
          <div class="flex gap-1 items-center actions">
            <div class="mr-2" title={tr('向此渠道发送一条真实测试消息','Send a real test message')}>
              <GlassButton label={busy==='test-'+c.id?tr('发送中…','Sending…'):tr('发送测试','Send test')}
                disabled={!!busy} onclick={()=>test(c)}/>
            </div>
            <Toggle checked={c.enabled} change={()=>save({...c,enabled:!c.enabled})} label={c.name} disabled={!!busy||inherited}/>
            {#if !inherited}
            <button class="icon-control" title={tr('编辑','Edit')+' '+c.name} disabled={!!busy} onclick={()=>{close();draft={...c};manual=true}}><Pencil size={15}/></button>
            <button class="icon-control" title={i18n.t('common.delete')+' '+c.name} disabled={!!busy} onclick={()=>{close();deleting=c}}><Trash2 size={15}/></button>
            {/if}
          </div>
        </div>
      {/each}
      {#if inherited && !channels.length}
        <p class="monitor-empty">{tr('系统尚未配置通知渠道。可以编辑系统默认，或切到自定义为这台主机添加渠道。','No system channels. Edit system defaults or choose Custom to add a channel here.')}</p>
      {:else if !inherited}
      <div class="provider-grid">
        {#each Object.keys(providers) as key}
          {@const kind=key as Kind}
          <div class="provider-option" role="group" aria-label={providers[kind].label}>
            {@render badge(kind)}
            <div class="min-w-0 grow">
              <strong>{providers[kind].label}</strong>
              <p class="monitor-note">{providers[kind].description}</p>
            </div>
            <GlassButton label={tr('配置','Set up')} accessibleLabel={dialogTitle(kind,false)}
              plus disabled={!!busy} onclick={()=>create(kind)}/>
          </div>
        {/each}
      </div>
      {/if}
  </section>
  {:else}
  <section class="card overflow-hidden">
    <header class="card-header">
      <div class="monitor-line"><History size={17} class="text-[var(--accent)]"/><h2>{tr('发送记录','Delivery history')}</h2>
        {#if store.monitorHost==='*'&&config.retrying}<span class="tag tag-warn">{config.retrying} {tr('条待重试','pending retry')}</span>{/if}
      </div>
      <div class="monitor-line">
        <div class="w-40 max-w-[46vw]">
          <PreferenceMenu label={tr('筛选渠道','Filter channel')} labelHidden value={logFilter||'all'} options={destinations}
            onChange={v=>logFilter=v==='all'?'':v} />
        </div>
        <button class="icon-control" title={tr('刷新','Refresh')} onclick={refresh}><RefreshCw size={15}/></button>
      </div>
    </header>
    {#each log as item (item.id)}
      <div class="monitor-row receipt">
        {#if item.result==='ok'}<CheckCircle2 class="text-[var(--ok)] shrink-0" size={16}/>{:else}<CircleAlert class="text-[var(--crit)] shrink-0" size={16}/>{/if}
        <div class="grow min-w-0 wrap-anywhere">
          <strong>{item.name}</strong><span class="monitor-note ml-2">{item.title}</span>
          {#if item.result!=='ok'}<p class="text-[var(--crit)] text-xs mt-1">{deliveryError(item.result)}</p>{/if}
        </div>
        <span class="monitor-note num">{when(item.ts)}</span>
      </div>
    {:else}
      <div class="monitor-empty">
        <Send size={25} strokeWidth={1.5}/>
        <strong>{tr('暂无发送记录','No deliveries yet')}</strong>
        <p class="monitor-note">{tr('测试消息和告警通知的发送结果会显示在这里。','Test messages and alert delivery results appear here.')}</p>
      </div>
    {/each}
  </section>
  {/if}
</div>

{#if draft}
  {@const kind=draft.kind}
  <Modal {close} busy={!!busy} wide title={phase===3 ? tr('验证通知渠道','Verify delivery') : dialogTitle(kind,!!draft.id)}>
    <ol class="setup-progress" aria-label={tr('配置步骤','Setup steps')}>
      {#each steps as title,i}
        <li aria-current={phase===i+1?'step':undefined} class:done={phase>i+1}>
          {#if phase>i+1}<CheckCircle2 size={16}/>{:else}<span>{i+1}</span>{/if}
          {title}
        </li>
      {/each}
    </ol>
    <form autocomplete="off" onsubmit={e=>{e.preventDefault();if(draft)submit(draft)}}>
      <div class="monitor-body channel-body" bind:this={formBody} tabindex="-1" class:verify={phase===3}>
        {#if phase===1}
          <ChannelGuide {kind}/>
          <div class="inputs panel">
            <div class="monitor-line">{@render badge(kind)}<h3>{tr('连接','Connect')} {providers[kind].label}</h3></div>
            <GlassField label={kind==='telegram'?'Bot Token':tr('Webhook 地址','Webhook URL')}
              type="password" required={!draft.id} bind:value={endpoint}
              onchange={()=>{
                if(draft && selected){draft.chat_id='';draft.thread_id=null}
                chats=null;error='';
              }}
              placeholder={credentialHint||(kind==='telegram'?'123456789:…':kind==='feishu'?'https://open.feishu.cn/open-apis/bot/v2/hook/…':'https://…')}/>
            {#if kind==='feishu'}
              <div>
                <Toggle showLabel label={tr('启用签名校验','Sign requests')} checked={draft.signed}
                  change={()=>{if(draft)draft.signed=!draft.signed}}/>
                <p class="monitor-note">{tr('与飞书机器人「安全设置」保持一致。消息不再附带固定关键词，建议使用签名校验。',
                  'Match the security settings on your bot. Use signature verification since messages have no fixed keyword.')}</p>
              </div>
              {#if draft.signed}
                <div>
                  <GlassField label={tr('签名密钥','Signing secret')} type="password" required={!hasSecret}
                    bind:value={secret} placeholder={hasSecret?credentialHint:tr('从「签名校验」复制','Copy from Signature verification')}/>
                  <p class="monitor-note">{tr('在同一机器人的「安全设置」中打开「签名校验」，复制密钥并保存设置。',
                    'Open Security settings on the same bot, enable signature verification, copy the secret and save the settings.')}</p>
                </div>
              {/if}
            {:else if kind==='telegram'}
              <div class="monitor-line justify-between">
                <h3>{tr('接收会话','Destination chat')}</h3>
                <GlassButton label={busy==='lookup'?tr('查找中…','Looking…'):tr('查找会话','Find chats')}
                  disabled={!endpoint.trim()||!!busy} onclick={findChats}/>
              </div>
              {#if chats?.length}
                <div class="chats">
                  {#each chats as chat}
                    <button type="button" aria-pressed={selected===chat}
                      onclick={()=>{
                        if(!draft)return;
                        draft.chat_id=chat.id;draft.thread_id=chat.thread_id??null;error='';manual=false;
                      }}>
                      <span>
                        <strong>{chat.name||chat.type}</strong>
                        <span class="monitor-note num">{chat.id}{chat.thread_id?' · '+tr('话题 ','Topic ')+chat.thread_id:''}</span>
                      </span>
                      {#if selected===chat}<CheckCircle2 size={16} class="shrink-0"/>{/if}
                    </button>
                  {/each}
                </div>
              {:else if chats}
                <p class="monitor-note" role="status">{tr('没有发现会话。请向新机器人发 /start，或在群里发 /start@机器人用户名，再查找一次。',
                  'No recent chats. Send /start to the bot or /start@botname in a group and try again.')}</p>
              {:else}
                <p class="monitor-note">{tr('发完命令后点「查找会话」，再选名称。机器人已绑定 Webhook 时请手动填写。','Send the command, select Find chats, then pick a name. Enter the ID manually if a webhook is active.')}</p>
              {/if}
              <button type="button" class="manual" aria-expanded={manual} onclick={()=>manual=!manual}>
                {manual?tr('收起会话 ID','Hide chat IDs'):tr('手动填写 Chat ID 或话题 ID','Enter a chat or topic ID manually')}
              </button>
              {#if manual}
                <GlassField label="Chat ID" required placeholder="-100… / @channel" bind:value={draft.chat_id}/>
                <GlassField label={tr('话题 ID（可选）','Topic ID (optional)')} type="number" min={1} bind:value={draft.thread_id}/>
              {/if}
            {:else}
              <p class="monitor-note">{tr('使用 Hub 能访问的接收地址，建议使用 HTTPS。网页首页和群邀请链接无法接收 POST 请求。',
                'Use a receiver reachable from the Hub, preferably over HTTPS. Home pages and group invitation links won’t receive these requests.')}</p>
              {#if endpoint.includes('/webhook-test/')}
                <p class="monitor-note text-[var(--warn)]">{tr('这是临时测试地址。长期接收告警请换成 Production URL。','This is a temporary test URL. Switch to the Production URL for live alerts.')}</p>
              {/if}
            {/if}
            <p class="monitor-note protection"><ShieldCheck size={14} class="shrink-0 mt-0.5"/>{config.protected?tr('凭据由当前 Windows 账户保护，请勿分享。','Credentials are protected by your Windows account. Keep them private.'):tr('凭据以明文存放在 Hub 数据库中，请保护数据目录。','Credentials are stored in plaintext in the Hub database. Protect the data directory.')}</p>
          </div>
        {:else if phase===2}
          <div class="inputs">
            <GlassField label={tr('渠道名称','Channel name')} required maxLength={50} bind:value={draft.name}
              placeholder={tr('例如，实验室运维群','e.g. Lab operations')}/>
            <Scope channel hostId={draft.host_id} severity={draft.critical_only?'crit':'warn'}
              onchange={v=>{if(draft)draft.critical_only=v==='crit'}}/>
            <div class="monitor-switches">
              <PreferenceMenu label={tr('通知内容','Messages')} value={draft.resolved?'both':'alerts'}
                options={[{value:'both',label:tr('告警与恢复','Alerts and recovery')},{value:'alerts',label:tr('仅告警','Alerts only')}]}
                onChange={v=>{if(draft)draft.resolved=v==='both'}}/>
              <PreferenceMenu label={tr('严重告警提醒','Critical reminder')} value={draft.remind?'once':'none'}
                options={[{value:'none',label:tr('不重复','Never')},{value:'once',label:tr('30 分钟后再提醒一次','Once after 30 min')}]}
                onChange={v=>{if(draft)draft.remind=v==='once'}}/>
              {#if draft.remind}
                <p class="monitor-note">{tr('仅在严重告警仍未恢复时提醒。','Only for unresolved critical alerts.')}</p>
              {/if}
              <Toggle showLabel label={tr('启用渠道','Enabled')} checked={draft.enabled}
                change={()=>{if(draft)draft.enabled=!draft.enabled}}/>
            </div>
          </div>
          <div class="inputs panel">
            {#if kind==='telegram'}
              <div>
                <h3>{tr('接收会话','Destination chat')}</h3>
                <p class="monitor-note wrap-anywhere">{selected?.name || draft.chat_id}{draft.thread_id?' · '+tr('话题 ','Topic ')+draft.thread_id:''}</p>
              </div>
            {/if}
            <h3>{tr('消息预览','Message preview')}</h3>
            {#if kind==='webhook'}
              <div class="example">
                <strong>Lumen · {draft.critical_only?tr('严重 · 主机失联','Critical · Host unreachable'):tr('警告 · 采集异常','Warning · Collection failure')}</strong>
                <p>{tr('主机','Host')}　{draft.host_id==='*'?'node-01':draft.host_id}</p>
                <p>{draft.critical_only?tr('SSH 已有 60 秒未响应','No SSH contact for 60 s'):tr('GPU 采集超时，主机在线','GPU timed out, host online')}</p>
              </div>
            {:else}
              {@const node=draft.host_id==='*'?'node-01':host(draft.host_id)}
              {@const grouped=kind==='feishu'&&draft.host_id==='*'}
              <div class="chat-samples" class:cards={kind==='feishu'}>
                <div class="example offline">
                  <strong>{node}{grouped?tr('、node-02',', node-02'):''} {tr('失联 1 分钟','offline for 1 min')}</strong>
                  <p>{kind==='telegram'?tr('严重　','Critical  '):''}16:42:45 {tr('SSH 未响应','No SSH response')}</p>
                </div>
                {#if draft.resolved}
                  <div class="example online">
                    <strong>{node} {tr('已恢复，离线了 9 分 28 秒','back online after 9 min 28 s')}</strong>
                    <p>{tr('SSH 连续两次响应正常，失联时段 16:41:45–16:51:13','Two SSH checks passed. Offline from 16:41:45 to 16:51:13.')}</p>
                  </div>
                {/if}
              </div>
              {#if grouped}
                <p class="monitor-note">{tr('多台主机同一秒失联或上线时，飞书会合并同类通知。','Feishu groups matching host outages or recoveries in the same second.')}</p>
              {/if}
            {/if}
            <p class="monitor-note">{draft.enabled?tr('允许通知后，会通过此渠道发送匹配的通知项目。下一步可以手动测试。',
              'When notifications are allowed, selected events matching this channel will be sent here. You can test in the next step.'):
              tr('渠道已暂停，仍可手动发送测试消息。','This channel is paused. You can still send a test message.')}</p>
          </div>
        {:else}
          <div class="monitor-line">
            {@render badge(kind)}
            <div class="min-w-0">
              <h3 class="wrap-anywhere">{draft.name} · {tr('已保存','Saved')}</h3>
              <p class="monitor-note">{draft.host_id==='*'?tr('系统默认','System defaults'):host(draft.host_id)} · {draft.enabled?tr('已启用','Enabled'):tr('已暂停','Paused')}</p>
            </div>
          </div>
          {#if result}
            <div class="feedback" role="status"><CheckCircle2 size={16}/>{result}</div>
          {/if}
          <p>{kind==='webhook'?
            tr('点击「发送测试」会向接收地址发送真实请求，可能触发下游操作。使用 n8n 时，在 Executions 中查看最新执行及 body.text。',
              'Send test makes a real request and may trigger downstream actions. In n8n, open Executions and check body.text in the latest run.'):
            tr(`点击「发送测试」会发送一条真实消息。请在目标会话确认收到「${draft.name} 测试通知」。`,
              `Send test sends a real message. Look for “${draft.name} 测试通知” in the destination chat.`)}</p>
          <p class="monitor-note">{tr('也可稍后在「通知渠道」中测试，在「通知 → 发送记录」查看结果。',
            'You can finish now and test later from Notifications. Delivery history is available there too.')}</p>
        {/if}
      </div>
      {#if error}<div class="monitor-error" role="alert">{error}</div>{/if}
      <footer class="setup-actions">
        {#if phase===3}
          <GlassButton label={tr('修改配置','Edit settings')} disabled={!!busy} onclick={()=>go(1)}/>
          <div class="grow"></div>
          <GlassButton label={tr('完成','Done')} tone={result?'accent':'clear'} disabled={!!busy} onclick={close}/>
          {#if !result}
            <GlassButton tone="accent" disabled={!!busy}
              label={busy?tr('发送中…','Sending…'):tr('发送测试','Send test')} onclick={()=>draft && test(draft)}/>
          {/if}
        {:else}
          <GlassButton label={i18n.t('common.cancel')} disabled={!!busy} onclick={close}/>
          {#if phase===2}<GlassButton label={tr('上一步','Back')} disabled={!!busy} onclick={()=>go(1)}/>{/if}
          <GlassButton type="submit" tone="accent" disabled={!!busy || (phase===2&&!draft.name.trim())}
            label={phase===1?tr('下一步','Next'):tr('保存渠道','Save channel')}/>
        {/if}
      </footer>
    </form>
  </Modal>
{:else if deleting}
  <Modal {close} busy={!!busy} title={tr('删除通知渠道','Delete channel')}>
    <p class="monitor-body">{deleting.name} · {tr('删除后将停止向此渠道发送通知。','No further alerts will be sent to this destination.')}</p>
    {#if error}<p class="monitor-error" role="alert">{error}</p>{/if}
    <footer>
      <GlassButton label={i18n.t('common.cancel')} disabled={!!busy} onclick={close}/>
      <GlassButton tone="danger" disabled={!!busy} onclick={()=>deleting && remove(deleting.id)} label={i18n.t('common.delete')}/>
    </footer>
  </Modal>
{/if}

<style>
  .drill{cursor:pointer;width:100%;min-height:56px;text-align:left;font-weight:500}
  .drill:active{background:var(--glass-track)}
  .drill > :global(svg){color:var(--ink-muted);flex:none}
  .drill .monitor-note{font-weight:400;text-align:right}
  .item{min-height:50px;padding-block:8px}
  .item .monitor-note{flex:none}
  .view-stack{gap:var(--app-gutter)}

  .provider-grid{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));padding-block:var(--panel-inset)}
  .destination+.provider-grid{border-top:1px solid var(--border)}
  .provider-option{display:flex;align-items:center;gap:12px;padding-inline:var(--panel-inset)}
  .provider-option+.provider-option{border-inline-start:1px solid var(--border)}
  .provider{width:38px;height:38px;border-radius:50%;display:grid;place-items:center;flex-shrink:0}
  .feishu{background:var(--ok-soft);color:var(--chart-3)}
  .telegram{background:var(--accent-soft);color:var(--nav-active)}
  .webhook{background:color-mix(in srgb,var(--chart-2) 12%,transparent);color:var(--chart-2)}
  .feedback{display:flex;align-items:center;gap:8px;padding:11px var(--panel-inset);background:var(--ok-soft);color:var(--ok)}
  .feedback.fail{background:var(--crit-soft);color:var(--crit)}
  .setup-progress{display:flex;align-items:center;gap:20px;padding:13px 22px;border-bottom:1px solid var(--border);color:var(--ink-muted)}
  .setup-progress li{display:flex;align-items:center;gap:7px;font-size:12.5px;font-weight:500}
  .setup-progress li>span{display:grid;place-items:center;width:19px;height:19px;border-radius:50%;font-size:11px;background:var(--glass-track)}
  .setup-progress [aria-current]{color:var(--nav-active);font-weight:600}
  .setup-progress [aria-current]>span{background:var(--accent);color:white}
  .setup-progress .done{color:var(--ok)}
  .monitor-body.channel-body{grid-template-columns:1.1fr 1fr;align-items:start;gap:24px;min-height:0}
  .monitor-body.verify{grid-template-columns:minmax(0,1fr);gap:14px;line-height:1.65}
  .inputs,.example{display:grid;gap:14px;min-width:0}
  .panel{background:var(--glass-track);border:1px solid var(--border);border-radius:14px;padding:16px}
  h3{font-size:14px;font-weight:600}
  .panel .provider{width:30px;height:30px}
  .protection{display:flex;align-items:start;gap:6px;border-top:1px solid var(--border);padding-top:12px}
  .chats{display:grid;gap:6px}
  .chats button{cursor:pointer;display:flex;align-items:center;justify-content:space-between;gap:8px;overflow-wrap:anywhere;text-align:left;border:1px solid var(--border);border-radius:10px;padding:8px 10px}
  .chats .monitor-note{display:block}
  .chats button:hover{background:var(--surface-hover)}
  .chats button[aria-pressed=true]{background:var(--accent-soft);color:var(--nav-active);border-color:var(--accent)}
  .manual{justify-self:start;text-align:left;color:var(--nav-active);font-size:12.5px;cursor:pointer}
  .manual:hover{text-decoration:underline}
  .example{border-radius:9px;background:var(--surface);padding:12px;gap:4px;font-size:12px;box-shadow:var(--elevate);overflow-wrap:anywhere}
  .chat-samples{display:grid;gap:9px;min-width:0}
  .chat-samples .example{line-height:1.5;font-variant-numeric:tabular-nums}
  .chat-samples strong{font-size:13px}
  .chat-samples p{color:var(--ink-secondary)}
  .cards .example{padding:0;overflow:clip;gap:0}
  .cards strong,.cards p{padding:8px 11px}
  .cards .offline strong{background:var(--crit-soft);color:var(--crit)}
  .cards .online strong{background:var(--ok-soft);color:var(--ok)}
  .setup-actions{flex-wrap:wrap}
  .channel-body:focus{outline:none}
  @container workspace (width < 63rem){
    .provider-grid{grid-template-columns:1fr;padding-block:0}
    .provider-option{padding-block:15px}
    .provider-option+.provider-option{border-inline-start:0;border-top:1px solid var(--border)}
    .destination{flex-wrap:wrap}
  }
  @container workspace (width < 35rem){.destination .actions{width:100%;justify-content:end}.receipt{flex-wrap:wrap}}
  @media(max-width:740px){
    .monitor-body.channel-body{grid-template-columns:minmax(0,1fr);gap:16px}
    .setup-progress{gap:10px;padding-inline:16px;justify-content:space-between}
    .setup-progress li{gap:4px;font-size:12px}
    .panel{padding:12px}
  }
  @media(max-width:410px){
    .setup-actions .grow{display:none}
    .setup-actions :global(button){padding-inline:10px;font-size:12px}
    :global(.monitor-dialog) .setup-actions{gap:6px;padding-inline:10px}
  }
</style>
