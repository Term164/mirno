<script lang="ts">
  import type { Connection } from "@mirno/contracts";
  import { StateNotice, counted, environmentLabel } from "@mirno/views";
  import { useSetup } from "../../lib/setup/context";
  import { addedText, namesText, openLabel } from "../../lib/setup/text";
  import DatabaseList from "./DatabaseList.svelte";

  /** More databases of the server of a stored connection. */
  let { onOpen }: { onOpen: (connection: Connection) => void } = $props();

  const setup = useSetup();
  const { databases } = setup;
  const blocker = $derived(setup.addBlocker);
  const count = $derived(databases.picked.length);
  /** Only a stored connection can be added to, so what counts is what is stored. */
  const stored = $derived(setup.original ?? setup.values);
  const label = $derived(environmentLabel(stored.environment));
  const toOpen = $derived(setup.added ? setup.toOpen : null);
  const others = $derived(namesText(setup.sameServer));
</script>

<section aria-labelledby="sec-others">
  <h2 id="sec-others">Other databases on this server</h2>
  {#if setup.sameServer.length > 0}
    <p class="muted">
      Added already: {others}. When you change the address or the login here, those that use the
      same ones change too.
    </p>
  {/if}
  {#if setup.added}
    <StateNotice
      tone={setup.added.failed ? "review" : "success"}
      compact
      title="Added {counted(setup.added.connections.length, 'database', 'databases')}"
      body={addedText(setup.added)}
      actions={toOpen ? [{ label: openLabel(toOpen), onclick: () => onOpen(toOpen) }] : []}
    />
  {/if}
  {#if databases.names === null}
    <p class="muted">Mirno has to connect to list them.</p>
    <button
      type="button"
      class="m-btn"
      aria-disabled={setup.checkBlocker ? "true" : undefined}
      onclick={() => void setup.check({ quietly: true })}
    >
      {setup.checkSession.checking ? "Connecting" : "List the databases"}
    </button>
  {:else if databases.names.length === 0}
    <p class="muted">There is no other database that this login can open.</p>
  {:else}
    <DatabaseList labelledby="sec-others" />
    <p class="muted">
      They are added as {label}, like this connection, with its address, login and hidden columns.
      {#if stored.followsReplaced}New copies replace them too.{/if}
      Agents never read them without asking you. Add databases of another kind as a new connection.
    </p>
    <button
      type="button"
      class="m-btn"
      aria-disabled={blocker || count === 0 ? "true" : undefined}
      aria-describedby={blocker ? "add-blocker" : undefined}
      onclick={() => void setup.addOthers()}
    >
      {count === 0 ? "Add databases" : `Add ${counted(count, "database", "databases")}`}
    </button>
    {#if blocker && !setup.busy}<p id="add-blocker" class="muted">{blocker}</p>{/if}
  {/if}
</section>

<style>
  .muted {
    color: var(--mirno-muted);
    overflow-wrap: anywhere;
  }
  button {
    justify-self: start;
  }
</style>
