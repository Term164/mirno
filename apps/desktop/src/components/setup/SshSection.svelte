<script lang="ts">
  import { Info } from "@lucide/svelte";
  import { useSetup } from "../../lib/setup/context";
  import Field from "./Field.svelte";
  import FileInput from "./FileInput.svelte";
  import SecretField from "./SecretField.svelte";

  const setup = useSetup();
  const on = $derived(setup.values.ssh);
  const pinned = $derived(setup.pins.key);
  const removesPassphrase = $derived(
    setup.values.sshAuth === "agent" && setup.secrets.states.sshPassphrase !== "notSet",
  );
</script>

<section aria-labelledby="sec-ssh">
  <h2 id="sec-ssh">SSH tunnel</h2>

  <label class="s-choice">
    <input
      type="checkbox"
      checked={on}
      onchange={(event) => (setup.values.ssh = event.currentTarget.checked)}
    />
    <span>
      Connect through an SSH tunnel
      <span class="note">
        Mirno opens the tunnel itself. You confirm the host key once, then it is pinned.
      </span>
    </span>
  </label>

  {#if on}
    <div class="pair">
      <Field id="setup-ssh-host" label="SSH host" error={setup.fields.of("sshHost")}>
        {#snippet children({ id, describedby, invalid })}
          <input
            {id}
            class="m-input"
            type="text"
            autocomplete="off"
            spellcheck="false"
            aria-describedby={describedby}
            aria-invalid={invalid}
            bind:value={setup.values.sshHost}
            onblur={() => setup.fields.leave("sshHost")}
          />
        {/snippet}
      </Field>
      <Field id="setup-ssh-port" label="SSH port" error={setup.fields.of("sshPort")}>
        {#snippet children({ id, describedby, invalid })}
          <input
            {id}
            class="m-input"
            type="text"
            inputmode="numeric"
            autocomplete="off"
            aria-describedby={describedby}
            aria-invalid={invalid}
            bind:value={setup.values.sshPort}
            onblur={() => setup.fields.leave("sshPort")}
          />
        {/snippet}
      </Field>
    </div>

    <Field id="setup-ssh-user" label="SSH user name" error={setup.fields.of("sshUser")}>
      {#snippet children({ id, describedby, invalid })}
        <input
          {id}
          class="m-input"
          type="text"
          autocomplete="off"
          spellcheck="false"
          aria-describedby={describedby}
          aria-invalid={invalid}
          bind:value={setup.values.sshUser}
          onblur={() => setup.fields.leave("sshUser")}
        />
      {/snippet}
    </Field>

    <fieldset class="auth">
      <legend>Sign in with</legend>
      <div class="choices" role="radiogroup">
        <label class="s-choice">
          <input
            type="radio"
            name="ssh-auth"
            checked={setup.values.sshAuth === "agent"}
            onchange={() => (setup.values.sshAuth = "agent")}
          />
          The SSH agent
        </label>
        <label class="s-choice">
          <input
            type="radio"
            name="ssh-auth"
            checked={setup.values.sshAuth === "keyFile"}
            onchange={() => (setup.values.sshAuth = "keyFile")}
          />
          A key file
        </label>
      </div>
    </fieldset>

    {#if setup.values.sshAuth === "keyFile"}
      <FileInput
        id="setup-ssh-key"
        label="Key file"
        field="sshKeyPath"
        purpose="sshKeyFile"
        bind:value={setup.values.sshKeyPath}
      />
      <SecretField id="setup-ssh-passphrase" kind="sshPassphrase" label="Key passphrase" />
    {:else if removesPassphrase}
      <p class="note-line">
        <Info size={14} aria-hidden="true" />
        <span>The saved key passphrase is removed when you save.</span>
      </p>
    {/if}

    <div class="hostkey" aria-live="off">
      <span class="label" id="hostkey-label">Pinned host key</span>
      {#if pinned}
        <p class="s-mono" aria-labelledby="hostkey-label">{pinned}</p>
      {:else if setup.pins.dropped}
        <p class="muted">
          The host or port changed, so the pinned key no longer applies. Check the connection to see
          the key again.
        </p>
      {:else}
        <p class="muted">
          None yet. Check the connection to see the key the server presents, then confirm it.
        </p>
      {/if}
    </div>
  {/if}
</section>

<style>
  .pair {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 7rem;
    gap: var(--mirno-space-3);
    align-items: start;
  }
  .auth {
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
  .hostkey {
    display: grid;
    gap: 4px;
  }
  .label {
    font-weight: 600;
  }
  .muted,
  .note-line {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  .note-line {
    display: flex;
    gap: 6px;
  }
  .note-line :global(svg) {
    flex: none;
    margin-top: 1px;
  }
</style>
