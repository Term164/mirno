import "../app.css";
import { describe } from "vitest";
import { checkScenes } from "../lib/testing/accessibility";
import { ALL_SCENES } from "../lib/testing/scenes";

// One file for each screen, so they run at the same time.
describe("a narrow window, light", () => {
  checkScenes(ALL_SCENES, { width: 960, height: 720, theme: "light" });
});
