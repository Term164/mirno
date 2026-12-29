<script lang="ts">
  import { StateNotice } from "@mirno/views";
  import type { Snippet } from "svelte";
  import { useSetup } from "../../lib/setup/context";
  import { signInText } from "../../lib/setup/text";

  interface Props {
    /** Why agents cannot use the account that signed in. */
    reasons: readonly string[];
    /** The script for a database administrator. It opens by itself where there is no other way. */
    script: Snippet<[open: boolean]>;
  }

  let { reasons, script }: Props = $props();

  const setup = useSetup();
  const way = $derived(setup.accountWay);
</script>

{#if way === "create" && !setup.databases.several && setup.values.agentReads !== "never"}
  <StateNotice compact title="Mirno can create the accounts it needs here">
    <p>
      {#if setup.values.changeUser.trim() === ""}
        One can only read. The other makes changes you approve.
      {:else}
        Agents get an account that can only read.
      {/if}
      Your login is used once for this and is not kept.
    </p>
    {#if setup.createsAccounts && !setup.onThisComputer}
      <p>Your system asks you to confirm this when you save.</p>
    {/if}
  </StateNotice>
  <label class="s-choice">
    <input type="checkbox" bind:checked={setup.wantsAccounts} />
    Create them when I {setup.guided ? "add this connection" : "save"}
  </label>
{/if}
{#if !setup.createsAccounts}
  <StateNotice tone="review" compact title="Agents cannot use this account">
    <ul>
      {#each reasons as reason (reason)}<li>{reason}</li>{/each}
    </ul>
    <p>You can use the connection yourself. Agents need an account that can only read.</p>
    {#if setup.databases.several}
      <p>
        Mirno makes accounts for one database at a time. Add these first, then open one with Edit
        connection.
      </p>
    {:else if way === "signIn"}
      <p>{signInText(setup.values.engine)}</p>
    {:else if setup.exposesNewAccounts}
      <p>
        The passwords of new MySQL accounts would cross the network readable. Run the script over a
        protected connection instead.
      </p>
    {:else if way === "store"}
      <p>Mirno creates one only when it can store the password in your system.</p>
    {/if}
  </StateNotice>
  {#if !setup.databases.several}{@render script(way === "script" || way === "store")}{/if}
{/if}

<style>
  ul {
    margin: 0;
    padding-left: 18px;
    list-style: disc;
  }
</style>
