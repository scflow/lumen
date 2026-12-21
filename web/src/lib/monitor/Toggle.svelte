<script lang="ts">
  let { label, checked, disabled = false, change, showLabel = false }: {
    label: string;
    checked: boolean;
    disabled?: boolean;
    change: () => void;
    showLabel?: boolean;
  } = $props();
</script>

<button type="button" role="switch" aria-checked={checked} aria-label={label} {disabled} onclick={change}>
  {#if showLabel}<span>{label}</span>{/if}
  <span class="track" aria-hidden="true"></span>
</button>

<style>
  button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: 34px;
    gap: 12px;
    color: var(--ink);
    text-align: left;
    cursor: pointer;
    font-weight: 500;
  }
  button:disabled { opacity: .6; cursor: default; }
  .track {
    width: 36px;
    height: 17px;
    flex: none;
    border-radius: 999px;
    background: color-mix(in srgb, var(--ink) 17%, transparent);
    box-shadow: inset 0 1px 2px #0001, inset 0 0 0 1px var(--border);
    padding: 2px;
  }
  .track::after {
    content: '';
    display: block;
    width: 21px;
    height: 13px;
    border-radius: 50%;
    background: rgb(255 255 255 / 92%);
    box-shadow: inset 0 0 0 1px #fffc, inset 0 -2px 3px #0001, 0 1px 4px #0003;
  }
  button[aria-checked=true] .track { background: var(--accent); }
  button[aria-checked=true] .track::after { transform: translateX(11px); }
  @media (prefers-reduced-motion: no-preference) {
    .track { transition: background-color 170ms var(--ease-out); }
    .track::after { transition: transform 200ms var(--ease-out), scale 150ms var(--ease-out); }
    button:active:not(:disabled) .track::after { scale: 1.1; }
  }
  @media (forced-colors: active) {
    .track { outline: 1px solid ButtonText; }
    .track::after { background: ButtonText; forced-color-adjust: none; }
  }
</style>
