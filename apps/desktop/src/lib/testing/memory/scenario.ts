import type { AreaName, GrantAction, QueryParam, TableRef, ToolCall } from "@mirno/contracts";
import { SIGNUP_SQL } from "../lumen";

/** A tool call the agent shows in its message. */
export interface ToolSpec {
  tool: ToolCall["tool"];
  summary: string;
  detail: string;
}

/**
 * One thing the simulated agent does in a turn. Text may use `{name}` for the connection and
 * `{column}` for a value in the first row of the last query it ran.
 */
export type ScenarioStep =
  | { kind: "say"; text: string }
  /** Asks for access when the target needs a grant and has none. A refusal ends the turn. */
  | {
      kind: "requireAccess";
      reason: string;
      actions: GrantAction[];
      tables: TableRef[];
      refusedText: string;
    }
  /** A tool call that shows as running and then as succeeded. */
  | { kind: "tool"; call: ToolSpec }
  /** A query that is run as an artifact. Its result is shown in the message. */
  | { kind: "query"; call: ToolSpec; title: string; sql: string; params?: QueryParam[] }
  /** A change that is drafted and waits for a person. */
  | { kind: "propose"; call: ToolSpec; title: string; intent: string; sql: string }
  /** A map of the tables. Without tables that were asked for it is about all of them. */
  | { kind: "map"; call: ToolSpec; asked: TableRef[]; tables: TableRef[] }
  /** Names for areas of the map. */
  | { kind: "areaNames"; call: ToolSpec; names: AreaName[] }
  /** A chart of the first attached tab. `nothing` is the answer when it holds nothing to draw. */
  | {
      kind: "chart";
      access: { reason: string; actions: GrantAction[]; refusedText: string };
      call: Omit<ToolSpec, "detail">;
      nothing: string;
    };

export interface Scenario {
  id: string;
  /** The prompts this scenario answers. */
  trigger: RegExp;
  /** Only for a question that a tab came along with. */
  attached?: true;
  steps: ScenarioStep[];
}

export const signupsScenario: Scenario = {
  id: "signups",
  trigger: /signup|country|gained|week/i,
  steps: [
    {
      kind: "requireAccess",
      reason: "To compare signups by country for the last two complete weeks.",
      actions: ["readMetadata", "runQuery"],
      tables: [{ schema: "core", name: "signup_comparison" }],
      refusedText: "I cannot read {connection} without access. Allow it, or ask me to use Local.",
    },
    {
      kind: "tool",
      call: { tool: "describe_table", summary: "Read 1 view", detail: "core.signup_comparison" },
    },
    {
      kind: "query",
      call: { tool: "run_read_query", summary: "Ran 1 query", detail: SIGNUP_SQL },
      title: "Weekly signups",
      sql: SIGNUP_SQL,
    },
    { kind: "say", text: "{country} gained {gain} signups, from {previous_week} to {last_week}. " },
    {
      kind: "say",
      text: "I compared the last two complete weeks in UTC by absolute change, without deleted or test accounts.",
    },
  ],
};

const core = (name: string): TableRef => ({ schema: "core", name });

export const relationshipsScenario: Scenario = {
  id: "relationships",
  trigger: /connects?\b|relationship/i,
  steps: [
    {
      kind: "requireAccess",
      reason: "To show how tables connect.",
      actions: ["readMetadata"],
      tables: [core("accounts")],
      refusedText: "I cannot read {connection} without access. Allow it, or ask me to use Local.",
    },
    {
      kind: "map",
      call: {
        tool: "show_relationships",
        summary: "Showed how 3 tables connect",
        detail: "accounts",
      },
      asked: [core("accounts")],
      tables: [core("accounts"), core("events"), core("memberships")],
    },
    { kind: "say", text: "events and memberships both point at accounts." },
  ],
};

export const attachedChartScenario: Scenario = {
  id: "attachedChart",
  trigger: /\bchart\b/i,
  attached: true,
  steps: [
    {
      kind: "chart",
      access: {
        reason: "To draw a chart of the attached tab.",
        actions: ["readMetadata", "runQuery"],
        refusedText: "I cannot read {connection} without access. Allow it, or ask me to use Local.",
      },
      call: { tool: "run_read_query", summary: "Ran 1 query" },
      nothing:
        "I found no number, date or category in the attached tab, so there is nothing to draw.",
    },
    { kind: "say", text: "The chart reads the attached tab again." },
  ],
};

/** Used when no scenario's trigger matches the prompt. */
export const fallbackScenario: Scenario = {
  id: "fallback",
  trigger: /(?:)/,
  steps: [
    {
      kind: "say",
      text: "This sample project can answer one question well. Ask which country gained the most signups last week.",
    },
  ],
};

export const scenarios: readonly Scenario[] = [
  attachedChartScenario,
  relationshipsScenario,
  signupsScenario,
];

export function scenarioFor(
  prompt: string,
  attached: boolean,
  list: readonly Scenario[] = scenarios,
): Scenario {
  return list.find((s) => s.trigger.test(prompt) && (attached || !s.attached)) ?? fallbackScenario;
}

/** Fills the placeholders of a line of text. A name that has no value is left empty. */
export function fillText(text: string, values: Readonly<Record<string, string>>): string {
  return text.replace(/\{(\w+)\}/g, (_, name: string) => values[name] ?? "");
}
