<script lang="ts">
  import FieldError from "./FieldError.svelte";
  import { useSetup } from "../../lib/setup/context";
  import Field from "./Field.svelte";

  const setup = useSetup();
  const editor = $derived(setup.projectEditor.form);
  const projectError = $derived(setup.fields.of("project"));
  const nameError = $derived(setup.fields.of("projectName"));

  /** Nothing to choose from yet, so the name is all there is to ask. Continue saves it. */
  const first = $derived(setup.guided && setup.userProjects.length === 0 && editor !== null);

  let nameInput = $state<HTMLInputElement | undefined>();

  $effect(() => {
    if (editor && !editor.busy) nameInput?.focus();
  });

  function onKey(event: KeyboardEvent): void {
    if (event.key === "Enter") {
      event.preventDefault();
      void setup.projectEditor.submit();
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      setup.projectEditor.cancel();
    }
  }
</script>

<div class="project">
  {#if setup.editing}
    <div class="held">
      <span class="label" id="project-label">Project</span>
      <div class="row">
        <span class="static" aria-labelledby="project-label">{setup.project?.name ?? ""}</span>
        <button
          type="button"
          class="m-btn small"
          disabled={editor !== null || setup.project === null}
          onclick={() => setup.projectEditor.begin("rename")}
        >
          Rename project
        </button>
      </div>
      <p class="hint">A connection stays in its project. Add a new connection to use another.</p>
    </div>
  {:else if first && editor}
    <Field
      id="setup-project"
      label="Project"
      hint="A project keeps connections and conversations together, for example one for each app."
      error={nameError ?? projectError}
    >
      {#snippet children({ id, describedby, invalid })}
        <input
          {id}
          class="m-input"
          type="text"
          autocomplete="off"
          bind:value={editor.name}
          disabled={editor.busy}
          aria-describedby={describedby}
          aria-invalid={invalid}
        />
      {/snippet}
    </Field>
  {:else}
    <Field id="setup-project" label="Project" error={projectError}>
      {#snippet children({ id, describedby, invalid })}
        <select
          {id}
          class="m-input"
          aria-describedby={describedby}
          aria-invalid={invalid}
          value={setup.values.projectId ?? ""}
          onchange={(event) => {
            setup.chooseProject(event.currentTarget.value || null);
            setup.fields.leave("project");
          }}
          onblur={() => setup.fields.leave("project")}
        >
          <option value="">Choose a project</option>
          {#each setup.projects as project (project.id)}
            <option value={project.id} disabled={project.sampleData}>
              {project.name}{project.sampleData ? " (sample, takes no connections)" : ""}
            </option>
          {/each}
        </select>
      {/snippet}
      {#snippet beside()}
        <button
          type="button"
          class="m-btn"
          disabled={editor !== null}
          onclick={() => setup.projectEditor.begin("create")}
        >
          New project
        </button>
        <button
          type="button"
          class="m-btn"
          disabled={editor !== null || setup.project === null}
          onclick={() => setup.projectEditor.begin("rename")}
        >
          Rename
        </button>
      {/snippet}
    </Field>
  {/if}

  {#if editor && !first}
    <div
      class="editor"
      role="group"
      aria-label={editor.mode === "create" ? "New project" : "Rename project"}
    >
      <div class="field">
        <label for="setup-project-name">
          {editor.mode === "create" ? "Name of the new project" : "New name for the project"}
        </label>
        <div class="row">
          <input
            id="setup-project-name"
            class="m-input"
            type="text"
            autocomplete="off"
            bind:this={nameInput}
            bind:value={editor.name}
            disabled={editor.busy}
            aria-invalid={nameError ? true : undefined}
            aria-describedby="setup-project-name-note{nameError ? ' setup-project-name-error' : ''}"
            onkeydown={onKey}
          />
          <button
            type="button"
            class="m-btn primary"
            disabled={editor.busy}
            onclick={() => void setup.projectEditor.submit()}
          >
            {editor.busy ? "Saving" : editor.mode === "create" ? "Create project" : "Save name"}
          </button>
          <button
            type="button"
            class="m-btn"
            disabled={editor.busy}
            onclick={() => setup.projectEditor.cancel()}
          >
            Cancel
          </button>
        </div>
        <p id="setup-project-name-note" class="hint">
          {editor.mode === "create"
            ? "A new project is saved at once, even if you close this window without saving the connection."
            : "The new name is saved at once and shows in the main window."}
        </p>
        {#if nameError}
          <FieldError id="setup-project-name-error" message={nameError} />
        {/if}
      </div>
    </div>
  {/if}
</div>

<style>
  .project {
    display: grid;
    gap: var(--mirno-space-2);
  }
  .held {
    display: grid;
    gap: 4px;
  }
  .label {
    font-weight: 600;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--mirno-space-2);
  }
  .row .m-input {
    flex: 1 1 160px;
  }
  .static {
    flex: 1 1 auto;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .editor {
    padding: var(--mirno-space-3);
    border: 1px solid var(--mirno-rule);
    border-radius: var(--mirno-radius-control);
    background: var(--mirno-header-fill);
  }
  .field {
    display: grid;
    gap: 4px;
  }
  label {
    font-weight: 600;
  }
  .hint {
    color: var(--mirno-muted);
    font-size: var(--mirno-text-meta);
    line-height: var(--mirno-leading-meta);
  }
</style>
