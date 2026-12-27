<script lang="ts">
  import { onMount } from 'svelte';
  import { Globe, LoaderCircle } from 'lucide-svelte';
  import App from './App.svelte';
  import Credentials from './lib/components/Credentials.svelte';
  import { refreshSession, session } from './lib/session.svelte';
  import { i18n } from './lib/i18n.svelte';
  import { tr } from './lib/monitor/common';

  onMount(() => {
    void refreshSession();
    function recheck() {
      if (!document.hidden && session.current?.enabled) void refreshSession();
    }
    document.addEventListener('visibilitychange', recheck);
    window.addEventListener('pageshow', recheck);
    return () => {
      document.removeEventListener('visibilitychange', recheck);
      window.removeEventListener('pageshow', recheck);
    };
  });
</script>

{#if session.current?.authenticated}
  <App />
{:else}
  <main class="entry">
    <div class="top">
      <button class="language" onclick={() => i18n.toggle()}>
        <Globe size={15} />{tr('English', '简体中文')}
      </button>
    </div>
    <section class="panel">
      <img src="/favicon.svg" width="58" height="58" alt="" />
      {#if session.current}
        <h1>{session.current.setup ? tr('设置 Lumen 管理员', 'Set up Lumen') : tr('登录 Lumen', 'Sign in to Lumen')}</h1>
        {#if session.current.setup}
          <p>{tr('使用服务器上的一次性初始化码，为 admin 设置密码。', 'Use the one-time code on your server to set a password for admin.')}</p>
        {/if}
        {#key session.current.setup}
          <Credentials mode={session.current.setup ? 'setup' : 'login'} />
        {/key}
      {:else if session.failed}
        <h1>{tr('无法连接 Lumen', 'Cannot reach Lumen')}</h1>
        <button class="btn-primary" onclick={() => refreshSession()}>{tr('重新连接','Reconnect')}</button>
      {:else}
        <div class="loading" role="status"><LoaderCircle class="motion-safe:animate-spin" size={18} />{tr('正在连接','Connecting…')}</div>
      {/if}
    </section>
    <div></div>
  </main>
{/if}

<style>
  .entry {
    min-height: 0; height: 100dvh; overflow: auto; display: grid; justify-items: center;
    grid-template-rows: minmax(62px,1fr) auto minmax(62px,1fr); padding-inline: 16px;
    background: radial-gradient(ellipse at 50% 5%,var(--accent-soft),transparent 65%),var(--bg);
  }
  .top {justify-self: end; margin: 16px 4px}
  .language,.loading {display:flex; align-items:center; gap:7px; font-size:13px; color:var(--ink-muted)}
  .language {cursor:pointer; padding:8px 12px; border-radius:9px}
  .language:hover {background:var(--surface); color:var(--ink)}
  .loading {justify-content:center; margin-top:18px}
  .panel {
    width: min(100%,400px); align-self:center; text-align:center;
    background: var(--surface); border: 1px solid var(--border); border-radius: 24px;
    padding: 34px clamp(22px,6vw,36px) 36px;
    box-shadow: 0 16px 50px -22px #17396826, 0 2px 5px #122d5005;
  }
  img {display:block; margin-inline:auto}
  h1 {font-size:23px; font-weight:650; letter-spacing:-.03em; margin:16px 0 22px}
  p {font-size:13px; line-height:1.6; color:var(--ink-muted); margin:-13px 0 20px}
</style>
