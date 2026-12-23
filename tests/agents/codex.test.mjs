// Codex against the real service. A script stands in for `codex app-server`.

import { defaults } from "../../scripts/lib/project.mjs";
import { script } from "./harness.mjs";
import { describeAgent } from "./scenarios.mjs";

describeAgent(defaults.agents.codex, {
  version: "0.180.0",
  install: script("fake-codex.mjs", "codex"),
});
