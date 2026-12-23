import { describe, expect, it } from "vitest";
import { startCommand, startConfig } from "./pairing";

const start = {
  program: "/Applications/Mirno.app/Contents/MacOS/mirno-mcp",
  arguments: ["--pairing", "/Users/o'neil/Library/Application Support/Mirno/cli_1.json"],
};

describe("what a paired program is given", () => {
  it("quotes only what a shell would read in another way", () => {
    expect(startCommand(start)).toBe(
      "/Applications/Mirno.app/Contents/MacOS/mirno-mcp --pairing " +
        "'/Users/o'\\''neil/Library/Application Support/Mirno/cli_1.json'",
    );
  });

  it("is an entry an MCP host can read", () => {
    expect(JSON.parse(startConfig(start))).toEqual({
      mcpServers: { mirno: { command: start.program, args: start.arguments } },
    });
  });
});
