/**
 * Goes in the last branch of a switch over a union. A new variant then fails the type check
 * where it is not handled. At run time a variant from a newer service is reported and skipped,
 * so one unknown kind never stops the window.
 */
export function assertNever(value: never, context = "union"): void {
  console.warn(`Ignored an unknown ${context} kind: ${describeKind(value)}.`);
}

/** Like `assertNever` for a switch that must return something: the unknown kind gets `fallback`. */
export function unknownKind<T>(value: never, fallback: T, context = "union"): T {
  assertNever(value, context);
  return fallback;
}

function describeKind(value: unknown): string {
  if (typeof value === "object" && value !== null && "kind" in value) {
    return JSON.stringify((value as { kind: unknown }).kind);
  }
  return JSON.stringify(value) ?? "undefined";
}
