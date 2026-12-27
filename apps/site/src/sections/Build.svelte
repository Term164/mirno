<script lang="ts">
  import { download, fileUrl, repositoryUrl } from "../links";
  import Command from "../parts/Command.svelte";

  const folder = repositoryUrl.split("/").at(-1);
  const commands = [
    `git clone ${repositoryUrl}.git`,
    `cd ${folder} && pnpm install`,
    "pnpm dev:desktop",
  ];
</script>

<section class="wide section halves" id="build">
  <div class="stack">
    <h2>{download ? "Or build it from source." : "Build it from source."}</h2>
    <p>
      You need <a href="https://rustup.rs">rustup</a>, Node 22 or later and pnpm 11. Mirno opens
      with made-up data, so you can look around before you connect anything.
    </p>
    <p>
      When you connect a real database, your own login is enough to start. Outside Production, Mirno
      uses it once to make an account that can only read. For Production it writes the
      <a href={fileUrl("docs/accounts.md")}>script for your administrator</a>.
    </p>
  </div>
  <div class="commands">
    {#each commands as command (command)}
      <Command {command} />
    {/each}
  </div>
</section>

<style>
  .commands {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--mirno-space-3);
  }
</style>
