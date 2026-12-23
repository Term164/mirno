<script lang="ts">
  import type { HostKeyFinding } from "@mirno/contracts";
  import { ShieldAlert, ShieldQuestion } from "@lucide/svelte";
  import { useSetup } from "../../lib/setup/context";

  interface Props {
    finding: HostKeyFinding;
  }

  let { finding }: Props = $props();

  const setup = useSetup();
  const previous = $derived(setup.pins.changedFrom(finding));
  const changed = $derived(previous !== null);
  const blocked = $derived(changed && !setup.checkSession.keyChangeConfirmed);
</script>

<section
  class="card"
  data-kind={changed ? "changed" : "new"}
  role={changed ? "alert" : "group"}
  aria-labelledby="hostkey-title"
>
  <header>
    {#if changed}
      <ShieldAlert size={16} aria-hidden="true" />
    {:else}
      <ShieldQuestion size={16} aria-hidden="true" />
    {/if}
    <h3 id="hostkey-title">
      {changed ? "The SSH host key changed" : "Confirm the SSH host key"}
    </h3>
  </header>

  {#if changed}
    <p>
      This server now presents a different key than the one you pinned. That can mean it was
      rebuilt. It can also mean someone is standing between you and the server. Mirno has not logged
      in.
    </p>
  {:else}
    <p>
      Mirno stopped before logging in. Compare the fingerprint below with the one the server's owner
      gives you. If it matches, trust the key. If it does not, do not go on.
    </p>
  {/if}

  <dl>
    {#if previous}
      <dt>Pinned key</dt>
      <dd class="s-mono">{previous}</dd>
      <dt>Key it presents now</dt>
      <dd class="s-mono">{finding.fingerprint}</dd>
    {:else}
      <dt>Fingerprint</dt>
      <dd class="s-mono">{finding.fingerprint}</dd>
    {/if}
    <dt>Algorithm</dt>
    <dd>{finding.algorithm}</dd>
  </dl>

  <p class="how">
    To compare, ask the server's owner for the fingerprint, or have them run
    <code>ssh-keygen -lf</code> on the server's host key file and read the line that starts with SHA256.
  </p>

  {#if changed}
    <label class="s-choice">
      <input type="checkbox" bind:checked={setup.checkSession.keyChangeConfirmed} />
      The server's administrator confirmed that the key changed.
    </label>
  {/if}

  <div class="actions">
    <button
      type="button"
      class={["m-btn", changed && "danger", changed && !blocked && "solid"]}
      aria-disabled={blocked || setup.busy ? "true" : undefined}
      onclick={() => {
        if (!blocked && !setup.busy) void setup.acceptHostKey();
      }}
    >
      {changed
        ? "Replace the pinned key and continue"
        : "The fingerprint matches. Trust this key and continue"}
    </button>
    {#if blocked}
      <span class="why">Confirm the change with the administrator first.</span>
    {/if}
  </div>
</section>

<style>
  .card {
    --tone: var(--mirno-review);
    display: grid;
    gap: var(--mirno-space-2);
    padding: var(--mirno-space-3);
    border: 1px solid var(--mirno-rule);
    border-left: 3px solid var(--tone);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-review-wash);
  }
  .card[data-kind="changed"] {
    --tone: var(--mirno-production);
    background: var(--mirno-production-wash);
  }
  header {
    display: flex;
    align-items: center;
    gap: var(--mirno-space-2);
    color: var(--tone);
  }
  h3 {
    color: var(--mirno-ink);
    font-size: var(--mirno-text-chat);
  }
  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 4px var(--mirno-space-3);
    margin: 0;
  }
  dt {
    color: var(--mirno-muted);
    font-weight: 600;
  }
  dd {
    margin: 0;
  }
  .how {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  code {
    font-family: var(--mirno-font-mono);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mirno-space-2);
  }
  .actions .m-btn {
    white-space: normal;
    text-align: left;
  }
  .why {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
  }
</style>
