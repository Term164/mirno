import "../app.css";
import { describe } from "vitest";
import { checkScenes } from "../lib/testing/accessibility";
import { ALL_SCENES } from "../lib/testing/scenes";

// One file for each screen, so they run at the same time.
describe("a window of 1440 by 900 at 200% zoom, dark", () => {
  checkScenes(ALL_SCENES, { width: 720, height: 450, theme: "dark" });
});
