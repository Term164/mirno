<script lang="ts">
  import { ShieldQuestion } from "@lucide/svelte";
  import type { GrantAction } from "@mirno/contracts";
  import { TargetBadge, inert } from "@mirno/views";
  import { useApp } from "../context";
  import { sentenceCase } from "../lib/text";
  import type { AccessCardState } from "../lib/state/access.svelte";

  let { card }: { card: AccessCardState } = $props();
  const app = useApp();

  const request = $derived(card.request);
  const connection = $derived(app.connection(request.target.connectionId));
  const loaded = $derived(app.connections.catalogs.get(request.target.connectionId));
  const catalog = $derived(loaded?.catalog ?? null);

  const program = $derived(request.actor.kind === "externalClient" ? request.actor.name : null);
  const project = $derived(app.projects.find((p) => p.id === request.target.projectId));

  const actionText: Record<GrantAction, string> = $derived({
    readMetadata: "Read table and column definitions",
    runQuery: "Run read-only queries",
    shareWithProvider: `Send rows to ${program ?? "the model provider"}`,
    showInHost: `Show results in ${program ?? "this window"}`,
  });

  /** Column names with the tables that have them. A grant hides a name in every table. */
  const columns = $derived.by(() => {
    const byName = new Map<string, string[]>();
    const wanted = request.tables.length > 0 ? request.tables : null;
    for (const table of catalog?.tables ?? []) {
      if (wanted && !wanted.some((w) => w.schema === table.schema && w.name === table.name))
        continue;
      for (const column of table.columns)
        byName.set(column.name, [...(byName.get(column.name) ?? []), table.name]);
    }
    return [...byName].map(([name, tables]) => ({ name, tables }));
  });

  let denied = $state(new Set<string>());
  const pending = $derived(card.decision === "pending");

  function toggleColumn(name: string): void {
    const next = new Set(denied);
    if (next.has(name)) next.delete(name);
    else next.add(name);
    denied = next;
  }
</script>

<section class="card" aria-label="Access request" data-decision={card.decision}>
  <header>
    <ShieldQuestion size={18} aria-hidden="true" />
    <h3>{program ?? "An agent"} is asking for access</h3>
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
        Every table the restricted reader can see
      {:else}
        <ul class="inline">
          {#each request.tables as t (`${t.schema}.${t.name}`)}<li>
              <code>{inert(`${t.schema}.${t.name}`)}</code>
            </li>{/each}
        </ul>
      {/if}
    </dd>
    <dt>Actions</dt>
    <dd>
      <ul>
        {#each request.actions as action (action)}<li>{actionText[action]}</li>{/each}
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

  {#if pending && columns.length > 0}
    <fieldset class="deny" disabled={card.confirming}>
      <legend>Keep these columns hidden</legend>
      <div class="cols">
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
      </div>
    </fieldset>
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
        onclick={() => void app.connections.loadCatalog(request.target.connectionId)}
      >
        {loaded?.status === "loading" ? "Reading columns…" : "Choose columns to hide"}
      </button>
    </p>
  {/if}

  {#if card.error}<p class="error" role="alert">{card.error.message}</p>{/if}

  {#if pending}
    {#if card.confirming}
      <p class="wait" role="status">Confirm in the Mirno dialog.</p>
    {/if}
    <div class="buttons">
      <button
        type="button"
        class="m-btn"
        onclick={() => void app.access.resolve(request.id, false, [])}
      >
        Deny
      </button>
      <button
        type="button"
        class="m-btn accent"
        disabled={card.confirming}
        onclick={() => void app.access.resolve(request.id, true, [...denied])}
      >
        Allow…
      </button>
    </div>
  {:else if card.decision === "allowed"}
    <p class="done ok" role="status">
      <strong>Allowed.</strong> This grant ends automatically and can be revoked in Settings.
    </p>
  {:else if card.decision === "expired"}
    <p class="done" role="status">
      <strong>Expired.</strong> Nobody answered in time. Nothing was shared.
    </p>
  {:else}
    <p class="done" role="status"><strong>Denied.</strong> Nothing was shared.</p>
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
    border-left-color: var(--mirno-success, var(--mirno-accent));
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
  h3 {
    font-size: var(--mirno-text-chat);
    font-weight: 700;
  }
  .reason {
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
  .deny {
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    padding: 4px 8px 8px;
  }
  legend {
    padding: 0 4px;
    font-size: var(--mirno-text-meta);
    font-weight: 600;
  }
  .cols {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 12px;
    max-height: 96px;
    overflow: auto;
  }
  .cols label {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-height: 24px;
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
    justify-content: flex-end;
    gap: 8px;
  }
  .m-btn {
    padding-inline: var(--mirno-space-4);
  }
  .wait {
    margin: 0;
    font-weight: 600;
    color: var(--mirno-info);
  }
  .error {
    margin: 0;
    color: var(--mirno-production);
    font-weight: 600;
  }
  .done {
    margin: 0;
  }
</style>
