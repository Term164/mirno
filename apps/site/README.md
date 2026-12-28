# The website

The page for [mirno.dev](https://mirno.dev). It is one page and an error page, written as files when it is built. It uses the colours, type and parts of the app, from `packages/views`.

```bash
pnpm dev:site
```

```bash
pnpm build:site
```

The result is `apps/site/dist`. Any host of static files can serve it. `public/_headers` holds the security headers in the form that Cloudflare reads. It has no rule for how long a file is kept: Cloudflare would send it with a missing file too, and some are missing for a moment while a new version is rolled out.

## What belongs where

- `config/site.json` has the address of the site. `product.repository` in `config/defaults.json` has the one of the repository. While its `public` is `false`, the site has no link to the repository, no commands to build Mirno and no list of documents.
- Limits such as the number of rows come from `config/defaults.json`.
- `src/sections` has the parts of the page. The words must agree with [`docs/capabilities.md`](../../docs/capabilities.md) and [`docs/threat-model.md`](../../docs/threat-model.md), and follow [section 05 of the design language](../../docs/spec/design-language.md).
- What the site says of Codex must agree with `docs/agents.md`. A test compares the two, and the number of tables with the sample.
- `public/pictures` comes from the real app on sample data. The map comes from the in-memory service of the component tests, because no sample file has that many tables. After a change to how the window looks, run `pnpm screenshots site`.
- `public/share.png` is what others show when they link to the site. After a change to the headline, run `pnpm --filter @mirno/site share`.

## Tests

`pnpm --filter @mirno/site test` builds the site for a public and for a private repository and opens both in a browser. It checks accessibility, five sizes of window, light and dark, the keyboard, every link, the security headers, and that nothing is asked of another host. It is part of `pnpm verify web`. It needs the same Chromium as the component tests.

## Its three states

The site is `private`, `public` or `released`. It links to the repository from `public` on, and offers the download only when `released` in `config/site.json` holds a version. `MIRNO_SITE_STATE=released pnpm dev:site` shows a state without a change to the settings.

## Publish it

It runs on Cloudflare as static files. `wrangler.json` names the addresses. Build it first, then publish with Cloudflare's [Wrangler](https://developers.cloudflare.com/workers/wrangler/), signed in to the account that has the domain:

```bash
pnpm build:site
```

```bash
cd apps/site && wrangler deploy
```

`wrangler rollback` brings back the version before.

## Before it goes live

- The repository is public, `product.repository.public` in `config/defaults.json` is `true`, and the links to it were opened once.
- Cloudflare adds nothing of its own. Its Web Analytics adds a script and its bot protection can set a cookie, and the site says it has neither.
- The headers of `public/_headers` arrive with the live page, an unknown address shows the error page, and `mirno.dev` answers over HTTPS.
