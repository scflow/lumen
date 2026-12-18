<script lang="ts">
  import { i18n } from '../i18n.svelte';
  import GlassSegments from '../liquid-glass/GlassSegments.svelte';
  import { store } from '../store.svelte';
  import type { TimeRange } from '../types';

  const ranges: TimeRange[] = ['15m', '1h', '6h', '24h', '7d'];
  const options = ranges.map((value) => ({ value, label: value }));

</script>

<GlassSegments
  label={i18n.t('common.time_range')}
  value={store.range}
  {options}
  onChange={(value) => store.setRange(value)}
  size="md"
  className="dashboard-range mono"
/>
