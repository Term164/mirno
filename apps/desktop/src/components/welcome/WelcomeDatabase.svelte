<script lang="ts">
  import { useApp } from "../../context";
  import WelcomeChoice from "./WelcomeChoice.svelte";

  const { welcome } = useApp();
</script>

<p>Start with your own, or look around with made-up data first.</p>
<!-- The focus starts on a choice, so the group says which screen this is. -->
<div class="choices" role="group" aria-labelledby="welcome-title">
  <WelcomeChoice
    title="Connect a database"
    note="SQLite, PostgreSQL or MySQL. Three short steps."
    onChoose={() => void welcome.connectOwn()}
  />
  <WelcomeChoice
    title={welcome.adding ? "Making the sample shop" : "Explore the sample shop"}
    note="A small file on this computer. Remove it whenever you like."
    busy={welcome.adding}
    onChoose={() => void welcome.addSample()}
  />
</div>
<div role="status">
  {#if welcome.settingUp}
    <p class="aside">
      The setup window is open. The welcome goes on here once your connection is saved.
    </p>
  {/if}
</div>
{#if welcome.problem}<p role="alert">{welcome.problem.message}</p>{/if}

<style>
  .choices {
    display: grid;
    gap: var(--mirno-space-3);
    margin: var(--mirno-space-5) 0 var(--mirno-space-4);
  }
</style>
