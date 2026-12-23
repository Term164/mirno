import { defaults } from "./defaults";
import type { Dialect } from "./generated/Dialect";
import type { Environment } from "./generated/Environment";
import type { SetupLimits } from "./generated/SetupLimits";

/** From the safest target to the most serious. A new environment fails the type check until it is ranked. */
export const ENVIRONMENT_RANK: Record<Environment, number> = {
  local: 0,
  sandbox: 1,
  productionDump: 2,
  production: 3,
  unclassified: 4,
};

/** Every environment, safest first. */
export const ENVIRONMENTS: readonly Environment[] = (
  Object.keys(ENVIRONMENT_RANK) as Environment[]
).sort((a, b) => ENVIRONMENT_RANK[a] - ENVIRONMENT_RANK[b]);

/** Environments where an unchecked change could do harm. The service treats them the same way. */
const STRICT: Record<Environment, boolean> = {
  local: false,
  sandbox: false,
  productionDump: false,
  production: true,
  unclassified: true,
};

export function isStrictEnvironment(environment: Environment): boolean {
  return STRICT[environment];
}

/** Every engine, in the order the person is offered them. A new dialect fails the type check until it is placed. */
const DIALECT_ORDER: Record<Dialect, number> = { sqlite: 0, postgres: 1, mysql: 2 };

export const DIALECTS: readonly Dialect[] = (Object.keys(DIALECT_ORDER) as Dialect[]).sort(
  (a, b) => DIALECT_ORDER[a] - DIALECT_ORDER[b],
);

/** The limits a setup window assumes until the service answers: the numbers the service starts from. */
export function limitsFromDefaults(): SetupLimits {
  const setup = defaults.setup;
  return {
    nameMaxChars: setup.nameMaxChars,
    projectNameMaxChars: setup.projectNameMaxChars,
    hostMaxChars: setup.hostMaxChars,
    identifierMaxChars: setup.identifierMaxChars,
    userMaxChars: setup.userMaxChars,
    pathMaxChars: setup.pathMaxChars,
    entryMaxChars: setup.entryMaxChars,
    restrictedColumnsMax: setup.restrictedColumnsMax,
  };
}
