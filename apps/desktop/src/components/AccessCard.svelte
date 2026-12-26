<script lang="ts">
  import { ShieldQuestion } from "@lucide/svelte";
  import { defaults } from "@mirno/contracts";
  import { TargetBadge, counted, inert } from "@mirno/views";
  import { untrack } from "svelte";
  import { useApp, useUi } from "../context";
  import {
    actionLabel,
    coversConversation,
    hideableColumns,
    tablesText,
  } from "../lib/rules/grants";
  import { appear } from "../lib/motion";
  import { tableKey } from "../lib/sql";
  import { shortcutLabel } from "../lib/shortcuts";
  import { sentenceCase } from "../lib/text";
  import type { AccessCardState } from "../lib/state/access.svelte";

  let { card }: { card: AccessCardState } = $props();
  const app = useApp();
  const ui = useUi();

  let section: HTMLElement;
  let deny = $state<HTMLButtonElement>();
  let allow = $state<HTMLButtonElement>();
  /** Where the person was when they came here with the keyboard. They go back there afterwards. */
  let cameFrom: HTMLElement | null = null;

  const request = $derived(card.request);
  const connection = $derived(app.connection(request.target.connectionId));
  const loaded = $derived(app.connections.catalogs.get(request.target.connectionId));
  const catalog = $derived(loaded?.catalog ?? null);

  const program = $derived(request.actor.kind === "externalClient" ? request.actor.name : null);
  const project = $derived(app.projects.find((p) => p.id === request.target.projectId));

  const allColumns = $derived(hideableColumns(catalog, request.tables));
  /** What the person can still decide, and what is hidden whatever they decide. */
  const columns = $derived(allColumns.filter((column) => !column.restricted));
  const alwaysHidden = $derived(allColumns.filter((column) => column.restricted));

  let denied = $state(new Set<string>());
  /** Whether the list of columns is open. */
  let choosing = $state(false);
  const numberOf = (count: number) => counted(count, "column", "columns");
  const pending = $derived(card.decision === "pending");
  const minutes = Math.ceil(defaults.grants.defaultTtlSeconds / 60);

  // A question never takes the focus by itself: the next key would answer it. The person comes here.
  $effect(() => {
    if (ui.answering !== request.id || !deny) return;
    const button = deny;
    untrack(() => {
      ui.answering = null;
      const { activeElement } = document;
      if (activeElement instanceof HTMLElement && !section.contains(activeElement))
        cameFrom = activeElement;
      section.scrollIntoView({ block: "nearest" });
      button.focus({ preventScroll: true });
    });
  });

  $effect(() => {
    if (!pending) goBack();
  });

  /** Unless the person went somewhere else meanwhile. */
  function goBack(): void {
    const { activeElement } = document;
    const here = activeElement === document.body || section.contains(activeElement);
    if (here && cameFrom?.isConnected) cameFrom.focus();
    cameFrom = null;
  }

  function onKey(event: KeyboardEvent): void {
    if (event.key === "Escape" && cameFrom) {
      event.preventDefault();
      goBack();
    } else if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
      const next = event.key === "ArrowLeft" ? deny : allow;
      event.preventDefault();
      next?.focus();
    }
  }

  function toggleColumn(name: string): void {
    const next = new Set(denied);
    if (next.has(name)) next.delete(name);
    else next.add(name);
    denied = next;
  }
</script>

<section
  class="card mirno-exact"
  bind:this={section}
  aria-label="Access request"
  data-decision={card.decision}
>
  <header>
    <ShieldQuestion size={18} aria-hidden="true" />
    <h2>{app.access.whoAsks(request)} is asking for access</h2>
  </header>
  <p class="reason">{sentenceCase(request.reason)}</p>
  {#if connection}
    <TargetBadge
      environment={connection.environment}
      permission={connection.permission}
      snapshotAt={connection.snapshotAt ?? null}
      name={connection.name}
      showName
    />
  {/if}

  <dl>
    {#if program}
      <dt>Project</dt>
      <dd>{project?.name ?? "Unknown"}</dd>
    {/if}
    <dt>Tables</dt>
    <dd>
      {#if request.tables.length === 0}
        {tablesText(request.tables)}
      {:else}
        <ul class="inline">
          {#each request.tables as t (tableKey(t))}<li>
              <code>{inert(tableKey(t))}</code>
            </li>{/each}
        </ul>
      {/if}
    </dd>
    <dt>Actions</dt>
    <dd>
      <ul>
        {#each request.actions as action (action)}<li>
            {inert(actionLabel(action, request.actor))}
          </li>{/each}
      </ul>
    </dd>
    <dt>{program ? "Program" : "Provider"}</dt>
    <dd>
      {#if program}
        <strong>
          {program}. Rows you allow go to this program. Mirno cannot see where it sends them.
        </strong>
      {:else if request.leavesDevice}
        <strong>
          {request.providerName ?? "A remote provider"}. Rows you allow leave this device.
        </strong>
      {:else}
        {request.providerName ?? "On this device"}. Nothing leaves this device.
      {/if}
    </dd>
  </dl>

  {#if pending && coversConversation(request)}
    <p class="once">
      Mirno asks once for this conversation, because this connection is marked Local. The access
      ends after {minutes} minutes.
      {#if connection?.userDefined}
        <button
          type="button"
          class="link"
          onclick={() => void app.openConnectionSettings(connection)}
        >
          Stop asking on this connection
        </button>
      {/if}
    </p>
  {/if}
  {#if pending && alwaysHidden.length > 0}
    <p class="always">
      Always hidden from agents and programs:
      {#each alwaysHidden as column, i (column.name)}{i > 0 ? ", " : ""}<code>
          {inert(column.name)}
        </code>{/each}.
    </p>
  {/if}
  {#if pending && columns.length > 0}
    <!-- Folded, so that the decision below stays in view. It says how much is shared. -->
    <details bind:open={choosing}>
      <summary>
        {denied.size === 0
          ? `Includes ${numberOf(columns.length)}. Choose columns to hide`
          : `Keeps ${numberOf(denied.size)} hidden. Choose others`}
      </summary>
      <fieldset class="cols" disabled={card.confirming} aria-label="Keep these columns hidden">
        {#each columns as column (column.name)}
          <label>
            <input
              type="checkbox"
              checked={denied.has(column.name)}
              onchange={() => toggleColumn(column.name)}
            />
            <span>
              {inert(column.name)} <span class="in">in {inert(column.tables.join(", "))}</span>
            </span>
          </label>
        {/each}
      </fieldset>
    </details>
  {:else if pending && !catalog}
    <!-- Reading them connects to the database, so only the person starts it. -->
    <p class="load">
      {#if loaded?.status === "error"}
        The columns could not be read. {loaded.error?.message ?? ""}
      {/if}
      <button
        type="button"
        class="m-btn"
        disabled={loaded?.status === "loading" || card.confirming}
        onclick={() => {
          choosing = true;
          void app.connections.loadCatalog(request.target.connectionId);
        }}
      >
        {loaded?.status === "loading" ? "Reading columns…" : "Choose columns to hide"}
      </button>
    </p>
  {/if}

  {#if card.error}<p class="m-error" role="alert">{card.error.message}</p>{/if}

  {#if pending}
    {#if card.confirming}
      <p class="wait" role="status">Confirm in the Mirno dialog.</p>
    {/if}
    <div class="buttons">
      {#if app.access.next === card}
        <span class="keys">{shortcutLabel("answerAccess")} to answer with the keyboard</span>
      {/if}
      <button
        type="button"
        class="m-btn"
        bind:this={deny}
        onkeydown={onKey}
        onclick={() => void app.access.resolve(request.id, false, [])}
      >
        Deny
      </button>
      <button
        type="button"
        class="m-btn accent"
        bind:this={allow}
        onkeydown={onKey}
        disabled={card.confirming}
        onclick={() => void app.access.resolve(request.id, true, [...denied])}
      >
        Allow…
      </button>
    </div>
  {:else if card.decision === "allowed"}
    <p class="done ok" role="status" in:appear>
      <strong>Allowed.</strong> This grant ends automatically and can be revoked in Settings.
    </p>
  {:else if card.decision === "expired"}
    <p class="done" role="status" in:appear>
      <strong>Expired.</strong> Nobody answered in time. Nothing was shared.
    </p>
  {:else}
    <p class="done" role="status" in:appear><strong>Denied.</strong> Nothing was shared.</p>
  {/if}
</section>

<style>
  .card {
    display: grid;
    gap: 8px;
    padding: 12px;
    border: 1px solid var(--mirno-edge);
    border-left: 3px solid var(--mirno-review);
    border-radius: var(--mirno-radius-card);
    background: var(--mirno-surface);
  }
  .card[data-decision="allowed"] {
    border-left-color: var(--mirno-success);
  }
  .card[data-decision="denied"],
  .card[data-decision="expired"] {
    border-left-color: var(--mirno-muted);
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  h2 {
    font-size: var(--mirno-text-chat);
    font-weight: 700;
  }
  .reason,
  .once {
    margin: 0;
  }
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 4px 12px;
    margin: 0;
  }
  dt {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    font-weight: 600;
  }
  dd {
    margin: 0;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .inline {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 8px;
    padding: 0;
    list-style: none;
  }
  code {
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-code);
  }
  .link {
    min-height: var(--mirno-hit);
    padding: 0;
    border: 0;
    background: none;
    color: var(--mirno-accent);
    font: inherit;
    font-weight: 600;
    cursor: pointer;
  }
  summary {
    min-height: var(--mirno-hit);
    color: var(--mirno-accent);
    font-size: var(--mirno-text-meta);
    font-weight: 600;
    cursor: pointer;
  }
  .cols {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 12px;
    max-height: 168px;
    margin: 0;
    padding: 4px 8px 8px;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    overflow: auto;
  }
  .always {
    margin: 0;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .cols label {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-height: var(--mirno-hit);
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
  }
  .load {
    margin: 0;
  }
  .in {
    color: var(--mirno-muted);
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: flex-end;
    gap: 8px;
  }
  .keys {
    margin-right: auto;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
  .m-btn {
    padding-inline: var(--mirno-space-4);
  }
  .wait {
    margin: 0;
    font-weight: 600;
    color: var(--mirno-info);
  }
  .done {
    margin: 0;
  }
</style>
