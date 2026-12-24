import "../app.css";
import { describe } from "vitest";
import { checkScenes } from "../lib/testing/accessibility";
import { ALL_SCENES } from "../lib/testing/scenes";

// One file for each screen, so they run at the same time.
describe("a wide window, Catppuccin Frappé", () => {
  checkScenes(ALL_SCENES, {
    width: 1440,
    height: 900,
    theme: "dark",
    palette: "catppuccin-frappe",
  });
});
