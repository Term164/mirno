<script lang="ts">
  import { defaults } from "@mirno/contracts";
  import { daysInWords } from "@mirno/views/plain";
  import { fileUrl, sourceIsPublic } from "../links";
  import Shot from "../parts/Shot.svelte";

  const DRAWN = "(min-width: 1296px) 660px, (min-width: 1024px) 55vw, 100vw";
  const steps = [
    {
      name: "Draft.",
      text: "You ask the agent to disable three test accounts. It writes an UPDATE, and nothing has changed.",
    },
    {
      name: "Test.",
      text: "If you have a dump of production, you can try the change there first.",
    },
    {
      name: "Review.",
      text: "You see each row with its old and new value. A system dialog asks once more, and only that dialog approves.",
    },
    {
      name: "Write.",
      text: "Mirno writes those rows and no others. If one of them changed in the meantime, it writes nothing.",
    },
    {
      name: "Undo.",
      text: `For ${daysInWords(defaults.changes.retentionDays)} you can revert the change, as long as nobody has touched those rows since.`,
    },
  ];
</script>

<section class="wide section" id="review">
  <div class="stack">
    <h2>Three rows. One decision.</h2>
    <p>
      A proposed change does nothing until you approve the exact rows. Production has a window of
      its own for that. On a local database the system dialog asks at once.
    </p>
  </div>
  <div class="halves">
    <div>
      <ol>
        {#each steps as { name, text } (name)}
          <li><p><strong>{name}</strong> {text}</p></li>
        {/each}
      </ol>
      {#if sourceIsPublic}
        <p class="more">
          <a href={fileUrl("docs/changes.md")}>How a change is made and undone</a>
        </p>
      {/if}
    </div>
    <div class="shots">
      <Shot
        name="review"
        narrow
        drawn={DRAWN}
        alt="The review window. It asks whether to update 3 rows in accounts on Production and says that no changes have been made. A table shows the accounts 104, 118 and 203 with the current status active and the proposed status inactive. The buttons are Cancel, Test on Production dump and Approve 3 updates once."
        caption="Before: the review window. Sample data."
      />
      <Shot
        name="receipt"
        narrow
        drawn={DRAWN}
        alt="The receipt, marked as saved. Changed 3 rows in Production, with the time of the commit and the button Revert. Revert is available for seven days if these rows remain unchanged."
        caption="After: the receipt."
      />
    </div>
  </div>
</section>

<style>
  .halves {
    margin-top: 40px;
  }
  ol {
    counter-reset: step;
  }
  li {
    display: grid;
    grid-template-columns: 32px minmax(0, 1fr);
    padding-block: 20px;
    border-top: 1px solid var(--mirno-rule);
    counter-increment: step;
  }
  li::before {
    content: counter(step);
    color: var(--mirno-accent);
    font: 700 20px/28px var(--mirno-font-display);
  }
  strong {
    font-weight: 600;
  }
  .more {
    padding-top: 20px;
    border-top: 1px solid var(--mirno-rule);
  }
  .shots {
    display: grid;
    gap: var(--mirno-space-5);
  }
</style>
