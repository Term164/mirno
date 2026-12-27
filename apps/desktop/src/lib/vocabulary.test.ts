import {
  DIALECTS,
  ENVIRONMENTS,
  defaults,
  isStrictEnvironment,
  limitsFromDefaults,
  mayCreateAccounts,
  mayReadWithoutAsking,
} from "@mirno/contracts";
import { describe, expect, it } from "vitest";

describe("the shared vocabulary", () => {
  it("lists the environments from the safest to the most serious", () => {
    expect(ENVIRONMENTS).toEqual([
      "local",
      "sandbox",
      "productionDump",
      "production",
      "unclassified",
    ]);
  });

  it("treats production and unclassified as strict and nothing else", () => {
    expect(ENVIRONMENTS.filter(isStrictEnvironment)).toEqual(["production", "unclassified"]);
  });

  it("lets agents read without asking on a local database only", () => {
    expect(ENVIRONMENTS.filter(mayReadWithoutAsking)).toEqual(["local"]);
  });

  it("creates accounts wherever the rules of production do not apply", () => {
    for (const environment of ENVIRONMENTS)
      expect(mayCreateAccounts(environment)).toBe(!isStrictEnvironment(environment));
  });

  it("offers the engines in a fixed order", () => {
    expect(DIALECTS).toEqual(["sqlite", "postgres", "mysql"]);
  });

  it("takes the setup limits from the shared defaults", () => {
    expect(limitsFromDefaults()).toEqual({
      nameMaxChars: defaults.setup.nameMaxChars,
      projectNameMaxChars: defaults.setup.projectNameMaxChars,
      hostMaxChars: defaults.setup.hostMaxChars,
      identifierMaxChars: defaults.setup.identifierMaxChars,
      userMaxChars: defaults.setup.userMaxChars,
      pathMaxChars: defaults.setup.pathMaxChars,
      entryMaxChars: defaults.setup.entryMaxChars,
      restrictedColumnsMax: defaults.setup.restrictedColumnsMax,
    });
  });
});
