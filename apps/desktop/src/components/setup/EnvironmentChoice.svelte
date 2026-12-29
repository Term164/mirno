<script lang="ts">
  import { TriangleAlert } from "@lucide/svelte";
  import type { Environment } from "@mirno/contracts";
  import { environmentLabel } from "@mirno/views";
  import { useSetup } from "../../lib/setup/context";
  import { mayFollowReplaced } from "../../lib/setup/form";
  import ChoiceCard from "./ChoiceCard.svelte";
  import FieldError from "./FieldError.svelte";

  let { labelledby }: { labelledby: string } = $props();

  const setup = useSetup();
  const environment = $derived(setup.values.environment);
  const copy = $derived(environment === "sandbox" || environment === "productionDump");
  const several = $derived(setup.databases.several);
  const problem = $derived(setup.fields.of("environment"));

  function choose(next: Environment): void {
    setup.chooseEnvironment(next);
    setup.fields.leave("environment");
  }
</script>

<div
  class="cards"
  role="radiogroup"
  aria-labelledby={labelledby}
  aria-describedby={problem ? "environment-error" : undefined}
  aria-invalid={problem ? true : undefined}
>
  <ChoiceCard
    name="environment"
    title="Local"
    note="For development on this computer."
    checked={environment === "local"}
    onChoose={() => choose("local")}
  />
  <ChoiceCard
    name="environment"
    title="Test copy"
    note="Safe to change, or a production dump."
    checked={copy}
    onChoose={() => choose("productionDump")}
  >
    {#if copy}
      <label class="s-choice">
        <input
          type="checkbox"
          checked={environment === "productionDump"}
          onchange={(event) => choose(event.currentTarget.checked ? "productionDump" : "sandbox")}
        />
        <span>
          It holds a copy of production data
          <span class="note">Mirno then treats its rows as sensitive.</span>
        </span>
      </label>
    {/if}
  </ChoiceCard>
  <ChoiceCard
    name="environment"
    title="Production"
    note="Live data, strictest rules."
    checked={environment === "production"}
    onChoose={() => choose("production")}
  />
</div>
{#if problem}
  <FieldError id="environment-error" message={problem} />
{:else if environment === "unclassified" && setup.editing}
  <p class="s-note">Nobody has said yet. Mirno handles it like production.</p>
{/if}
{#if environment !== "unclassified" && mayFollowReplaced(setup.values)}
  <label class="s-choice">
    <input type="checkbox" bind:checked={setup.values.followsReplaced} />
    <span>
      {several ? "New copies replace these databases" : "New copies replace this database"}
      <span class="note">
        For a dump that is made again under the same name. Mirno goes on with the new copy when the
        server is the same. Access you gave when asked ends each time.{#if environment === "local"}
          {" "}Agents that may read without asking go on with the new copy.{/if}
      </span>
    </span>
  </label>
{/if}
{#if setup.lowering}
  <p class="warn" role="status">
    <TriangleAlert size={14} aria-hidden="true" />
    <span>
      This lowers the protection of {setup.original
        ? environmentLabel(setup.original.environment)
        : "this connection"}. When you save, Mirno asks you to confirm in its own dialog.
    </span>
  </p>
{/if}

<style>
  .cards {
    display: grid;
    gap: var(--mirno-space-2);
  }
  .warn {
    display: flex;
    gap: 6px;
    padding: var(--mirno-space-2) var(--mirno-space-3);
    border: 1px solid var(--mirno-rule);
    border-left: 3px solid var(--mirno-review);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-review-wash);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .warn :global(svg) {
    flex: none;
    margin-top: 1px;
    color: var(--mirno-review);
  }
</style>
