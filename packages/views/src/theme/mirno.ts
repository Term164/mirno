import type { Theme } from "./model";

/**
 * Mirno's own two themes, with the values of docs/spec/design-language.md section 02.
 * `colors.css` is written from them, so a window has these colours before any script runs.
 */
export const MIRNO_LIGHT: Theme = {
  id: "mirno-light",
  name: "Mirno Light",
  kind: "light",
  colors: {
    canvas: "#f6f5ef",
    surface: "#fffefa",
    rail: "#eeefe9",
    ink: "#142f33",
    muted: "#526569",
    rule: "#d4dbd6",
    edge: "#6c7e7c",
    accent: "#00665d",
    "on-accent": "#ffffff",
    selected: "#d7eee6",
    sun: "#b3451f",
    production: "#aa3037",
    "on-production": "#ffffff",
    review: "#835205",
    info: "#315d9d",
    success: "#246648",
  },
};

export const MIRNO_DARK: Theme = {
  id: "mirno-dark",
  name: "Mirno Dark",
  kind: "dark",
  colors: {
    canvas: "#101e21",
    surface: "#15282c",
    rail: "#122327",
    ink: "#f4f4eb",
    muted: "#acc0bf",
    rule: "#30474b",
    edge: "#799492",
    accent: "#78ddc4",
    "on-accent": "#102528",
    selected: "#204740",
    sun: "#ffa674",
    production: "#ff9692",
    "on-production": "#3a1013",
    review: "#f5c674",
    info: "#9cc4ff",
    success: "#8ddfab",
  },
};
