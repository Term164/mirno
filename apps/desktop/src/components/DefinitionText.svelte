<script lang="ts">
  import {
    toServiceError,
    type Connection,
    type DefinedObject,
    type ObjectDefinition,
    type ServiceError,
  } from "@mirno/contracts";
  import { SqlView, StateNotice, inert } from "@mirno/views";
  import { useApp } from "../context";

  interface Props {
    connection: Connection;
    object: DefinedObject;
    /** What it is called for a screen reader, such as "Code of touch". */
    label: string;
  }

  /** The code of a view, a function or a trigger. It is read when this is drawn, and never run. */
  let { connection, object, label }: Props = $props();
  const app = useApp();

  type Read =
    | { status: "loading" }
    | { status: "ready"; definition: ObjectDefinition }
    | { status: "error"; error: ServiceError };
  let read = $state.raw<Read>({ status: "loading" });
  let attempt = $state(0);

  $effect(() => {
    void attempt;
    let current = true;
    read = { status: "loading" };
    app.connections.definition(connection.id, object).then(
      (definition) => {
        if (current) read = { status: "ready", definition };
      },
      (error: unknown) => {
        if (current) read = { status: "error", error: toServiceError(error) };
      },
    );
    return () => (current = false);
  });
</script>

{#if read.status === "loading"}
  <p class="note" role="status">Reading the code.</p>
{:else if read.status === "error"}
  <StateNotice
    tone="review"
    title="The code could not be read"
    body={read.error.message}
    live="status"
    compact
    actions={[{ label: "Try again", onclick: () => (attempt += 1) }]}
  />
{:else if read.definition.sql === null}
  <p class="note">The database did not give the code to this account.</p>
{:else}
  <div class="code">
    <SqlView sql={inert(read.definition.sql)} dialect={connection.dialect} {label} />
  </div>
  {#if read.definition.truncated}
    <p class="note">This is only the start. The rest is too long to show.</p>
  {/if}
{/if}

<style>
  .note {
    margin: 4px 0 0;
    color: var(--mirno-muted);
  }
  .code {
    overflow: hidden;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-card);
  }
</style>
