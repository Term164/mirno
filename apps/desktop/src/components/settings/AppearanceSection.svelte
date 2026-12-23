<script lang="ts">
  import { prefs } from "../../lib/prefs.svelte";
  import RadioGroup from "../RadioGroup.svelte";
</script>

<div class="section">
  <RadioGroup
    legend="Theme"
    name="theme"
    options={[
      { value: "system", label: "Match system" },
      { value: "light", label: "Light" },
      { value: "dark", label: "Dark" },
    ]}
    value={prefs.theme}
    onChange={(value) => prefs.setTheme(value)}
  />
  <RadioGroup
    legend="Density"
    name="density"
    options={[
      { value: "compact", label: "Compact" },
      { value: "comfortable", label: "Comfortable" },
    ]}
    value={prefs.density}
    onChange={(value) => prefs.setDensity(value)}
  />
</div>

<style>
  .section {
    display: grid;
    gap: 12px;
    align-content: start;
  }
</style>
