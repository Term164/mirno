import type { Grant } from "@mirno/contracts";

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
