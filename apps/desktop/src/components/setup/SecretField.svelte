<script lang="ts">
  import { CircleAlert, Info } from "@lucide/svelte";
  import { secretName, type SecretKind } from "../../lib/setup/secret-input";
  import { useSetup } from "../../lib/setup/context";
  import { secretStateText } from "../../lib/setup/text";

  interface Props {
    id: string;
    kind: SecretKind;
    label: string;
  }

  let { id, kind, label }: Props = $props();

  const setup = useSetup();
  const state = $derived(setup.secrets.state(kind));
  const input = $derived(setup.secrets.input(kind));
  const problem = $derived(setup.fields.of(kind));
  const showInput = $derived(state === "notSet" || input.change === "set");
  const name = $derived(secretName(kind));

  const describedby = $derived(
    [`${id}-state`, problem ? `${id}-error` : null].filter(Boolean).join(" "),
  );
</script>

<div class="secret" role="group" aria-labelledby="{id}-label" aria-describedby={describedby}>
  <span id="{id}-label" class="label">{label}</span>

  <p id="{id}-state" class="state" data-state={state}>
    {#if state === "missing" || state === "unavailable"}
      <CircleAlert size={14} aria-hidden="true" />
    {:else}
      <Info size={14} aria-hidden="true" />
    {/if}
    <span>{secretStateText(kind, state)}</span>
  </p>

  {#if state !== "notSet"}
    <div class="options" role="radiogroup" aria-label="What to do with the {name}">
      <label class="s-choice">
        <input
          type="radio"
          name="{id}-change"
          checked={input.change === "keep"}
          onchange={() => setup.chooseSecretOption(kind, "keep")}
        />
        Keep it
      </label>
      <label class="s-choice">
        <input
          type="radio"
          name="{id}-change"
          checked={input.change === "set"}
          onchange={() => setup.chooseSecretOption(kind, "set")}
        />
        Enter a new one
      </label>
      <label class="s-choice">
        <input
          type="radio"
          name="{id}-change"
          checked={input.change === "clear"}
          onchange={() => setup.chooseSecretOption(kind, "clear")}
        />
        <span>
          Remove it
          <span class="note">Mirno forgets it and tries to log in without one.</span>
        </span>
      </label>
    </div>
  {/if}

  {#if showInput}
    <div class="entry">
      <label for={id} class="entry-label">
        {state === "notSet" ? `${label} (optional)` : `New ${name}`}
      </label>
      <input
        {id}
        class="m-input"
        type="password"
        autocomplete="new-password"
        autocapitalize="off"
        spellcheck="false"
        data-1p-ignore
        data-lpignore="true"
        data-form-type="other"
        aria-invalid={problem ? true : undefined}
        aria-describedby={describedby}
        value={input.text}
        oninput={(event) => setup.typeSecret(kind, event.currentTarget.value)}
        onblur={() => setup.fields.leave(kind)}
      />
    </div>
  {/if}

  {#if problem}
    <p id="{id}-error" class="error">
      <CircleAlert size={14} aria-hidden="true" />
      <span>{problem}</span>
    </p>
  {/if}
</div>

<style>
  .secret {
    display: grid;
    gap: var(--mirno-space-2);
  }
  .label {
    font-weight: 600;
  }
  .state {
    display: flex;
    gap: 6px;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .state :global(svg) {
    flex: none;
    margin-top: 1px;
  }
  .state[data-state="missing"],
  .state[data-state="unavailable"] {
    color: var(--mirno-review);
    font-weight: 600;
  }
  .options {
    display: grid;
  }
  .entry {
    display: grid;
    gap: 4px;
  }
  .entry-label {
    font-weight: 600;
  }
  .error {
    display: flex;
    gap: 6px;
    color: var(--mirno-production);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .error :global(svg) {
    flex: none;
    margin-top: 1px;
  }
</style>
