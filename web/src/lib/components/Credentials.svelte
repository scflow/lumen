<script lang="ts">
  import { Eye, EyeOff, LoaderCircle } from 'lucide-svelte';
  import { tr } from '../monitor/common';
  import { refreshSession, session } from '../session.svelte';

  let { mode, onChanged }: { mode: 'login' | 'setup' | 'password'; onChanged?: () => void } = $props();
  let username = $state('admin');
  let code = $state('');
  let password = $state('');
  let current = $state('');
  let repeat = $state('');
  let visible = $state(false);
  let busy = $state(false);
  let error = $state('');
  const creating = $derived(mode !== 'login');

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    error = '';
    if (creating && password !== repeat) {
      error = tr('两次输入的密码不一致。', 'Passwords do not match.');
      return;
    }
    busy = session.submitting = true;
    try {
      const r = await fetch('/api/v1/auth/' + mode, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ username, code: code.trim(), password, current }),
        signal: AbortSignal.timeout(20000),
      });
      if (r.status === 429) error = tr('请稍后再试，最多等待一分钟。', 'Please wait up to one minute and retry.');
      else if (r.status === 409) {
        await refreshSession(true);
        error = tr('账户状态已更新，请重试。', 'Account status changed. Please retry.');
      } else if (r.status === 401) {
        error = mode === 'setup' ? tr('初始化码无效。','Invalid setup code.')
          : mode === 'login' ? tr('用户名或密码不正确。','Incorrect username or password.')
          : tr('当前密码不正确。','Incorrect current password.');
      } else if (r.status === 422) error = tr('密码须为 8 至 128 个字符。','Use 8 to 128 characters.');
      else if (!r.ok) throw new Error();
      else {
        password = repeat = current = code = '';
        await refreshSession(true);
        if (!session.current?.authenticated) {
          error = tr('无法保存登录状态，请检查浏览器 Cookie 设置。','Could not start a session. Check browser cookies.');
        } else if (mode === 'password') onChanged?.();
      }
    } catch {
      error = tr('无法连接服务器，请重试。', 'Cannot reach the server. Please try again.');
    } finally {
      busy = session.submitting = false;
    }
  }
</script>

<form onsubmit={submit}>
  {#if mode === 'setup'}
    <label>
      {tr('初始化码','Setup code')}
      <input type="password" name="code" autocomplete="one-time-code" required maxlength="64" bind:value={code}
        placeholder={tr('粘贴一次性初始化码','Paste the one-time code')} />
    </label>
    <small>{tr('在服务器上查看','On the server, read')} <code>$LUMEN_DATA_DIR/setup-code</code></small>
  {:else if mode === 'login'}
    <label>
      {tr('用户名','Username')}
      <input name="username" autocomplete="username" autocapitalize="none" spellcheck="false" required maxlength="64" bind:value={username} />
    </label>
  {:else}
    <label>
      {tr('当前密码','Current password')}
      <input type="password" name="current" autocomplete="current-password" required bind:value={current} />
    </label>
  {/if}
  {#if creating}
    <input name="username" autocomplete="username" hidden value="admin" />
  {/if}
  <div class="password">
    <label for="account-password">{creating ? tr('新密码','New password') : tr('密码','Password')}</label>
    <input id="account-password" type={visible ? 'text' : 'password'} name="password"
      autocomplete={creating ? 'new-password' : 'current-password'} required minlength={creating ? 8 : 1}
      placeholder={creating ? tr('至少 8 个字符','At least 8 characters') : tr('输入密码','Enter your password')} bind:value={password} />
    <button type="button" class="reveal" aria-label={visible ? tr('隐藏密码','Hide password') : tr('显示密码','Show password')}
      onclick={() => visible = !visible}>
      {#if visible}<EyeOff size={17} />{:else}<Eye size={17} />{/if}
    </button>
  </div>
  {#if creating}
    <label>
      {tr('确认新密码','Confirm password')}
      <input name="confirm" type="password" required autocomplete="new-password" bind:value={repeat} />
    </label>
  {/if}
  {#if error}<div role="alert">{error}</div>{/if}
  <button type="submit" class="btn-primary" disabled={busy}>
    {#if busy}<LoaderCircle class="motion-safe:animate-spin" size={16} />{/if}
    {mode === 'setup' ? tr('设置密码并登录','Set password and sign in') : mode === 'login' ? tr('登录','Sign in') : tr('保存新密码','Save new password')}
  </button>
</form>

<style>
  form {display:grid; gap:17px; text-align:left; font-size:13px}
  label {display:block; font-weight:550}
  input:not([hidden]) {
    display:block; width:100%; min-width:0; height:43px; margin-top:7px; padding:0 12px;
    background:var(--surface-muted); color:var(--ink); font-weight:400; font-size:14px;
    border:1px solid var(--border-strong); border-radius:10px;
  }
  input:focus {outline:3px solid var(--accent-soft); border-color:var(--accent)}
  input::placeholder {color:var(--ink-muted); opacity:.78}
  small {font-size:12px; margin-top:-10px; overflow-wrap:anywhere; color:var(--ink-muted)}
  .password {position:relative; min-width:0}
  .password input {padding-right:44px}
  .reveal {position:absolute; display:grid; place-items:center; width:42px; height:43px; right:0; bottom:0; cursor:pointer; color:var(--ink-muted)}
  .reveal:hover {color:var(--accent)}
  .btn-primary {height:43px; width:100%; margin-top:6px; font-size:14px; border-radius:10px}
  [role=alert] {color:var(--crit); font-size:13px}
  @media (max-width: 560px) {input:not([hidden]) {font-size:16px}}
</style>
