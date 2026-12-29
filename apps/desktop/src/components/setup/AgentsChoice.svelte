<script lang="ts">
  import { defaults, mayReadWithoutAsking, type AgentReads } from "@mirno/contracts";
  import { inert } from "@mirno/views";
  import { useSetup } from "../../lib/setup/context";
  import ChoiceCard from "./ChoiceCard.svelte";
  import ColumnChoice from "./ColumnChoice.svelte";

  let { labelledby }: { labelledby: string } = $props();

  const setup = useSetup();
  const reads = $derived(setup.values.agentReads);
  const local = $derived(mayReadWithoutAsking(setup.values.environment));
  /** Reading without a question is decided for one database at a time. */
  const several = $derived(setup.databases.several);
  const { claudeCode, codex } = defaults.agents;
  const agents = new Intl.ListFormat("en").format([claudeCode.name, codex.name]);

  function choose(next: AgentReads): void {
    setup.values.agentReads = next;
  }
</script>

<div class="cards" role="radiogroup" aria-labelledby={labelledby}>
  {#if local && !several}
    <ChoiceCard
      name="agent-reads"
      title="Read without asking"
      note="{agents} can read every table. Rows they read leave this device."
      checked={reads === "withoutAsking"}
      onChoose={() => choose("withoutAsking")}
    >
      {#if reads === "withoutAsking"}
        <p class="s-note">
          {#if setup.opensReading}Your system asks you to confirm this once, when you save.{/if}
          Programs you paired still ask.
        </p>
      {/if}
    </ChoiceCard>
  {/if}
  <ChoiceCard
    name="agent-reads"
    title="Ask me in each conversation"
    note="You see a question before an agent reads anything."
    checked={reads === "ask"}
    onChoose={() => choose("ask")}
  />
  <ChoiceCard
    name="agent-reads"
    title="No access"
    note="Agents and programs you paired cannot use this connection."
    checked={reads === "never"}
    onChoose={() => choose("never")}
  />
</div>
{#if local && several}
  <p class="s-note">
    To let agents read one of these without asking, open it later with Edit connection.
  </p>
{:else if !local}
  <p class="s-note">
    Reading without asking is for databases marked Local. Here an agent asks first.
  </p>
{/if}

{#if reads !== "never"}
  <ColumnChoice />
  {#if several}
    <p class="s-note">
      These are the columns of {inert(setup.values.database)}. What you hide is hidden in all of the
      databases, in every table of that name. Mirno has not looked for others there.
    </p>
  {/if}
{/if}
<p class="approval">Changes always need your approval.</p>

<style>
  .cards {
    display: grid;
    gap: var(--mirno-space-2);
  }
  .approval {
    font-weight: 600;
  }
</style>
