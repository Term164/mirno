import type { Actor, Catalog, Grant, GrantAction, TableRef } from "@mirno/contracts";
import { tableKey } from "../sql";

/** A grant works until it is revoked or its time is up. */
export function isGrantActive(grant: Grant, now: number): boolean {
  return grant.revokedAt === null && Date.parse(grant.expiresAt) > now;
}

/** Active grants first, then the ones that ended, each kept in the order given. */
export function splitGrants(
  grants: readonly Grant[],
  now: number,
): { active: Grant[]; past: Grant[] } {
  return {
    active: grants.filter((grant) => isGrantActive(grant, now)),
    past: grants.filter((grant) => !isGrantActive(grant, now)),
  };
}

/** Who is asking or who holds a grant, in words for the person. */
export function actorLabel(actor: Actor): string {
  switch (actor.kind) {
    case "person":
      return "you";
    case "agent":
      return "an agent";
    case "externalClient":
      return actor.name;
  }
}

/** What an action lets the one that asks do. A program has a name; an agent has a provider. */
export function actionLabel(action: GrantAction, actor: Actor): string {
  const program = actor.kind === "externalClient" ? actor.name : null;
  switch (action) {
    case "readMetadata":
      return "Read table and column definitions";
    case "runQuery":
      return "Run read-only queries";
    case "shareWithProvider":
      return `Send rows to ${program ?? "the model provider"}`;
    case "showInHost":
      return `Show results in ${program ?? "this window"}`;
  }
}

/** The tables a grant or a request covers. Empty means everything the restricted reader can see. */
export function tablesText(tables: readonly TableRef[]): string {
  return tables.length === 0
    ? "Every table the restricted reader can see"
    : tables.map(tableKey).join(", ");
}

export interface GrantDescription {
  actor: string;
  tables: string;
  actions: string;
  /** Column names the grant hides, or null when it hides none. */
  hidden: string | null;
}

export function describeGrant(grant: Grant): GrantDescription {
  return {
    actor: actorLabel(grant.actor),
    tables: tablesText(grant.tables),
    actions: grant.actions.map((action) => actionLabel(action, grant.actor)).join(" · "),
    hidden: grant.deniedColumns.length > 0 ? grant.deniedColumns.join(", ") : null,
  };
}

/**
 * Column names a person can choose to hide, with the tables that have each. A grant hides a name
 * in every table it covers, so one entry stands for all of them.
 */
export function hideableColumns(
  catalog: Pick<Catalog, "tables"> | null,
  covered: readonly TableRef[],
): { name: string; tables: string[] }[] {
  const byName = new Map<string, string[]>();
  for (const table of catalog?.tables ?? []) {
    if (covered.length > 0 && !covered.some((t) => tableKey(t) === tableKey(table))) continue;
    for (const column of table.columns) {
      byName.set(column.name, [...(byName.get(column.name) ?? []), table.name]);
    }
  }
  return [...byName].map(([name, tables]) => ({ name, tables }));
}
