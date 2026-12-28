<script lang="ts">
  import FieldError from "./FieldError.svelte";
  import { isLoopbackHost } from "../../lib/setup/validate";
  import { useSetup } from "../../lib/setup/context";
  import FileInput from "./FileInput.svelte";

  const setup = useSetup();
  const loopback = $derived(isLoopbackHost(setup.values.host));
  const problem = $derived(setup.fields.of("tls"));
</script>

<section aria-labelledby="sec-tls">
  <h2 id="sec-tls">Encryption</h2>

  <div
    class="choices"
    role="radiogroup"
    aria-labelledby="sec-tls"
    aria-describedby={problem ? "tls-error" : undefined}
    aria-invalid={problem ? true : undefined}
  >
    <label class="s-choice">
      <input
        type="radio"
        name="tls"
        checked={setup.values.tls === "verify"}
        onchange={() => {
          setup.values.tls = "verify";
          setup.fields.leave("tls");
        }}
      />
      <span>
        Verify the server's certificate
        <span class="note">
          Mirno checks the certificate chain and the host name. There is no way to encrypt without
          checking.
        </span>
      </span>
    </label>
    <label class={["s-choice", !loopback && setup.values.tls !== "loopbackOnly" && "disabled"]}>
      <input
        type="radio"
        name="tls"
        checked={setup.values.tls === "loopbackOnly"}
        disabled={!loopback && setup.values.tls !== "loopbackOnly"}
        onchange={() => {
          setup.values.tls = "loopbackOnly";
          setup.fields.leave("tls");
        }}
      />
      <span>
        {setup.values.ssh
          ? "No encryption, for a database on the SSH host only"
          : "No encryption, for this computer only"}
        <span class="note">
          {#if loopback && setup.values.ssh}
            SSH encrypts the way to its host, and the database is there.
          {:else if loopback}
            Allowed because the host is on this computer.
          {:else}
            Only for localhost or a loopback address. Enter one as the host to use it.
          {/if}
        </span>
      </span>
    </label>
    <label class="s-choice">
      <input
        type="radio"
        name="tls"
        checked={setup.values.tls === "unencrypted"}
        onchange={() => {
          setup.values.tls = "unencrypted";
          setup.fields.leave("tls");
        }}
      />
      <span>
        Unencrypted, over the network
        <span class="note">
          For a server that offers no encryption. Others on the network can read and change what is
          sent, your data included. Use it only on a network you trust.
        </span>
      </span>
    </label>
  </div>
  {#if problem}
    <FieldError id="tls-error" message={problem} />
  {/if}

  {#if setup.values.tls === "verify"}
    <FileInput
      id="setup-ca-file"
      label="Certificate authority file"
      field="caFile"
      purpose="caFile"
      optional
      bind:value={setup.values.caFile}
      hint="Only needed when the server's certificate comes from your own authority."
    />
  {/if}
</section>

<style>
  .choices {
    display: grid;
  }
</style>
