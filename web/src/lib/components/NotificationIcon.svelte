<script lang="ts">
  let { size = 17, severity }: {
    size?: number;
    severity?: 'warn' | 'crit';
  } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true"
  color={severity ? 'currentColor' : 'var(--accent)'}>
  <path d="M12.5 4H8.8C4.9 4 3.5 5.4 3.5 9.3v6.4C3.5 19.6 4.9 21 8.8 21h6.4c3.9 0 5.3-1.4 5.3-5.3v-4.2"
    stroke="currentColor" stroke-width="1.9" stroke-linecap="round" />
  <circle cx="19" cy="5" r="3.6"
    fill={severity === 'crit' ? 'var(--crit-dot)' : severity === 'warn' ? 'var(--warn-dot)' : 'currentColor'} />
</svg>
