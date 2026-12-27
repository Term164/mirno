import type { AccessRequest, Actor, Catalog, Grant, GrantAction, TableRef } from "@mirno/contracts";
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

/**
 * Who is asking or who holds a grant, in words for the person. An agent goes by the name of its
 * provider when the window knows it.
 */
export function actorLabel(
  actor: Actor,
  providerName?: (providerId: string) => string | undefined,
): string {
  switch (actor.kind) {
    case "person":
      return "you";
    case "agent":
      return providerName?.(actor.providerId) ?? "an agent";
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

/**
 * Whether one yes covers everything the agent reads in its conversation. Mirno asks like this on a
 * local database.
 */
export function coversConversation(
  request: Pick<AccessRequest, "actor" | "tables" | "actions">,
): boolean {
  return (
    request.actor.kind === "agent" &&
    request.tables.length === 0 &&
    request.actions.includes("runQuery")
  );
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

export interface HideableColumn {
  name: string;
  tables: string[];
  /**
   * The account that reads for agents and programs cannot read this column in any of the tables,
   * so there is nothing left to choose.
   */
  restricted: boolean;
}

/**
 * Column names a person can choose to hide, with the tables that have each. A grant hides a name
 * in every table it covers, so one entry stands for all of them.
 */
export function hideableColumns(
  catalog: Pick<Catalog, "tables"> | null,
  covered: readonly TableRef[],
): HideableColumn[] {
  const byName = new Map<string, HideableColumn>();
  for (const table of catalog?.tables ?? []) {
    if (covered.length > 0 && !covered.some((t) => tableKey(t) === tableKey(table))) continue;
    for (const column of table.columns) {
      const known = byName.get(column.name);
      byName.set(column.name, {
        name: column.name,
        tables: [...(known?.tables ?? []), table.name],
        restricted: (known?.restricted ?? true) && column.restricted === true,
      });
    }
  }
  return [...byName.values()];
}
