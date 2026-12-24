import { render as toHtml } from "svelte/server";
import { pages, type PageName } from "./pages";

export const render = (page: PageName) => toHtml(pages[page]);
