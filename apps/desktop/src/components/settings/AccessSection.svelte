<script lang="ts">
  import { formatUtc, inert } from "@mirno/views";
  import { useApp } from "../../context";
  import { followsSetting } from "../../lib/rules/agent-reads";
  import { describeGrant, splitGrants } from "../../lib/rules/grants";

  const app = useApp();

  const split = $derived(splitGrants(app.access.grants, app.clock.now));

  function connectionName(id: string): string {
    return app.connection(id)?.name ?? "Removed connection";
  }
</script>

<div class="section">
  <h3>Active grants</h3>
  {#if split.active.length === 0}
    <p class="muted">
      No agent or program can read anything right now. Access is asked for when one needs it.
    </p>
  {/if}
  <ul class="grants">
    {#each split.active as grant (grant.id)}
      {const text = $derived(describeGrant(grant))}
      {const connection = $derived(app.connection(grant.connectionId))}
      {const set = $derived(followsSetting(grant, connection))}
      <li>
        <div>
          <strong>{connectionName(grant.connectionId)}</strong>
          <span class="muted">· {inert(text.actor)}</span>
          <p class="detail">
            {inert(text.tables)}
            · {inert(text.actions)}
            {#if text.hidden}
              · hidden columns: {inert(text.hidden)}{/if}
          </p>
          <p class="detail">
            {#if set}
              Reads without asking, as you decided for this connection.
            {:else}
              Expires {formatUtc(grant.expiresAt)}
            {/if}
          </p>
        </div>
        {#if set && connection}
          <button
            type="button"
            class="m-btn"
            onclick={() => void app.openConnectionSettings(connection)}
          >
            Connection settings
          </button>
        {:else}
          <button
            type="button"
            class="m-btn"
            onclick={() => void app.access.revokeGrant(grant.id)}
            aria-label="Revoke access to {connectionName(grant.connectionId)}"
          >
            Revoke
          </button>
        {/if}
      </li>
    {/each}
  </ul>
  {#if split.past.length > 0}
    <h3>Ended</h3>
    <ul class="grants past">
      {#each split.past as grant (grant.id)}
        <li>
          <div>
            {connectionName(grant.connectionId)}
            <span class="muted">
              · {grant.revokedAt
                ? `revoked ${formatUtc(grant.revokedAt)}`
                : `expired ${formatUtc(grant.expiresAt)}`}
            </span>
          </div>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .section {
    display: grid;
    gap: 12px;
    align-content: start;
  }
  h3 {
    font-size: var(--mirno-text-chat);
  }
  .muted,
  .detail {
    margin: 0;
    color: var(--mirno-muted);
  }
  .detail {
    font-size: var(--mirno-text-meta);
    overflow-wrap: anywhere;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
    display: grid;
    gap: 8px;
  }
  .grants li {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    padding: 8px 12px;
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
  }
  .grants.past li {
    border-style: dashed;
  }
  .m-btn {
    align-self: start;
  }
</style>
