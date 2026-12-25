<script lang="ts">
  import { FolderOpen } from "@lucide/svelte";
  import type { FilePurpose } from "@mirno/contracts";
  import { useSetup } from "../../lib/setup/context";
  import Field from "./Field.svelte";

  interface Props {
    id: string;
    label: string;
    /** The key the problem is filed under. */
    field: string;
    purpose: FilePurpose;
    value: string;
    hint?: string;
    optional?: boolean;
  }

  let { id, label, field, purpose, value = $bindable(), hint, optional = false }: Props = $props();

  const setup = useSetup();
  const choosing = $derived(setup.choosing === purpose);
</script>

<Field {id} {label} {hint} {optional} error={setup.fields.of(field)}>
  {#snippet children(props)}
    <input
      id={props.id}
      class="m-input mono"
      type="text"
      autocomplete="off"
      spellcheck="false"
      aria-describedby={props.describedby}
      aria-invalid={props.invalid}
      bind:value
      oninput={() => setup.fields.clear(field)}
      onblur={() => setup.fields.leave(field)}
    />
  {/snippet}
  {#snippet beside()}
    <button
      type="button"
      class="m-btn"
      disabled={setup.choosing !== null}
      aria-label="Choose file for {label.toLowerCase()}"
      onclick={() => void setup.chooseFile(purpose)}
    >
      <FolderOpen size={16} aria-hidden="true" />
      {choosing ? "Waiting" : "Choose file…"}
    </button>
  {/snippet}
</Field>
