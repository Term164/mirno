<script lang="ts">
  import { ShieldQuestion } from "@lucide/svelte";
  import type { GrantAction } from "@mirno/contracts";
  import { TargetBadge } from "@mirno/views";
  import { useApp } from "../context";
  import { sentenceCase } from "../lib/text";
  import type { AccessCardState } from "../lib/state/conversation.svelte";

  let { card }: { card: AccessCardState } = $props();
  const app = useApp();

  const request = $derived(card.request);
  const connection = $derived(app.connection(request.target.connectionId));
  const catalog = $derived(app.catalogs.get(request.target.connectionId)?.catalog ?? null);

  const ACTION_TEXT: Record<GrantAction, string> = {
    readMetadata: "Read table and column definitions",
    runQuery: "Run read-only queries",
    shareWithProvider: "Send rows to the model provider",
    showInHost: "Show results in this window",
  };

  const columns = $derived.by(() => {
    if (!catalog) return [] as { key: string; label: string }[];
    const wanted = request.tables.length > 0 ? request.tables : null;
    return catalog.tables
      .filter((t) =>
        wanted ? wanted.some((w) => w.schema === t.schema && w.name === t.name) : true,
      )
      .flatMap((t) =>
        t.columns.map((c) => ({
          key: `${t.schema}.${t.name}.${c.name}`,
          label: `${t.name}.${c.name}`,
        })),
      );
  });

  let denied = $state(new Set<string>());
  const pending = $derived(card.decision === "pending");

  function toggleColumn(key: string): void {
    const next = new Set(denied);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    denied = next;
  }

  const deniedList = $derived(
    columns.filter((c) => denied.has(c.key)).map((c) => c.label.split(".").slice(-1)[0] ?? c.label),
  );
</script>

<section class="card" aria-label="Access request" data-decision={card.decision}>
  <header>
    <ShieldQuestion size={18} aria-hidden="true" />
    <h3>{request.actor.kind === "agent" ? "An agent" : "A client"} is asking for access</h3>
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
    <dt>Tables</dt>
    <dd>
      {#if request.tables.length === 0}
        Every table the restricted reader can see
      {:else}
        <ul class="inline">
          {#each request.tables as t (`${t.schema}.${t.name}`)}<li>
              <code>{t.schema}.{t.name}</code>
            </li>{/each}
        </ul>
      {/if}
    </dd>
    <dt>Actions</dt>
    <dd>
      <ul>
        {#each request.actions as action (action)}<li>{ACTION_TEXT[action]}</li>{/each}
      </ul>
    </dd>
    <dt>Provider</dt>
    <dd>
      {#if request.leavesDevice}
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
        {#each columns as column (column.key)}
          <label>
            <input
              type="checkbox"
              checked={denied.has(column.key)}
              onchange={() => toggleColumn(column.key)}
            />
            {column.label}
          </label>
        {/each}
      </div>
    </fieldset>
  {/if}

  {#if card.error}<p class="error" role="alert">{card.error.message}</p>{/if}

  {#if pending}
    {#if card.confirming}
      <p class="wait" role="status">Confirm in the Mirno dialog.</p>
    {/if}
    <div class="buttons">
      <button
        type="button"
        class="deny-btn"
        onclick={() => void app.resolveAccess(request.id, false, [])}
      >
        Deny
      </button>
      <button
        type="button"
        class="allow"
        disabled={card.confirming}
        onclick={() => void app.resolveAccess(request.id, true, deniedList)}
      >
        Allow…
      </button>
    </div>
  {:else if card.decision === "allowed"}
    <p class="done ok" role="status">
      <strong>Allowed.</strong> This grant ends automatically and can be revoked in Settings.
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
  .card[data-decision="denied"] {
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
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .buttons button {
    min-height: 28px;
    padding: 0 16px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
    color: var(--mirno-ink);
    font-weight: 600;
  }
  .buttons button:hover:not(:disabled) {
    background: var(--mirno-hover);
  }
  .allow {
    border-color: var(--mirno-accent);
    color: var(--mirno-accent);
  }
  .buttons button:disabled {
    opacity: 0.6;
    cursor: wait;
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
