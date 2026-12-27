<script lang="ts">
  import { usesChangePassword } from "../../lib/setup/form";
  import { useSetup } from "../../lib/setup/context";
  import DroppedSecret from "./DroppedSecret.svelte";
  import Field from "./Field.svelte";
  import SecretField from "./SecretField.svelte";

  const setup = useSetup();
</script>

<section aria-labelledby="sec-change-account">
  <h2 id="sec-change-account">Account for changes</h2>
  <p class="intro">
    Mirno signs in with this account only to make a change you approved. Without one, this
    connection only reads.
  </p>

  <Field
    id="setup-change-user"
    label="User name for changes"
    optional
    hint="Use another account than the one above. It needs the right to read and update rows, and on a Local connection to add and delete them."
    error={setup.fields.of("changeUser")}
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
        bind:value={setup.values.changeUser}
        onblur={() => setup.fields.leave("changeUser")}
      />
    {/snippet}
  </Field>

  {#if usesChangePassword(setup.values)}
    <SecretField id="setup-change-password" kind="changePassword" label="Password for changes" />
  {/if}
  <DroppedSecret kind="changePassword" name="password for changes" />
</section>

<style>
  .intro {
    color: var(--mirno-muted);
  }
</style>
