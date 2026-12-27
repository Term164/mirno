<script lang="ts">
  import { DIALECTS } from "@mirno/contracts";
  import { useSetup } from "../../lib/setup/context";
  import { engineLabel } from "../../lib/setup/form";

  const setup = useSetup();
</script>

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
</style>
