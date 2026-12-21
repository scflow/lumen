<script lang="ts">
  import PreferenceMenu from './PreferenceMenu.svelte';
  import { host, tr } from './common';

  let { hostId, severity, channel = false, onchange }: {
    hostId: string;
    severity: 'warn' | 'crit';
    channel?: boolean;
    onchange: (v: 'warn' | 'crit') => void;
  } = $props();

  const label = $derived(channel ? tr('接收级别', 'Notify on') : tr('级别', 'Severity'));
  const levels = $derived([
    { value: 'warn', label: channel ? tr('警告及严重','Both') : tr('警告', 'Warning') },
    { value: 'crit', label: channel ? tr('仅严重','Critical only') : tr('严重','Critical') },
  ] as const);
</script>

<div class="scope">
  <div class="scope-host">
    <span>{tr('配置范围','Scope')}</span>
    <span class="truncate">{hostId==='*'?tr('系统默认','System defaults'):host(hostId)}</span>
  </div>
  <PreferenceMenu {label} options={levels} value={severity} onChange={onchange}/>
</div>

<style>
  .scope-host{display:flex;align-items:center;justify-content:space-between;gap:12px;font-size:13px;min-height:34px;font-weight:500}
  .scope-host span:first-child{flex:none}
  .scope-host span:last-child{color:var(--ink-muted)}
</style>
