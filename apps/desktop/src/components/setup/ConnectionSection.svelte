<script lang="ts">
  import { tick } from "svelte";
  import { TriangleAlert } from "@lucide/svelte";
  import { environmentLabel } from "@mirno/views";
  import { DIALECTS, ENVIRONMENTS } from "@mirno/contracts";
  import { engineLabel } from "../../lib/setup/form";
  import { useSetup } from "../../lib/setup/context";
  import Field from "./Field.svelte";
  import ProjectField from "./ProjectField.svelte";

  const setup = useSetup();
  let seenName = 0;

  $effect(() => {
    if (setup.focusName === seenName) return;
    seenName = setup.focusName;
    void tick().then(() => document.getElementById("setup-name")?.focus());
  });

  const ENVIRONMENT_HINT = {
    local: "A database on this computer.",
    sandbox: "A copy that is safe to change.",
    productionDump: "A snapshot of production. It may hold sensitive data.",
    production: "The live database. Mirno labels it Production wherever a query can run.",
    unclassified: "Unknown is treated like production until you choose.",
  } as const;
</script>

<section aria-labelledby="sec-connection">
  <h2 id="sec-connection">Connection</h2>

  <ProjectField />

  <Field id="setup-name" label="Name" error={setup.problem("name")}>
    {#snippet children({ id, describedby, invalid })}
      <input
        {id}
        class="m-input"
        type="text"
        autocomplete="off"
        spellcheck="false"
        aria-describedby={describedby}
        aria-invalid={invalid}
        bind:value={setup.values.name}
        oninput={() => setup.clearProblem("name")}
        onblur={() => setup.touch("name")}
      />
    {/snippet}
  </Field>

  <fieldset class="engine">
    <legend>Engine</legend>
    <div class="choices" role="radiogroup" aria-describedby="engine-note">
      {#each DIALECTS as engine (engine)}
        <label class={["s-choice", setup.editing && setup.values.engine !== engine && "disabled"]}>
          <input
            type="radio"
            name="engine"
            value={engine}
            checked={setup.values.engine === engine}
            disabled={setup.editing}
            onchange={() => setup.setEngine(engine)}
          />
          {engineLabel(engine)}
        </label>
      {/each}
    </div>
    {#if setup.editing}
      <p id="engine-note" class="hint">
        The engine cannot change. Add a new connection to use another engine.
      </p>
    {:else}
      <p id="engine-note" class="hint">Mirno reads the database through this engine.</p>
    {/if}
  </fieldset>

  <Field
    id="setup-environment"
    label="Environment"
    hint={ENVIRONMENT_HINT[setup.values.environment]}
  >
    {#snippet children({ id, describedby })}
      <select
        {id}
        class="m-input"
        aria-describedby={describedby}
        bind:value={setup.values.environment}
      >
        {#each ENVIRONMENTS as environment (environment)}
          <option value={environment}>{environmentLabel(environment)}</option>
        {/each}
      </select>
    {/snippet}
  </Field>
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
</section>

<style>
  .engine {
    margin: 0;
    padding: 0;
    border: 0;
    display: grid;
    gap: 4px;
  }
  legend {
    padding: 0;
    font-weight: 600;
    margin-bottom: 4px;
  }
  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: var(--mirno-space-1) var(--mirno-space-4);
  }
  .hint {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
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
