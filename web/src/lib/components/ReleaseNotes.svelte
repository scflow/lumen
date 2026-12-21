<script lang="ts">
  import { i18n } from '../i18n.svelte';

  let { notes }: { notes: string } = $props();

  type Block =
    | { kind: 'heading' | 'paragraph'; text: string }
    | { kind: 'list'; items: string[] };

  // GitHub release bodies can contain plain text or Markdown. Keep the text
  // escaped, recognizing only the headings and lists used by our releases.
  function parseNotes(body: string) {
    const blocks: Block[] = [];
    let previous: Block | undefined;
    for (const line of body.split(/\r?\n/)) {
      const text = line.trim();
      if (!text) {
        previous = undefined;
        continue;
      }
      const heading = text.match(/^#{1,6}\s+(.+)$/);
      const item = text.match(/^[•*+-]\s+(.+)$/);
      if (heading || /^(本次更新|更新日志|安装说明|Release notes|What's new|Installation)$/i.test(text)) {
        blocks.push({ kind: 'heading', text: heading?.[1] ?? text });
      } else if (item) {
        if (previous?.kind === 'list') previous.items.push(item[1]);
        else blocks.push({ kind: 'list', items: [item[1]] });
      } else if (previous?.kind === 'paragraph') {
        previous.text += '\n' + text;
      } else {
        blocks.push({ kind: 'paragraph', text });
      }
      previous = blocks.at(-1);
    }
    return blocks;
  }

  let blocks = $derived(parseNotes(notes));
</script>

<section class="release-notes" aria-label={i18n.t('updates.notes')}>
  {#if blocks[0]?.kind !== 'heading'}
    <h3>{i18n.t('updates.notes')}</h3>
  {/if}
  {#each blocks as block}
    {#if block.kind === 'heading'}
      <h3>{block.text}</h3>
    {:else if block.kind === 'list'}
      <ul>
        {#each block.items as item}<li>{item}</li>{/each}
      </ul>
    {:else}
      <p>{block.text}</p>
    {/if}
  {:else}
    <p>{i18n.t('updates.empty')}</p>
  {/each}
</section>

<style>
  .release-notes {
    color: var(--ink-secondary);
    font-size: 14px;
    line-height: 1.65;
    overflow-wrap: anywhere;
    user-select: text;
  }
  h3 { color: var(--ink); font-size: 15px; font-weight: 600; }
  h3:not(:first-child) { margin-top: 18px; }
  ul, p { margin-top: 8px; }
  p { white-space: pre-line; }
  ul { padding-left: 1.25em; list-style: disc; }
  li { padding-left: 3px; }
  li + li { margin-top: 7px; }
  li::marker { color: var(--ink-muted); }
</style>
