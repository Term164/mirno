import { Ask } from "./ask.svelte";

/** What was asked of an agent in one query tab: a query, a change of rows, a chart, and the plan. */
export class TabAsks {
  readonly query = new Ask("result");
  readonly change = new Ask("result");
  readonly chart = new Ask("result");
  readonly plan = new Ask("result");
  /** The statement the agent was asked about, as it stood in the editor. */
  statement = $state<string | null>(null);
  /** The person wants to say what to change in the rows. */
  describingChange = $state(false);

  /** Puts away what was said about the last run. It stays in its thread. */
  forgetRun(): void {
    for (const ask of [this.query, this.change, this.plan]) ask.clear();
    this.statement = null;
  }
}
