import type { CheckReport } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { passedReport } from "../testing/setup-memory";
import { checkSummary, checkTitle, secretStateText } from "./text";

function withCatalog(status: "passed" | "warning", message: string): CheckReport {
  return passedReport({
    steps: [
      { step: "connect", status: "passed", message: "Connected." },
      { step: "catalog", status, message },
    ],
  });
}

describe("what a finished check says", () => {
  it("says the tables were read when they were", () => {
    const report = withCatalog("passed", "Read 12 tables and views.");
    expect(checkSummary(report)).toBe("Connected. Read 12 tables and views.");
    expect(checkTitle(report)).toBe("Connected");
  });

  it("says what happened when the tables could not be read", () => {
    const failed = withCatalog(
      "warning",
      "The table definitions could not be read. Permission denied.",
    );
    expect(checkSummary(failed)).toBe(
      "Connected. The table definitions could not be read. Permission denied.",
    );
    expect(checkSummary(failed)).not.toMatch(/and read the tables/);
    expect(checkTitle(failed)).toBe("Connected, but the tables were not read");
    const slow = withCatalog("warning", "Reading the table definitions took too long.");
    expect(checkSummary(slow)).toBe("Connected. Reading the table definitions took too long.");
  });

  it("says where a check stopped", () => {
    const stopped = passedReport({ outcome: "needsHostKey" });
    expect(checkSummary(stopped)).toMatch(/SSH host key/);
    expect(checkTitle(stopped)).toBe("Stopped before login");
    const failed = passedReport({ outcome: "failed" });
    expect(checkSummary(failed)).toMatch(/failed/);
    expect(checkTitle(failed)).toBe("The check failed");
  });
});

describe("a password that is not held", () => {
  it("says what stops: the login, or only the changes", () => {
    expect(secretStateText("password", "missing")).toMatch(/connection cannot log in/);
    const changes = secretStateText("changePassword", "missing");
    expect(changes).toMatch(/Changes are off/);
    expect(changes).not.toMatch(/cannot log in/);
  });
});
