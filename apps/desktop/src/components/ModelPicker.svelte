<script lang="ts">
  import { defaults, type Provider, type ProviderModel } from "@mirno/contracts";
  import { Check, ChevronDown } from "@lucide/svelte";
  import { DropdownMenu } from "bits-ui";
  import { onDestroy, tick } from "svelte";
  import { useApp, useUi } from "../context";
  import { useCommands } from "../lib/commands/commands.svelte";
  import { prefs } from "../lib/prefs.svelte";
  import { answererLabel, effortName, providerStatusText, shortList } from "../lib/rules/provider";

  const app = useApp();
  const ui = useUi();
  const commands = useCommands();

  /** Leaves the choice to the program. Not a level, because those are words. */
  const AUTOMATIC = "";

  let models = $state<HTMLElement | null>(null);
  let levels = $state<HTMLElement | null>(null);
  /** Whether every model is shown, until the menu closes. */
  let all = $state(false);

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
  const lists = (one: Provider) => one.status.kind === "ready" && one.models.length > 0;
  const listing = $derived(app.providers.list.filter(lists));
  /** Each takes one row: it lists no models, or it is not ready. */
  const single = $derived(app.providers.list.filter((one) => !lists(one)));

  const short = (of: Provider) => {
    const used = prefs.usedModels(of.id);
    const chosen = of === provider && model ? [model.id] : [];
    return shortList(of.models, [...chosen, ...used], defaults.composer.modelsShownMax);
  };
  const hidden = $derived(
    listing.flatMap((of) => {
      const shown = short(of);
      return of.models.filter((one) => !shown.includes(one)).map((one) => key(of, one));
    }),
  );
  const count = $derived(listing.reduce((sum, { models: own }) => sum + own.length, 0));

  async function showAll(): Promise<void> {
    const [first] = hidden;
    all = true;
    await tick();
    const items = models?.querySelectorAll<HTMLElement>("[data-model]") ?? [];
    [...items].find((item) => item.dataset["model"] === first)?.focus();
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

<!-- A program without a list is one row. It then answers with the model it chooses itself. -->
{#snippet row(of: Provider, one: ProviderModel | null)}
  <DropdownMenu.RadioItem
    class="mirno-menu-item"
    value={key(of, one)}
    data-model={key(of, one)}
    title={one?.description}
    closeOnSelect={false}
  >
    {#snippet children({ checked })}
      {@render check(checked)}
      {one?.name ?? of.name}
    {/snippet}
  </DropdownMenu.RadioItem>
{/snippet}

<DropdownMenu.Root bind:open={ui.modelPickerOpen} onOpenChange={() => (all = false)}>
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
          {#each listing as one (one.id)}
            <DropdownMenu.Group>
              <DropdownMenu.GroupHeading class="mirno-menu-heading">
                {one.name}
              </DropdownMenu.GroupHeading>
              {#each all ? one.models : short(one) as choice (choice.id)}
                {@render row(one, choice)}
              {/each}
            </DropdownMenu.Group>
          {/each}
          {#if hidden.length > 0 && !all}
            <DropdownMenu.Item
              class="mirno-menu-item"
              closeOnSelect={false}
              onSelect={() => void showAll()}
            >
              {@render check(false)}
              Show all {count} models
            </DropdownMenu.Item>
          {/if}
          {#if listing.length > 0 && single.length > 0}
            <DropdownMenu.Separator class="mirno-menu-sep" />
          {/if}
          {#each single as one (one.id)}
            {#if one.status.kind === "ready"}
              {@render row(one, null)}
            {:else}
              <DropdownMenu.Item
                class="mirno-menu-item"
                disabled={one.status.kind === "checking"}
                onSelect={() => ui.openSettings("providers")}
              >
                {@render check(false)}
                {one.status.kind === "checking" ? one.name : `Set up ${one.name}`}
                <span class="mirno-menu-meta">{providerStatusText(one.status)}</span>
              </DropdownMenu.Item>
            {/if}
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
    width: 248px;
  }
  .levels {
    width: 148px;
    border-left: 1px solid var(--mirno-rule);
  }
  p {
    margin: 0;
    padding: 4px 8px;
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
</style>
