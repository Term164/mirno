<script lang="ts">
  import { tick } from "svelte";
  import { useSetup } from "../../lib/setup/context";
  import Field from "./Field.svelte";

  const setup = useSetup();

  const several = $derived(setup.databases.several);

  $effect(() =>
    setup.focusName.consume(() => {
      void tick().then(() => document.getElementById("setup-name")?.focus());
    }),
  );
</script>

<Field
  id="setup-name"
  label={several ? "Name of the server" : "Name"}
  hint={several ? "The databases are listed under it, each by its own name." : undefined}
  error={setup.fields.of("name")}
>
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
      oninput={() => setup.fields.clear("name")}
      onblur={() => setup.fields.leave("name")}
    />
  {/snippet}
</Field>
