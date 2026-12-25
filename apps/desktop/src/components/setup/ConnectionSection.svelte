<script lang="ts">
  import EngineChoice from "./EngineChoice.svelte";
  import EnvironmentChoice from "./EnvironmentChoice.svelte";
  import NameField from "./NameField.svelte";
  import ProjectField from "./ProjectField.svelte";
</script>

<section aria-labelledby="sec-connection">
  <h2 id="sec-connection">Connection</h2>
  <ProjectField />
  <NameField />
  <EngineChoice />
</section>

<section aria-labelledby="sec-environment">
  <h2 id="sec-environment">What is this database?</h2>
  <EnvironmentChoice labelledby="sec-environment" />
</section>
