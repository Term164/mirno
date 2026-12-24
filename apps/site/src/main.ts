import { hydrate } from "svelte";
import "./site.css";
import { pages, type PageName } from "./pages";

const target = document.getElementById("page")!;
hydrate(pages[target.dataset["page"] as PageName], { target });
