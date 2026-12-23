// Claude Code against the real service. A script stands in for Claude Code. The bridge, the private
// link and `mirno-mcp` are real.

import { defaults } from "../../scripts/lib/project.mjs";
import { script } from "./harness.mjs";
import { describeAgent } from "./scenarios.mjs";

describeAgent(defaults.agents.claudeCode, {
  version: "2.1.356",
  install: script("fake-claude.mjs", "claude"),
});
