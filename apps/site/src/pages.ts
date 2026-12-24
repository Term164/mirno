import Home from "./Home.svelte";
import Missing from "./Missing.svelte";

export const pages = { home: Home, missing: Missing };

export type PageName = keyof typeof pages;
