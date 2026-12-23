<script lang="ts">
  import { parseAgentText, type Inline } from "../lib/markdown";

  let { text }: { text: string } = $props();
  const blocks = $derived(parseAgentText(text));
</script>

{#snippet inlines(items: Inline[])}
  {#each items as inline, j (j)}
    {#if inline.kind === "strong"}<strong>{inline.text}</strong>
    {:else if inline.kind === "code"}<code>{inline.text}</code>
    {:else}{inline.text}{/if}
  {/each}
{/snippet}

<div class="text">
  {#each blocks as block, i (i)}
    {#if block.kind === "paragraph"}
      <p>
        {@render inlines(block.inlines)}
      </p>
    {:else if block.ordered}
      <ol>
        {#each block.items as item, k (k)}<li>
            {@render inlines(item)}
          </li>{/each}
      </ol>
    {:else}
      <ul>
        {#each block.items as item, k (k)}<li>
            {@render inlines(item)}
          </li>{/each}
      </ul>
    {/if}
  {/each}
</div>

<style>
  .text {
    display: grid;
    gap: 8px;
    overflow-wrap: anywhere;
  }
  p,
  ul,
  ol {
    margin: 0;
  }
  ul,
  ol {
    padding-left: 20px;
  }
  ul {
    list-style: disc;
  }
  ol {
    list-style: decimal;
  }
  code {
    padding: 0 4px;
    border-radius: 3px;
    background: var(--mirno-header-fill);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-code);
  }
</style>
