<script lang="ts">
  import { invoke, isTauri } from '@tauri-apps/api/core';
  import { ExternalLink } from 'lucide-svelte';
  import { tr } from './common';
  import docs from './guideLinks.json';

  let { kind }: { kind: 'feishu' | 'telegram' | 'webhook' } = $props();
  let fallback = $state('');
  let copied = $state(false);
  let address = $state<HTMLElement>();

  async function openGuide(event: MouseEvent, guide: keyof typeof docs) {
    if (!isTauri() || event.button > 1) return;
    event.preventDefault();
    fallback = '';
    copied = false;
    try {
      await invoke('open_notification_guide', { guide });
    } catch {
      fallback = docs[guide];
    }
  }

  async function copyAddress() {
    try {
      await navigator.clipboard.writeText(fallback);
      copied = true;
    } catch {
      // Keep the address selectable if clipboard access is unavailable.
      if (address) window.getSelection()?.selectAllChildren(address);
    }
  }
</script>

<aside>
  <div class="monitor-line justify-between">
    <h3>{kind === 'feishu' ? tr('在飞书中操作', 'In Feishu') :
      kind === 'telegram' ? tr('在 Telegram 中操作', 'In Telegram') :
      tr('怎样获取接收地址？', 'Where do I get a URL?')}</h3>
    <a href={docs[kind]} target="_blank" rel="noopener noreferrer"
      onclick={event => openGuide(event, kind)} onauxclick={event => openGuide(event, kind)}>
      {kind === 'webhook' ? tr('n8n 教程','n8n guide') : tr('官方教程','Official guide')} <ExternalLink size={12}/>
    </a>
  </div>
  {#if fallback}
    <div class="fallback" role="status">
      {tr('无法打开默认浏览器，请复制链接后在浏览器中打开。', 'Could not open your browser. Copy the address and open it manually.')}
      <code bind:this={address}>{fallback}</code>
      <button type="button" class="monitor-link" onclick={copyAddress}>
        {copied ? tr('已复制', 'Copied') : tr('复制链接', 'Copy link')}
      </button>
    </div>
  {/if}

  {#if kind === 'feishu'}
    <ol>
      <li>
        <strong>{tr('打开要接收告警的群','Open the destination group')}</strong>
        <p>{tr('在飞书桌面端打开群聊，点右上角「…」→「设置」→「群机器人」。',
          'In the desktop app, open the group chat. Choose … → Settings → Bots in the upper right.')}</p>
      </li>
      <li>
        <strong>{tr('添加自定义机器人','Add a custom bot')}</strong>
        <p>{tr('点「添加机器人」→「自定义机器人」，取名「Lumen 告警」，再点「添加」。',
          'Choose Add bot → Custom bot. Name it “Lumen alerts” and select Add.')}</p>
      </li>
      <li>
        <strong>{tr('复制 Webhook 地址','Copy the webhook URL')}</strong>
        <p>{tr('在机器人的设置中复制完整地址，回到 Lumen 粘贴。群邀请链接不能接收告警。',
          'Copy the full URL from the bot settings and paste it into Lumen. A group invitation link won’t work.')}</p>
      </li>
    </ol>
    <details>
      <summary>{tr('找不到入口或已设置安全限制？','Missing the option or using security filters?')}</summary>
      <p>{tr('看不到「自定义机器人」时，请群主或管理员确认权限，也可以请他们添加。已有机器人可在「群机器人」里点名称查看设置。',
        'If Custom bot is missing, ask a group admin to check permissions or add the bot. Select an existing bot under Bots to reopen its settings.')}</p>
      <p>{tr('如曾限制关键词为 Lumen，请改用签名校验并取消该关键词限制。使用 IP 白名单时，加入运行 Lumen Hub 的网络出口 IP。启用签名后，复制同一机器人的签名密钥。',
        'If your bot requires the keyword Lumen, switch to signature verification and remove that restriction. For IP restrictions, allow the outbound IP of the Lumen Hub. For signed requests, use the secret from this same bot.')}</p>
    </details>
  {:else if kind === 'telegram'}
    <ol>
      <li>
        <strong>{tr('创建告警机器人','Create an alert bot')}</strong>
        <p>{tr('打开','Open')} <a href={docs.botfather} target="_blank" rel="noopener noreferrer"
          onclick={event => openGuide(event, 'botfather')} onauxclick={event => openGuide(event, 'botfather')}>@BotFather <ExternalLink size={11}/></a>
          {tr('，点「开始」，发送','and press Start. Send')} <code>/newbot</code>{tr('。按提示输入显示名，再取一个以 bot 结尾的用户名。',
            '. Choose a display name and a unique username ending in bot.')}</p>
      </li>
      <li>
        <strong>{tr('复制 Bot Token','Copy the bot token')}</strong>
        <p>{tr('从回复中复制带冒号的整串令牌，粘贴到 Lumen。机器人用户名和 t.me 链接都不是令牌。',
          'Copy the full token including the colon from the reply into Lumen. The bot username and t.me link won’t work.')}</p>
      </li>
      <li>
        <strong>{tr('在目标会话发一条消息','Send a message in the destination')}</strong>
        <p>{tr('私聊时打开刚创建的机器人，发送','For a private chat, open your new bot and send')} <code>/start</code>{tr('。','.')}</p>
        <p>{tr('群聊时先把机器人加入群，在群或指定话题发送','For a group, add your bot and send')} <code>/start@my_alert_bot</code>{tr('，把 @ 后的内容换成自己的机器人用户名。',' in the group or topic, using your own bot username.')}</p>
      </li>
    </ol>
    <details>
      <summary>{tr('查找不到会话怎么办？','Can’t find a chat?')}</summary>
      <p>{tr('确认消息发给了新机器人，而不是 BotFather。重新发一次命令，再点「查找会话」。群组请确认机器人有发言权限。',
        'Message your new bot, not BotFather. Send the command again and select Find chats. Check that the bot can post in the group.')}</p>
      <p>{tr('其他服务在用这个机器人的 Webhook 或轮询时，请手动填 Chat ID，保留开头的负号。公开频道可填 @频道用户名，并给机器人发帖权限。',
        'If a webhook or poller is using the bot, enter the chat ID manually, keeping any minus sign. Public channels can use @channelname. Grant the bot permission to post.')}</p>
    </details>
  {:else}
    <p>{tr('Webhook 适合已有自动化服务的用户。只想在群里收消息，可以直接选飞书或 Telegram。',
      'Webhooks are for automation services. For chat messages, choose Feishu or Telegram directly.')}</p>
    <ol>
      <li>
        <strong>{tr('创建接收入口，以 n8n 为例','Create a receiver in n8n')}</strong>
        <p>{tr('新建工作流，添加 Webhook 触发节点。把 HTTP Method 设为 POST，Respond 选 Immediately。',
          'Create a workflow with a Webhook trigger. Set HTTP Method to POST and Respond to Immediately.')}</p>
      </li>
      <li>
        <strong>{tr('选择要执行的操作','Choose an action')}</strong>
        <p>{tr('连接一个发消息或写入记录的节点，从 Webhook 输出的 body.text 读取告警正文。',
          'Connect a messaging or logging node. Read the alert text from body.text in the Webhook output.')}</p>
      </li>
      <li>
        <strong>{tr('发布并复制正式地址','Publish and copy the production URL')}</strong>
        <p>{tr('保存并发布工作流，回到 Webhook 节点复制 Production URL。Test URL 只在临时监听时可用。',
          'Save and publish the workflow, then copy the Production URL from the Webhook node. Test URLs only work while listening for a test event.')}</p>
      </li>
    </ol>
    <details>
      <summary>{tr('自建服务怎样接收？','Using your own receiver?')}</summary>
      <p>{tr('接收 application/json 格式的 POST 请求并返回 2xx。text 和 content 是相同的消息文本。event 在测试时为 null，告警时为事件对象。',
        'Accept POST requests with application/json and return 2xx. The text and content fields match. The event field is null in tests and contains the event object for alerts.')}</p>
      <pre>{JSON.stringify({text:'Lumen …',content:'Lumen …',event:null}, null, 2)}</pre>
    </details>
  {/if}
</aside>

<style>
  aside { min-width: 0; font-size: 13px; line-height: 1.55; }
  h3 { font-size: 14px; font-weight: 600; }
  a { display: inline-flex; align-items: center; gap: 4px; color: var(--nav-active); cursor: pointer; }
  a:hover { text-decoration: underline; }
  .fallback { margin-top: 10px; color: var(--ink-secondary); }
  .fallback code { display: block; margin: 5px 0; overflow-wrap: anywhere; user-select: all; }
  .fallback button { color: var(--nav-active); }
  ol { list-style: decimal; padding-inline-start: 1.35em; }
  li { margin-top: 13px; padding-inline-start: 3px; }
  li::marker { color: var(--ink-muted); font-variant-numeric: tabular-nums; }
  p, pre { margin-top: 4px; color: var(--ink-secondary); overflow-wrap: anywhere; }
  aside > p { margin-top: 10px; }
  pre, code { font-size: 12px; white-space: pre-wrap; user-select: text; }
  code { background: var(--glass-track); padding: 1px 4px; border-radius: 4px; }
  details { margin-top: 14px; font-size: 12.5px; }
  summary { cursor: pointer; color: var(--nav-active); }
  details p, pre { margin-top: 8px; }
</style>
