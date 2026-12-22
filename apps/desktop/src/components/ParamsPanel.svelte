<script lang="ts">
  import type { ColumnType, QueryParam } from "@mirno/contracts";
  import { BINDABLE_TYPES, paramText, parseParamValue } from "../lib/params";

  interface Props {
    params: QueryParam[];
    missingPrompt: boolean;
    onChange: (params: QueryParam[]) => void;
  }

  let { params, missingPrompt, onChange }: Props = $props();

  // What was typed, kept so an invalid entry is not wiped by the parent.
  let typed = $state<Record<number, string>>({});
  let errors = $state<Record<number, string | null>>({});

  const firstMissing = $derived(params.findIndex((p) => p.value === null));

  function update(index: number, next: QueryParam): void {
    onChange(params.map((p, i) => (i === index ? next : p)));
  }

  function setText(index: number, param: QueryParam, text: string): void {
    typed[index] = text;
    const result = parseParamValue(param.type, text);
    if (text === "") {
      errors[index] = null;
      update(index, { ...param, value: null });
    } else if (result.ok) {
      errors[index] = null;
      update(index, { ...param, value: result.cell });
    } else {
      errors[index] = result.message;
      update(index, { ...param, value: null });
    }
  }

  function setType(index: number, param: QueryParam, type: ColumnType): void {
    typed[index] = "";
    errors[index] = null;
    update(index, { ...param, type, value: null });
  }

  function setNull(index: number, param: QueryParam, isNull: boolean): void {
    errors[index] = null;
    if (isNull) update(index, { ...param, value: { t: "null" } });
    else update(index, { ...param, value: null });
  }

  $effect(() => {
    if (missingPrompt && firstMissing >= 0)
      document.getElementById(`param-${firstMissing}`)?.focus();
  });

  const shown = (index: number, param: QueryParam) => typed[index] ?? paramText(param.value);
</script>

<section class="params" aria-label="Parameters">
  <h3>Parameters <span class="count">{params.length}</span></h3>
  {#if missingPrompt && firstMissing >= 0}
    <p class="prompt" role="alert">
      {params[firstMissing]?.label ?? "A parameter"} needs a value before this can run.
    </p>
  {/if}
  <ul>
    {#each params as param, index (index)}
      <li>
        <label class="label" for="param-{index}">${index + 1} {param.label}</label>
        <select
          class="type"
          aria-label="Type of parameter {index + 1}"
          value={param.type}
          onchange={(e) => setType(index, param, e.currentTarget.value as ColumnType)}
        >
          {#each BINDABLE_TYPES as type (type)}<option value={type}>{type}</option>{/each}
        </select>
        <input
          id="param-{index}"
          class="value"
          class:invalid={errors[index] || (missingPrompt && param.value === null)}
          disabled={param.value?.t === "null"}
          placeholder={param.value?.t === "null" ? "NULL" : "Value"}
          value={param.value?.t === "null" ? "" : shown(index, param)}
          aria-invalid={Boolean(errors[index]) || (missingPrompt && param.value === null)}
          aria-describedby={errors[index] ? `param-error-${index}` : undefined}
          oninput={(e) => setText(index, param, e.currentTarget.value)}
        />
        <label class="null">
          <input
            type="checkbox"
            checked={param.value?.t === "null"}
            onchange={(e) => setNull(index, param, e.currentTarget.checked)}
          />
          NULL
        </label>
        {#if errors[index]}<p id="param-error-{index}" class="error">{errors[index]}</p>{/if}
      </li>
    {/each}
  </ul>
</section>

<style>
  .params {
    padding: 8px 12px;
    border-top: 1px solid var(--mirno-rule);
    background: var(--mirno-canvas);
  }
  h3 {
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
    color: var(--mirno-muted);
    font-weight: 600;
  }
  .count {
    font-family: var(--mirno-font-mono);
  }
  ul {
    margin: 4px 0 0;
    padding: 0;
    list-style: none;
    display: grid;
    gap: 4px;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .label {
    min-width: 120px;
    font-family: var(--mirno-font-mono);
    font-size: var(--mirno-text-meta);
    color: var(--mirno-muted);
  }
  .type,
  .value {
    min-height: 24px;
    padding: 0 6px;
    border: 1px solid var(--mirno-edge);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-surface);
  }
  .value {
    flex: 1;
    min-width: 160px;
    font-family: var(--mirno-font-mono);
  }
  .value.invalid {
    border-color: var(--mirno-production);
    border-width: 2px;
  }
  .value:disabled {
    opacity: 0.6;
  }
  .null {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-height: 24px;
  }
  .prompt,
  .error {
    color: var(--mirno-production);
    font-weight: 600;
    font-size: var(--mirno-text-meta);
    width: 100%;
  }
</style>
