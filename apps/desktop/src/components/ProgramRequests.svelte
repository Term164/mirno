<script lang="ts">
  import { useApp } from "../context";
  import AccessCard from "./AccessCard.svelte";

  const app = useApp();
  const waiting = $derived(app.access.ofPrograms);
  const card = $derived(waiting[0]);
</script>

<!-- A paired program has no conversation here, so its questions show over the work. -->
{#if card}
  <aside aria-label="Questions from programs">
    {#if waiting.length > 1}<p>1 of {waiting.length} questions</p>{/if}
    {#key card.request.id}<AccessCard {card} />{/key}
  </aside>
{/if}

<style>
  aside {
    position: absolute;
    right: 16px;
    bottom: 16px;
    z-index: var(--mirno-z-toast);
    display: grid;
    gap: 4px;
    width: min(420px, calc(100% - 32px));
    max-height: calc(100% - 32px);
    overflow: auto;
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-surface);
    box-shadow: var(--mirno-shadow-float);
  }
  p {
    margin: 0;
    padding: 8px 12px 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    font-weight: 600;
  }
</style>
