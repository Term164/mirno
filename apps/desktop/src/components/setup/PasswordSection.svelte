<script lang="ts">
  import { StateNotice } from "@mirno/views";
  import { useSetup } from "../../lib/setup/context";
  import SecretField from "./SecretField.svelte";

  const setup = useSetup();
  const storage = $derived(setup.secureStorage);
</script>

<section aria-labelledby="sec-password">
  <h2 id="sec-password">Password</h2>

  <SecretField id="setup-password" kind="password" label="Password" />

  {#if !storage.available}
    <StateNotice
      tone="review"
      compact
      title="Secure storage is not available"
      body={storage.reason ?? "Your system's credential store cannot be used right now."}
    >
      <p class="detail">
        Secrets you enter are kept in memory until Mirno quits. You will enter them again after a
        restart.
      </p>
    </StateNotice>
  {/if}

  <label class={["s-choice", !storage.available && "disabled"]}>
    <input
      type="checkbox"
      checked={setup.sessionOnly || !storage.available}
      disabled={!storage.available}
      onchange={(event) => (setup.sessionOnly = event.currentTarget.checked)}
    />
    <span>
      Keep for this session only
      <span class="note">
        {#if storage.available}
          New secrets stay in memory until Mirno quits. Otherwise they go to your system's
          credential store.
        {:else}
          This is the only choice while secure storage is unavailable.
        {/if}
      </span>
    </span>
  </label>
</section>

<style>
  .detail {
    color: var(--mirno-muted);
  }
</style>
