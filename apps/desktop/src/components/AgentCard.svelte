<script lang="ts">
  import type { Snippet } from "svelte";

  /** Something the agent made, where it says so: a result, a change or a map. */
  interface Props {
    /** What it is, before its title, for a screen reader. */
    kind: string;
    title: string;
    buttons?: Snippet;
    /** One line below the title: where it is and what became of it. */
    facts?: Snippet | undefined;
    children?: Snippet;
  }

  let { kind, title, buttons, facts, children }: Props = $props();
</script>

<section class="card" aria-label="{kind}: {title}">
  <header>
    <p class="title">{title}</p>
    {#if buttons}<div class="buttons">{@render buttons()}</div>{/if}
  </header>
  {#if facts}<p class="facts">{@render facts()}</p>{/if}
  {@render children?.()}
</section>

<style>
  .card {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 8px;
    padding: 8px 12px 12px;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-canvas);
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .title {
    min-width: 0;
    margin: 0;
    font-size: var(--mirno-text-ui);
    line-height: var(--mirno-leading-ui);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .buttons {
    display: flex;
    flex: none;
    gap: 8px;
  }
  .facts {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0 12px;
    margin: 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .card :global(.hint) {
    margin: 0;
    color: var(--mirno-muted);
  }
</style>
