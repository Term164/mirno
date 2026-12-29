<script lang="ts">
  import { useSetup } from "../../lib/setup/context";
  import Field from "./Field.svelte";
  import FileInput from "./FileInput.svelte";

  const setup = useSetup();
  const sqlite = $derived(setup.values.engine === "sqlite");
  const postgres = $derived(setup.values.engine === "postgres");
</script>

<section aria-labelledby="sec-database">
  <h2 id="sec-database">{sqlite ? "Database file" : "Server"}</h2>

  {#if sqlite}
    <FileInput
      id="setup-sqlite-path"
      label="SQLite file"
      field="sqlitePath"
      purpose="sqliteFile"
      bind:value={setup.values.sqlitePath}
      hint="Mirno opens the file to read it. SQLite has no accounts, so there is no password."
    />
  {:else}
    <div class="pair">
      <Field
        id="setup-host"
        label="Host"
        hint="Or paste a connection URL here to fill in the form."
        error={setup.fields.of("host")}
      >
        {#snippet children({ id, describedby, invalid })}
          <input
            {id}
            class="m-input"
            type="text"
            autocomplete="off"
            spellcheck="false"
            aria-describedby={describedby}
            aria-invalid={invalid}
            bind:value={setup.values.host}
            onpaste={(event) => {
              if (setup.takeUrl(event.clipboardData?.getData("text") ?? "")) event.preventDefault();
            }}
            oninput={() => setup.fields.clear("host")}
            onchange={() => {
              if (setup.takeUrl(setup.values.host) && setup.values.host.includes("://"))
                setup.values.host = "";
            }}
            onblur={() => setup.fields.leave("host")}
          />
        {/snippet}
      </Field>
      <Field id="setup-port" label="Port" error={setup.fields.of("port")}>
        {#snippet children({ id, describedby, invalid })}
          <input
            {id}
            class="m-input"
            type="text"
            inputmode="numeric"
            autocomplete="off"
            aria-describedby={describedby}
            aria-invalid={invalid}
            bind:value={setup.values.port}
            onblur={() => setup.fields.leave("port")}
          />
        {/snippet}
      </Field>
    </div>

    <div class="pair even">
      <Field
        id="setup-database"
        label="Database"
        hint={postgres && setup.guided ? "Leave empty to choose from a list." : undefined}
        error={setup.fields.of("database")}
      >
        {#snippet children({ id, describedby, invalid })}
          <input
            {id}
            class="m-input"
            type="text"
            autocomplete="off"
            spellcheck="false"
            aria-describedby={describedby}
            aria-invalid={invalid}
            bind:value={setup.values.database}
            onblur={() => setup.fields.leave("database")}
          />
        {/snippet}
      </Field>
      {#if postgres}
        <Field
          id="setup-schema"
          label="Schema"
          optional
          hint="Leave empty to use public."
          error={setup.fields.of("schema")}
        >
          {#snippet children({ id, describedby, invalid })}
            <input
              {id}
              class="m-input"
              type="text"
              autocomplete="off"
              spellcheck="false"
              aria-describedby={describedby}
              aria-invalid={invalid}
              bind:value={setup.values.schema}
              onblur={() => setup.fields.leave("schema")}
            />
          {/snippet}
        </Field>
      {/if}
    </div>

    <Field
      id="setup-user"
      label="User name"
      hint="Your own login is fine. For agents, Mirno creates an account that can only read, or writes a script for it."
      error={setup.fields.of("user")}
    >
      {#snippet children({ id, describedby, invalid })}
        <input
          {id}
          class="m-input"
          type="text"
          autocomplete="off"
          spellcheck="false"
          aria-describedby={describedby}
          aria-invalid={invalid}
          bind:value={setup.values.user}
          onblur={() => setup.fields.leave("user")}
        />
      {/snippet}
    </Field>
  {/if}
</section>

<style>
  .pair {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 7rem;
    gap: var(--mirno-space-3);
    align-items: start;
  }
  .pair.even {
    grid-template-columns: repeat(auto-fit, minmax(10rem, 1fr));
  }
</style>
