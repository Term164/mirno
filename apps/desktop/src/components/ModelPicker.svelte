<script lang="ts">
  import { defaults, type Provider, type ProviderModel } from "@mirno/contracts";
  import { Check, ChevronDown } from "@lucide/svelte";
  import { DropdownMenu } from "bits-ui";
  import { onDestroy, tick } from "svelte";
  import { useApp, useUi } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import { prefs } from "../lib/prefs.svelte";
  import { answererLabel, effortName, providerStatusText } from "../lib/rules/provider";

  const app = useApp();
  const ui = useUi();
  const commands = useCommands();

  /** Leaves the choice to the program. Not a level, because those are words. */
  const AUTOMATIC = "";

  let models = $state<HTMLElement | null>(null);
  let levels = $state<HTMLElement | null>(null);
  /** The programs whose whole list is shown, until the menu closes. */
  let unfolded = $state<string[]>([]);

  const provider = $derived(app.providers.selected);
  const model = $derived(app.providers.model);
  const effort = $derived(app.providers.effort);
  const label = $derived(answererLabel(provider, model, effort));
  const named = $derived(
    provider && label !== provider.name ? `${provider.name}, ${label}` : label,
  );
  const efforts = $derived(model?.efforts ?? []);

  /** The same model can be offered by two programs. */
  const key = (of: Provider, one: ProviderModel | null) => JSON.stringify([of.id, one?.id ?? null]);
  /** A program that lists none still answers, with the model it chooses itself. */
  const offered = (of: Provider) => (of.models.length > 0 ? of.models : [null]);
  /** Programs list their current models first. Older ones follow, except the one that is chosen. */
  const folded = (of: Provider) =>
    unfolded.includes(of.id)
      ? []
      : of.models.slice(defaults.composer.modelsShownMax).filter((one) => one !== model);

  async function unfold(of: Provider): Promise<void> {
    const [first] = folded(of);
    unfolded = [...unfolded, of.id];
    await tick();
    const items = models?.querySelectorAll<HTMLElement>("[data-model]") ?? [];
    if (first) [...items].find((item) => item.dataset["model"] === key(of, first))?.focus();
  }

  function choose(value: string): void {
    const [providerId, modelId] = JSON.parse(value) as [string, string | null];
    prefs.setProvider(providerId, modelId);
  }

  function focusChosen(column: HTMLElement | null): void {
    const items = column?.querySelectorAll<HTMLElement>("[role^='menuitem']") ?? [];
    const chosen = [...items].find((item) => item.getAttribute("aria-checked") === "true");
    (chosen ?? items[0])?.focus();
  }

  function onKey(event: KeyboardEvent): void {
    const beside = { ArrowRight: levels, ArrowLeft: models }[event.key];
    if (!beside) return;
    event.preventDefault();
    focusChosen(beside);
  }

  // The menu gives the focus to itself or to its first item. This comes after that.
  $effect(() => {
    const opened = models;
    const frame = requestAnimationFrame(() => focusChosen(opened));
    return () => cancelAnimationFrame(frame);
  });

  // The field can go while the list is open. It must not open by itself when the field is back.
  onDestroy(() => (ui.modelPickerOpen = false));
</script>

{#snippet check(checked: boolean)}
  <span class="mirno-menu-check">
    {#if checked}<Check size={14} aria-hidden="true" />{/if}
  </span>
{/snippet}

<DropdownMenu.Root bind:open={ui.modelPickerOpen} onOpenChange={() => (unfolded = [])}>
  <DropdownMenu.Trigger
    class="m-btn quiet small model-btn"
    disabled={!provider}
    aria-label="Agent and model: {named}. Change"
    title="{named} ({commands.get('chooseModel').shortcutLabel})"
  >
    <span class="label">{label}</span>
    <ChevronDown size={14} aria-hidden="true" />
  </DropdownMenu.Trigger>
  <DropdownMenu.Portal>
    <DropdownMenu.Content
      class="mirno-menu model-menu"
      side="top"
      align="end"
      sideOffset={4}
      aria-label="Agent and model"
      onkeydown={onKey}
    >
      <div class="models" bind:this={models}>
        <DropdownMenu.RadioGroup
          value={provider ? key(provider, model) : ""}
          onValueChange={choose}
        >
          {#each app.providers.list as one, n (one.id)}
            {#if n > 0}<DropdownMenu.Separator class="mirno-menu-sep" />{/if}
            <DropdownMenu.Group>
              <DropdownMenu.GroupHeading class="mirno-menu-heading model-heading">
                {one.name}
                {#if one.status.kind !== "ready"}
                  <span class="mirno-menu-meta">{providerStatusText(one.status)}</span>
                {/if}
              </DropdownMenu.GroupHeading>
              {#if one.status.kind === "ready"}
                {const rest = $derived(folded(one))}
                {#each offered(one).filter((each) => !each || !rest.includes(each)) as choice (choice?.id)}
                  <DropdownMenu.RadioItem
                    class="mirno-menu-item"
                    value={key(one, choice)}
                    data-model={key(one, choice)}
                    closeOnSelect={false}
                  >
                    {#snippet children({ checked })}
                      {@render check(checked)}
                      <span class="text">
                        {choice?.name ?? "Default model"}
                        {#if choice?.description}<small>{choice.description}</small>{/if}
                      </span>
                    {/snippet}
                  </DropdownMenu.RadioItem>
                {/each}
                {#if rest.length > 0}
                  <DropdownMenu.Item
                    class="mirno-menu-item"
                    closeOnSelect={false}
                    onSelect={() => void unfold(one)}
                  >
                    <span class="mirno-menu-check"></span>
                    Show {rest.length} more {rest.length === 1 ? "model" : "models"}
                  </DropdownMenu.Item>
                {/if}
              {:else if one.status.kind !== "checking"}
                <DropdownMenu.Item
                  class="mirno-menu-item"
                  onSelect={() => ui.openSettings("providers")}
                >
                  {@render check(false)}
                  Set up {one.name}
                </DropdownMenu.Item>
              {/if}
            </DropdownMenu.Group>
          {/each}
        </DropdownMenu.RadioGroup>
      </div>
      <div class="levels" bind:this={levels}>
        <DropdownMenu.RadioGroup
          value={effort ?? AUTOMATIC}
          onValueChange={(value) => prefs.setEffort(value === AUTOMATIC ? null : value)}
        >
          <DropdownMenu.GroupHeading class="mirno-menu-heading">Thinking</DropdownMenu.GroupHeading>
          {#each efforts.length > 0 ? [AUTOMATIC, ...efforts] : [] as level (level)}
            <DropdownMenu.RadioItem class="mirno-menu-item" value={level} closeOnSelect={false}>
              {#snippet children({ checked })}
                {@render check(checked)}
                {level === AUTOMATIC ? "Automatic" : effortName(level)}
              {/snippet}
            </DropdownMenu.RadioItem>
          {:else}
            <p>This model has no levels to choose.</p>
          {/each}
        </DropdownMenu.RadioGroup>
      </div>
    </DropdownMenu.Content>
  </DropdownMenu.Portal>
</DropdownMenu.Root>

<style>
  :global(.model-btn) {
    min-width: 0;
    max-width: 100%;
  }
  .label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  :global(.mirno-menu.model-menu) {
    display: flex;
    box-sizing: border-box;
    max-width: 100vw;
    max-height: var(--bits-dropdown-menu-content-available-height);
    padding: 0;
    overflow: hidden;
  }
  .models,
  .levels {
    box-sizing: border-box;
    padding: 4px;
    overflow: auto;
  }
  .models {
    width: 280px;
  }
  .levels {
    width: 148px;
    border-left: 1px solid var(--mirno-rule);
  }
  :global(.model-heading) {
    display: flex;
    gap: 8px;
  }
  .text {
    padding: 4px 0;
  }
  small {
    display: block;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
  p {
    margin: 0;
    padding: 4px 8px;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
</style>
