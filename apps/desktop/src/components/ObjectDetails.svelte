<script lang="ts">
  import type { CatalogRoutine, CatalogSequence, CatalogType, Connection } from "@mirno/contracts";
  import { inert } from "@mirno/views";
  import DefinitionText from "./DefinitionText.svelte";

  export type SchemaObject =
    | { kind: "routine"; routine: CatalogRoutine }
    | { kind: "type"; type: CatalogType }
    | { kind: "sequence"; sequence: CatalogSequence };

  let { object, connection }: { object: SchemaObject; connection: Connection } = $props();
</script>

{#if object.kind === "routine"}
  {const { routine } = $derived(object)}
  <h2>{inert(routine.name)}</h2>
  <p class="meta">
    {routine.kind} in {inert(routine.schema)}{routine.language
      ? ` · written in ${inert(routine.language)}`
      : ""}
  </p>
  {#if routine.comment}
    <p class="meta" title="Comment stored in the database. Shown as text only.">
      {inert(routine.comment)}
    </p>
  {/if}
  <dl>
    <dt>Takes</dt>
    <dd class="mono">{routine.arguments === "" ? "nothing" : inert(routine.arguments)}</dd>
    {#if routine.returns}
      <dt>Returns</dt>
      <dd class="mono">{inert(routine.returns)}</dd>
    {/if}
  </dl>
  <h3>Code</h3>
  {#if routine.kind === "aggregate"}
    <p class="meta">
      An aggregate is put together from other functions and has no code of its own.
    </p>
  {:else}
    <DefinitionText
      {connection}
      object={{
        kind: "routine",
        schema: routine.schema,
        name: routine.name,
        routine: routine.kind,
        arguments: routine.arguments,
      }}
      label="Code of {inert(routine.name)}"
    />
    <p class="meta">You can read it here. Mirno does not run it.</p>
  {/if}
{:else if object.kind === "type"}
  {const { type } = $derived(object)}
  <h2>{inert(type.name)}</h2>
  <p class="meta">type in {inert(type.schema)}</p>
  {#if type.shape.kind === "enum"}
    <h3>Values</h3>
    <ol>
      {#each type.shape.values as value (value)}<li class="mono">{inert(value)}</li>{/each}
    </ol>
    {#if !type.shape.complete}<p class="meta">It has more values than are listed here.</p>{/if}
  {:else}
    <dl>
      <dt>Based on</dt>
      <dd class="mono">{inert(type.shape.base)}</dd>
    </dl>
  {/if}
{:else}
  {const { sequence } = $derived(object)}
  <h2>{inert(sequence.name)}</h2>
  <p class="meta">sequence in {inert(sequence.schema)}</p>
  <dl>
    <dt>Numbers</dt>
    <dd class={sequence.owner ? "mono" : ""}>
      {sequence.owner ? inert(sequence.owner) : "no column"}
    </dd>
  </dl>
{/if}

<style>
  h2 {
    margin: 0;
    font-size: var(--mirno-text-heading);
    line-height: var(--mirno-leading-heading);
    overflow-wrap: anywhere;
  }
  h3 {
    margin: 24px 0 4px;
    font-size: var(--mirno-text-ui);
    font-weight: 600;
  }
  .meta {
    margin: 4px 0 0;
    color: var(--mirno-muted);
  }
  dl {
    display: grid;
    grid-template-columns: max-content minmax(0, 1fr);
    gap: 4px 16px;
    margin: 16px 0 0;
  }
  dt {
    color: var(--mirno-muted);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  ol {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    padding: 2px 0;
  }
  .mono {
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-code);
  }
</style>
