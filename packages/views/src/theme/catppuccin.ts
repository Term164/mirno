import { mix } from "./color";
import type { Theme } from "./model";

/**
 * The four flavours of Catppuccin. The colours below are its palette, version 1.8.0, copied from
 * https://github.com/catppuccin/palette (MIT, see THIRD_PARTY_NOTICES.txt). Each theme names the
 * palette colour it uses. Where a palette colour cannot be read on the grounds Mirno draws it on,
 * the value is written out beside the name and the reason, and it keeps the hue of the original:
 * only its lightness moves, and no further than `themeProblems` asks.
 *
 * The same in every flavour: the editor and raised views are base, the window is mantle and the
 * project pane is crust. The accent is mauve. A selection is mauve over base, because the
 * selection the style guide asks for (overlay2 at 20 to 30%) leaves muted text below 4.5:1.
 */

const latte = {
  rosewater: "#dc8a78",
  flamingo: "#dd7878",
  pink: "#ea76cb",
  mauve: "#8839ef",
  red: "#d20f39",
  maroon: "#e64553",
  peach: "#fe640b",
  yellow: "#df8e1d",
  green: "#40a02b",
  teal: "#179299",
  sky: "#04a5e5",
  sapphire: "#209fb5",
  blue: "#1e66f5",
  lavender: "#7287fd",
  text: "#4c4f69",
  subtext1: "#5c5f77",
  subtext0: "#6c6f85",
  overlay2: "#7c7f93",
  overlay1: "#8c8fa1",
  overlay0: "#9ca0b0",
  surface2: "#acb0be",
  surface1: "#bcc0cc",
  surface0: "#ccd0da",
  base: "#eff1f5",
  mantle: "#e6e9ef",
  crust: "#dce0e8",
} as const;

const frappe = {
  rosewater: "#f2d5cf",
  flamingo: "#eebebe",
  pink: "#f4b8e4",
  mauve: "#ca9ee6",
  red: "#e78284",
  maroon: "#ea999c",
  peach: "#ef9f76",
  yellow: "#e5c890",
  green: "#a6d189",
  teal: "#81c8be",
  sky: "#99d1db",
  sapphire: "#85c1dc",
  blue: "#8caaee",
  lavender: "#babbf1",
  text: "#c6d0f5",
  subtext1: "#b5bfe2",
  subtext0: "#a5adce",
  overlay2: "#949cbb",
  overlay1: "#838ba7",
  overlay0: "#737994",
  surface2: "#626880",
  surface1: "#51576d",
  surface0: "#414559",
  base: "#303446",
  mantle: "#292c3c",
  crust: "#232634",
} as const;

const macchiato = {
  rosewater: "#f4dbd6",
  flamingo: "#f0c6c6",
  pink: "#f5bde6",
  mauve: "#c6a0f6",
  red: "#ed8796",
  maroon: "#ee99a0",
  peach: "#f5a97f",
  yellow: "#eed49f",
  green: "#a6da95",
  teal: "#8bd5ca",
  sky: "#91d7e3",
  sapphire: "#7dc4e4",
  blue: "#8aadf4",
  lavender: "#b7bdf8",
  text: "#cad3f5",
  subtext1: "#b8c0e0",
  subtext0: "#a5adcb",
  overlay2: "#939ab7",
  overlay1: "#8087a2",
  overlay0: "#6e738d",
  surface2: "#5b6078",
  surface1: "#494d64",
  surface0: "#363a4f",
  base: "#24273a",
  mantle: "#1e2030",
  crust: "#181926",
} as const;

const mocha = {
  rosewater: "#f5e0dc",
  flamingo: "#f2cdcd",
  pink: "#f5c2e7",
  mauve: "#cba6f7",
  red: "#f38ba8",
  maroon: "#eba0ac",
  peach: "#fab387",
  yellow: "#f9e2af",
  green: "#a6e3a1",
  teal: "#94e2d5",
  sky: "#89dceb",
  sapphire: "#74c7ec",
  blue: "#89b4fa",
  lavender: "#b4befe",
  text: "#cdd6f4",
  subtext1: "#bac2de",
  subtext0: "#a6adc8",
  overlay2: "#9399b2",
  overlay1: "#7f849c",
  overlay0: "#6c7086",
  surface2: "#585b70",
  surface1: "#45475a",
  surface0: "#313244",
  base: "#1e1e2e",
  mantle: "#181825",
  crust: "#11111b",
} as const;

/** How much mauve a selection holds, over base. */
const SELECTED = { light: 16, dark: 14 } as const;

export const CATPPUCCIN_LATTE: Theme = {
  id: "catppuccin-latte",
  name: "Catppuccin Latte",
  kind: "light",
  colors: {
    canvas: latte.mantle,
    surface: latte.base,
    rail: latte.crust,
    ink: latte.text,
    // subtext1 #5c5f77 is 4.4:1 on a hovered row of the project pane.
    muted: "#595c74",
    rule: latte.surface0,
    // The overlays are below 3:1 on a notice, so the outline of a control is the lighter subtext.
    edge: latte.subtext0,
    // mauve #8839ef is 4.2:1 on its own wash and 3.9:1 on a hovered row of the project pane.
    accent: "#7c26e0",
    "on-accent": latte.base,
    selected: mix(latte.mauve, latte.base, SELECTED.light),
    sun: latte.peach,
    // red #d20f39 is 4.1:1 on its own wash, where the word Production stands.
    production: "#be0029",
    "on-production": latte.base,
    // yellow #df8e1d is 2.3:1 on base. No yellow is text on a light ground, so this is its amber.
    review: "#954900",
    // blue #1e66f5 is 3.8:1 on its own wash.
    info: "#0450de",
    // green #40a02b is 3.0:1 on base.
    success: "#006e00",
  },
  syntax: {
    // green #40a02b is 3.0:1 on base.
    string: "#006f00",
    // teal #179299 is 3.3:1 on base. Sky, the palette's colour for operators, is 2.5:1.
    operator: "#006a71",
    // Numbers are not peach here. Peach that can be read on base is a red, and red is for
    // Production. They take the colour of review, as in Mirno's own themes.
  },
};

export const CATPPUCCIN_FRAPPE: Theme = {
  id: "catppuccin-frappe",
  name: "Catppuccin Frappé",
  kind: "dark",
  colors: {
    canvas: frappe.mantle,
    surface: frappe.base,
    rail: frappe.crust,
    ink: frappe.text,
    // subtext0 is 4.2:1 on the wash of review, so muted text is the palette's lighter subtext.
    muted: frappe.subtext1,
    rule: frappe.surface0,
    // overlay1, the outline in the other dark flavours, is 2.8:1 on a selection here.
    edge: frappe.overlay2,
    // mauve #ca9ee6 is 4.4:1 on a selection.
    accent: "#cea2ea",
    "on-accent": frappe.crust,
    selected: mix(frappe.mauve, frappe.base, SELECTED.dark),
    sun: frappe.peach,
    // red #e78284 is 4.0:1 on its own wash, where the word Production stands.
    production: "#fd9697",
    "on-production": frappe.crust,
    review: frappe.yellow,
    // Sapphire in the dark flavours. Blue is too close to mauve to tell Sandbox from Local.
    info: frappe.sapphire,
    success: frappe.green,
  },
  syntax: {
    string: frappe.green,
    // peach #ef9f76 is 4.49:1 on a selection.
    number: "#f0a077",
    type: frappe.yellow,
    operator: frappe.sky,
  },
};

export const CATPPUCCIN_MACCHIATO: Theme = {
  id: "catppuccin-macchiato",
  name: "Catppuccin Macchiato",
  kind: "dark",
  colors: {
    canvas: macchiato.mantle,
    surface: macchiato.base,
    rail: macchiato.crust,
    ink: macchiato.text,
    muted: macchiato.subtext0,
    rule: macchiato.surface0,
    edge: macchiato.overlay1,
    accent: macchiato.mauve,
    "on-accent": macchiato.crust,
    selected: mix(macchiato.mauve, macchiato.base, SELECTED.dark),
    sun: macchiato.peach,
    production: macchiato.red,
    "on-production": macchiato.crust,
    review: macchiato.yellow,
    info: macchiato.sapphire,
    success: macchiato.green,
  },
  syntax: {
    string: macchiato.green,
    number: macchiato.peach,
    type: macchiato.yellow,
    operator: macchiato.sky,
  },
};

export const CATPPUCCIN_MOCHA: Theme = {
  id: "catppuccin-mocha",
  name: "Catppuccin Mocha",
  kind: "dark",
  colors: {
    canvas: mocha.mantle,
    surface: mocha.base,
    rail: mocha.crust,
    ink: mocha.text,
    muted: mocha.subtext0,
    rule: mocha.surface0,
    edge: mocha.overlay1,
    accent: mocha.mauve,
    "on-accent": mocha.crust,
    selected: mix(mocha.mauve, mocha.base, SELECTED.dark),
    sun: mocha.peach,
    production: mocha.red,
    "on-production": mocha.crust,
    review: mocha.yellow,
    info: mocha.sapphire,
    success: mocha.green,
  },
  syntax: {
    string: mocha.green,
    number: mocha.peach,
    type: mocha.yellow,
    operator: mocha.sky,
  },
};

/**
 * Comments are muted text in every flavour. Overlay2, the palette's colour for them, is below
 * 4.5:1 on a selection. Keywords are the accent, which is mauve.
 */
export const CATPPUCCIN_THEMES: readonly Theme[] = [
  CATPPUCCIN_LATTE,
  CATPPUCCIN_FRAPPE,
  CATPPUCCIN_MACCHIATO,
  CATPPUCCIN_MOCHA,
];
