// Takes `public/share.png`, the picture that others show when they link to the site.
//
//   pnpm --filter @mirno/site share
//
// It is the top of the page without what can be clicked. Run it after a change to the headline.

import { join } from "node:path";
import { build, openBrowser, serve, site } from "./serve.mjs";

/** What the services that read it ask for. */
const SIZE = { width: 1200, height: 630 };

const server = await serve(await build("public"));
const browser = await openBrowser();
try {
  const page = await browser.newPage({ viewport: SIZE, colorScheme: "dark" });
  await page.goto(server.origin);
  await page.evaluate(() => {
    document.querySelector("nav").remove();
    document.querySelector(".actions").remove();
    document.querySelector(".state").remove();
    document.querySelector(".shore").style.visibility = "hidden";
    // The horizon has to fit into the picture.
    document.querySelector(".text").style.paddingBlock = "40px 48px";
  });
  await page.evaluate(() => document.fonts.ready);
  await page.screenshot({ path: join(site, "public", "share.png") });
} finally {
  await browser.close();
  server.close();
}
