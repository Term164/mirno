<script lang="ts">
  import { CircleAlert } from "@lucide/svelte";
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
        No encryption, for this computer only
        <span class="note">
          {#if loopback}
            Allowed because the host is on this computer.
          {:else}
            Only for localhost or a loopback address. Enter one as the host to use it.
          {/if}
        </span>
      </span>
    </label>
  </div>
  {#if problem}
    <p id="tls-error" class="error">
      <CircleAlert size={14} aria-hidden="true" />
      <span>{problem}</span>
    </p>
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
