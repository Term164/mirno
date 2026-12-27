<script lang="ts">
  import { defaults, mayReadWithoutAsking, type AgentReads } from "@mirno/contracts";
  import { useSetup } from "../../lib/setup/context";
  import ChoiceCard from "./ChoiceCard.svelte";
  import ColumnChoice from "./ColumnChoice.svelte";

  let { labelledby }: { labelledby: string } = $props();

  const setup = useSetup();
  const reads = $derived(setup.values.agentReads);
  const local = $derived(mayReadWithoutAsking(setup.values.environment));
  const { claudeCode, codex } = defaults.agents;
  const agents = new Intl.ListFormat("en").format([claudeCode.name, codex.name]);

  function choose(next: AgentReads): void {
    setup.values.agentReads = next;
  }
</script>

<div class="cards" role="radiogroup" aria-labelledby={labelledby}>
  {#if local}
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
{#if !local}
  <p class="s-note">
    Reading without asking is for databases marked Local. Here an agent asks first.
  </p>
{/if}

{#if reads !== "never"}
  <ColumnChoice />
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
