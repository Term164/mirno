import { unknownKind, type Environment, type Permission } from "@mirno/contracts";

export type TargetTone = "accent" | "info" | "review" | "production";

export interface TargetIdentity {
  environment: Environment;
  permission: Permission;
  /** RFC 3339 time a dump was taken. Replaces the permission text for dumps. */
  snapshotAt?: string | null | undefined;
}

export interface TargetPresentation {
  /** "Production", "Local", "Unknown". The full word Production is used wherever execution is possible. */
  environment: string;
  /** "Read only", "Review changes", "Restricted", or "18 Dec snapshot" for a dump. */
  detail: string;
  tone: TargetTone;
  /** The detail is the date of a dump and not what the connection allows. */
  snapshot: boolean;
  /** "Production · Read only". */
  text: string;
}

export function environmentLabel(environment: Environment): string {
  switch (environment) {
    case "local":
      return "Local";
    case "sandbox":
      return "Sandbox";
    case "productionDump":
      return "Production dump";
    case "production":
      return "Production";
    case "unclassified":
      return "Unknown";
    default:
      return unknownKind(environment, "Unknown", "environment");
  }
}

/**
 * Where something happens, inside a sentence. "On Unknown" would not say where, so a connection
 * without a known environment goes by its own name.
 */
export function placeLabel(environment: Environment, connectionName: string): string {
  return environment === "unclassified" ? connectionName : environmentLabel(environment);
}

function permissionLabel(permission: Permission): string {
  switch (permission) {
    case "readOnly":
      return "Read only";
    case "reviewChanges":
      return "Review changes";
    case "restricted":
      return "Restricted";
    default:
      return unknownKind(permission, "Restricted", "permission");
  }
}

export function environmentTone(environment: Environment): TargetTone {
  switch (environment) {
    case "local":
      return "accent";
    case "sandbox":
      return "info";
    case "productionDump":
    case "unclassified":
      return "review";
    case "production":
      return "production";
    default:
      return unknownKind(environment, "production", "environment");
  }
}

/** A name that only repeats the environment adds nothing next to it. */
export function repeatsEnvironment(environment: Environment, name: string): boolean {
  return name.trim().toLowerCase() === environmentLabel(environment).toLowerCase();
}

/** "18 Dec" in UTC, so a snapshot reads the same everywhere. */
export function shortUtcDate(iso: string): string | null {
  const time = Date.parse(iso);
  if (Number.isNaN(time)) return null;
  return new Intl.DateTimeFormat("en-GB", {
    day: "numeric",
    month: "short",
    timeZone: "UTC",
  }).format(time);
}

export function presentTarget(identity: TargetIdentity): TargetPresentation {
  const environment = environmentLabel(identity.environment);
  let detail = permissionLabel(identity.permission);
  let snapshot = false;
  if (identity.environment === "productionDump" && identity.snapshotAt) {
    const date = shortUtcDate(identity.snapshotAt);
    if (date) {
      detail = `${date} snapshot`;
      snapshot = true;
    }
  }
  return {
    environment,
    detail,
    snapshot,
    tone: environmentTone(identity.environment),
    text: `${environment} · ${detail}`,
  };
}
