<script lang="ts">
  import { counted, inert } from "@mirno/views";
  import { useApp } from "../context";
  import { sameNames } from "../lib/map/area-names";
  import type { UiPart } from "../lib/state/conversation.svelte";
  import AgentCard from "./AgentCard.svelte";

  /** Names the agent suggests for areas of the map. A person decides about them there. */
  let { part }: { part: Extract<UiPart, { kind: "areaNames" }> } = $props();
  const app = useApp();

  const connection = $derived(app.connection(part.connectionId));
  $effect(() => {
    void app.areaNames.ensure(part.connectionId);
  });
  const used = $derived(app.areaNames.has(part.connectionId, part.names));
  /** The map in front shows them, with what can be done about them. */
  const inFront = $derived.by(() => {
    const { active } = app.tabs;
    if (active?.kind !== "map" || active.connectionId !== part.connectionId) return false;
    if (active.offered) return sameNames(active.offered, part.names);
    return app.threads.conversations
      .madeInFront()
      .some((made) => made.kind === "areaNames" && sameNames(made.names, part.names));
  });
</script>

<AgentCard kind="Names" title="Names for {counted(part.names.length, 'area', 'areas')}">
  {#snippet buttons()}
    {#if connection && !used && !inFront}
      <button
        type="button"
        class="m-btn small"
        onclick={() => app.queries.showAreaNames(part.connectionId, part.names)}
      >
        Show on the map
      </button>
    {/if}
  {/snippet}
  {#snippet facts()}
    {used ? "In use on the map" : "For the map"}{connection ? ` of ${connection.name}` : ""}
  {/snippet}
  <dl>
    {#each part.names as { table, name }, at (at)}
      <div>
        <dt>{inert(table.name)}</dt>
        <dd>{inert(name)}</dd>
      </div>
    {/each}
  </dl>
</AgentCard>

<style>
  dl {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
    gap: 8px 16px;
    margin: 0;
  }
  dl > div {
    min-width: 0;
  }
  dt,
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  dt {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
</style>
