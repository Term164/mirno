<script lang="ts" generics="T extends string">
  interface Props {
    legend: string;
    name: string;
    options: readonly { value: T; label: string }[];
    value: T;
    onChange: (value: T) => void;
  }

  let { legend, name, options, value, onChange }: Props = $props();
</script>

<fieldset>
  <legend>{legend}</legend>
  {#each options as option (option.value)}
    <label>
      <input
        type="radio"
        {name}
        value={option.value}
        checked={value === option.value}
        onchange={() => onChange(option.value)}
      />
      {option.label}
    </label>
  {/each}
</fieldset>

<style>
  fieldset {
    display: grid;
    gap: 4px;
    margin: 0;
    padding: 0;
    border: 0;
  }
  legend {
    padding: 0;
    font-weight: 700;
    margin-bottom: 4px;
  }
  label {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: var(--mirno-hit);
  }
</style>
