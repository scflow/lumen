import { i18n } from '../i18n.svelte';
import { store } from '../store.svelte';

export function tr(zh:string,en:string) { return i18n.lang==='zh' ? zh : en; }
export function host(id:string) {
  if(id==='*') return tr('全部主机','All hosts');
  return id==='local'? i18n.t('common.local') : store.fleet.find(h=>h.id===id)?.name??id;
}

export function when(ts:number) {
  return new Date(ts * 1000).toLocaleString(i18n.lang==='zh'?'zh-CN':'en-GB', {
    month:'2-digit',day:'2-digit',hour:'2-digit',minute:'2-digit',second:'2-digit',hour12:false});
}

export function duration(seconds:number) {
  if (!seconds) return tr('立即','Immediately');
  if (seconds % 3600===0) return seconds/3600+tr(' 小时',' h');
  if (seconds % 60===0) return seconds/60+tr(' 分钟',' min');
  return seconds+tr(' 秒',' s');
}

export function elapsed(seconds:number) {
  const s=Math.max(0,seconds);
  return [Math.floor(s/3600),Math.floor(s%3600/60),s%60].map(v=>String(v).padStart(2,'0')).join(':');
}

export async function request<T = unknown>(path:string,method:'GET'|'POST'|'DELETE'='GET',payload?:unknown): Promise<T> {
  const res = await fetch('/api/v1/'+path,{method,headers:{'Content-Type':'application/json'},
    body:payload===undefined?undefined:JSON.stringify(payload)});
  const data=await res.json().catch(()=>null);
  if(!res.ok || !data) throw new Error(data?.error || 'HTTP '+res.status);
  return data;
}

export function explain(code:string) {
  const messages:Record<string,[string,string]>={
    network:['无法连接通知服务，请检查网络和代理','Cannot reach provider. Check network and proxy.'],
    response:['平台未确认接收，请检查机器人配置','Provider did not confirm receipt. Check bot settings.'],
    credentials:['凭据不可用，请使用原 Windows 账户或重新填写密钥','Credentials unavailable. Use the original Windows account or re-enter secrets.'],
    signature:['请检查签名密钥与系统时间','Check the signing secret and system time.'],
    keyword:['飞书关键词未匹配，请检查机器人安全设置，建议改用签名校验。','Bot keyword mismatch. Check your bot settings or use signature verification.'],
    allowlist:['请检查机器人的 IP 白名单','Check the bot IP allowlist.'],
    chat:['检查会话与话题 ID，确认机器人有发言权限','Check chat and topic IDs and bot permissions.'],
    token:['请检查 BotFather 提供的机器人令牌','Check the bot token from BotFather.'],
    conflict:['已有 Webhook 或轮询程序，请手动填写 Chat ID','A webhook or poller is active. Enter Chat ID manually.'],
    url:['请检查 Webhook 地址及所属平台','Check the webhook URL and provider.'],
    timeout:['平台响应超时，先确认是否收到消息','Request timed out. Check for the message before retrying.'],
    rate:['发送过于频繁，请稍后再试','Rate limited. Try again later.'],
    storage:['无法读写本地配置','Cannot read or write local settings.'],
    invalid:['请检查名称、阈值与持续时间','Check the name, threshold and duration.'],
    missing:['配置已变更，请刷新后重试','Settings changed. Refresh and try again.'],
  };
  return messages[code]?.[i18n.lang==='zh'?0:1] ?? (/^(HTTP|Feishu) \d+$/.test(code)?code:tr('请求失败，请检查连接后重试','Request failed. Check the connection and try again.'));
}
