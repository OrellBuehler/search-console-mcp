# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

A STDIO MCP server that exposes the **official Google Search Console API** (webmasters v3 +
searchconsole v1) as tools for AI agents, centered on **search performance** (clicks, impressions,
CTR, position by query/page/country/device/date), **index health** (URL inspection) and **sitemap
and property management**. Published to npm as `@orellbuehler/search-console-mcp` and run via `npx`;
the compiled `dist/index.js` is the `bin` entry. See `README.md` for the tool catalog and env-var
reference.

With `GOOGLE_API_KEY` set it also registers **Core Web Vitals** tools (`get_core_web_vitals`,
`run_pagespeed`) over the Chrome UX Report API and PageSpeed Insights v5, which authenticate with an
API key instead of the service account.

Note the Indexing API (requesting URL (re)indexing) is a **different, unrelated** API restricted to
job postings and livestreams — it is not used here. Neither is Google Analytics.

## Commands

```bash
npm run build         # tsc -p tsconfig.build.json -> dist/
npm test              # vitest run (all tests)
npm run test:watch    # vitest watch
npm run lint          # eslint src
npm run typecheck     # tsc --noEmit
npm run format        # prettier --write .
npm run format:check  # prettier --check . (what CI runs)
npm run check:api     # tests + contract check against the pinned discovery document
```

Run a single test file or pattern:

```bash
npx vitest run src/__tests__/analytics.test.ts
npx vitest run -t "top_queries"
```

CI (`.github/workflows/ci.yml`) runs `format:check`, `lint`, `typecheck`, `check:api`, and `test` + `build` on
Node 20 and 22 — all must pass. Run them locally before committing.

## API coverage and drift

- `api/searchconsole-v1.json` pins the Google discovery document the tools are written against (it
  describes both `searchconsole` v1 and the `webmasters` v3 methods the tools call on
  `www.googleapis.com`); `api/chromeuxreport-v1.json` and `api/pagespeedonline-v5.json` pin the CrUX
  and PageSpeed Insights documents for the Core Web Vitals tools. `api/discovery.version` holds one
  `<api> <version> <revision>` line per document, and `scripts/discovery.mjs` (`DOCS`) and
  `scripts/update-discovery.mjs` list them; the drift workflow compares all three. A discovery
  document has no release tags and its `revision` moves constantly, so the pin cannot be compared
  byte for byte with upstream: `scripts/api-contract.mjs` only checks that the version file matches
  the revision inside the document. `api/` is in `.prettierignore` (raw upstream JSON).
- `src/__tests__/setup.ts` (vitest `setupFiles`) wraps the `register*Tools` functions with
  `vi.doMock`: with `SEARCH_CONSOLE_ENDPOINT_LOG` set, it logs every registered tool and every
  request its handler makes through the mocked `fetch` (`tool<TAB>method<TAB>path<TAB>query`).
  `src/__tests__/server.test.ts` registers every tool, destructive ones included. Without the env
  var the setup does nothing. A new `register*Tools` module needs an entry in `setup.ts`.
- `scripts/api-contract.mjs` matches that log against the pinned document and fails for a request
  no method matches, a deprecated method, a query parameter the method does not list, a tool no
  test calls, and a method that has neither a tool nor a line in `api-scope.txt`. CI runs it through
  `npm run check:api`.
- `api-scope.txt` accounts for every method without a tool by method id (`*` globs):
  `[out of scope]`, `[not covered yet]` (the backlog; remove a line when a tool covers it) and
  `[spec gaps]` (exact problem lines that are the spec's fault). Stale lines fail.
- `api-drift.yml` runs weekly and on demand: it fetches the live document and diffs the API surface
  against the pinned one with `scripts/api-drift.mjs` (methods, paths, parameters, request and
  response schemas, deprecation). It opens or updates the `api-drift` issue only when a method the
  tools use changed or was removed, or methods were added; a revision-only bump does nothing.
- To move to the live document: `node scripts/update-discovery.mjs`, then `npm run check:api`, give
  every new method a tool or a line in `api-scope.txt` and adapt the tools whose methods changed.

## Architecture

Request flow: `index.ts` reads config, builds the server via `server.ts:createServer(client,
inspectionClient, siteUrl, allowDestructive)`, and connects it over stdio. Each tool calls one of
the two REST clients.

- **`src/index.ts`** — entry point. Stdio transport only (single-account).
- **`src/config.ts`** — reads env at import time and **exits the process** if neither
  `GOOGLE_SERVICE_ACCOUNT_KEY` nor `GOOGLE_SERVICE_ACCOUNT_KEY_PATH` is set. Exports `config`
  (including `siteUrl` from `GOOGLE_SEARCH_CONSOLE_SITE_URL` and `allowDestructive` from
  `GOOGLE_SEARCH_CONSOLE_ALLOW_DESTRUCTIVE`), `client` (webmasters v3: analytics, sitemaps, sites)
  and `inspectionClient` (searchconsole v1: URL inspection).
- **`GOOGLE_API_KEY`** (read in `config.ts`) is one key for both Core Web Vitals APIs. It builds
  `webVitalsClients` (`crux`, `pagespeed`); `createServer` takes them as an optional fifth argument
  and only calls `registerWebVitalsTools` when present, so the tools do not exist without the key.
- **`src/gsc/auth.ts`** — `createTokenProvider(auth)`: signs an RS256 service-account JWT with
  `jose` and exchanges it at `https://oauth2.googleapis.com/token` for an OAuth access token, cached
  until expiry with a 60 s buffer. Single scope (`webmasters`); one provider serves both clients.
  The key JSON is loaded lazily on first use (inline or from a file path). No `googleapis` /
  `google-auth-library` dependency.
- **`src/gsc/client.ts`** — `GoogleSearchConsoleClient`, a thin `fetch` wrapper. One class, four
  instances built from `WEBMASTERS_BASE_URL`, `SEARCHCONSOLE_BASE_URL`, `CRUX_BASE_URL` and
  `PAGESPEED_BASE_URL`; the last two use `authStyle` `"apiKey"` (the token provider returns the key,
  sent as `X-Goog-Api-Key`, never in the URL). `get`/`post`/`put`/`del`;
  `post` and `put` take an optional body (`submit_sitemap` and `add_site` are body-less PUTs) and
  tolerate empty response bodies. Throws on non-2xx with the response body in the message.
- **`src/gsc/format.ts`** — `ok`/`err` (MCP content envelopes; `ok` passes strings through
  unquoted), `resolveSite` (per-tool `site_url` overriding `GOOGLE_SEARCH_CONSOLE_SITE_URL`,
  throwing a helpful error if neither is set) and `defaultDateRange` (28 days ending 3 days ago,
  UTC — Search Console data lags ~2–3 days).
- **`src/tools/*.ts`** — each exports a `register*Tools(server, client, defaultSiteUrl?)` function
  that `server.ts` calls: `analytics` (searchAnalytics/query + `top_queries`/`top_pages` wrappers),
  `sitemaps` and `sites` (both take a fourth `allowDestructive` argument) on the webmasters client,
  `inspection` on the searchconsole client, `webvitals` (`get_core_web_vitals`, `run_pagespeed`) on
  the CrUX and PageSpeed clients. `run_pagespeed` returns a trimmed summary (the raw Lighthouse
  result is megabytes), unlike the other tools which pass the response through.
- **`src/tools/shared.ts`** — Zod shapes reused across tool modules: `siteArg`, `startDateArg`,
  `endDateArg`, `countryArg`, `deviceArg`. Reuse these instead of redeclaring them.

## Conventions

- **ESM with Node16 module resolution: all relative imports must end in `.js`** (e.g.
  `import { ok } from "../gsc/format.js"`), even though the source is `.ts`.
- **Tool handler shape:** `server.tool(name, description, zodShape, async (args) => { try { return
ok(...); } catch (e) { return err(e); } })`. The third argument is a raw Zod shape object. Match this
  try/catch-`ok`/`err` style exactly.
- **Tool args are snake_case** and every field gets a `.describe(...)`. Descriptions are long and
  agent-facing: name the fields that come back, state defaults and limits, and cross-reference
  sibling tools ("For other dimensions use query_search_analytics").
- **Site-scoped tools take an optional `site_url`** resolved through `resolveSite`. Exceptions:
  `add_site` and `delete_site` require an explicit `site_url` — never add or delete the default
  property implicitly.
- **Always `encodeURIComponent` site URLs and sitemap feedpaths in request paths** — they contain
  `://` and would otherwise corrupt the URL.
- **Pass the API through, don't fabricate fields.** Surface whatever Google returns rather than
  hand-mapping into a fixed schema, so the server stays correct if fields are added or renamed.
- **Don't add comments, docstrings, or type annotations** unless they already exist in the file
  you're editing (per global preference).
- **Scope of writes:** sitemap submit/delete and site add/delete only. Do **not** add Indexing API
  calls, property verification, or user/permission management.
- **Destructive tools are opt-in.** `delete_sitemap` and `delete_site` are only registered when
  `allowDestructive` is true (`GOOGLE_SEARCH_CONSOLE_ALLOW_DESTRUCTIVE`). Implemented as an early
  `if (!allowDestructive) return;` in the register function, with the gated tools after it, so the
  gating is one obvious line rather than a per-tool condition. Any new delete or irreversible write
  goes below that line.
- **Secrets:** the repo is public. Never log the service account key or access tokens; only read
  them from env. Tests use a locally generated throwaway RSA key.

## Releasing

Actions > Publish > Run workflow > version (or `gh workflow run publish.yml -f version=X.Y.Z`),
from `main`. It stamps that version into `package.json` and `package-lock.json`
(`scripts/set-version.sh`; the committed version is a `0.0.0` placeholder, the server reads it from
`package.json` at runtime), tests, publishes to npm (retried on Sigstore flakes), then creates the tag
`vX.Y.Z` and the GitHub release. After publishing it installs the package with `npx` on Linux, macOS
and Windows and checks `initialize` and `tools/list` (`scripts/smoke-test.mjs`). Tick `dry_run` to
build, test, `npm publish --dry-run` and smoke-test the packed tarball without publishing. Drafting a
release in the GitHub UI also publishes (version = tag without the `v`). Dependabot patch and minor
PRs merge themselves once CI passes (`dependabot-automerge.yml`).

## Tests

Tests live in `src/__tests__/*.test.ts`. Tool tests pass a fake `{ tool: (name, desc, schema,
handler) => ... }` server to the `register*Tools` function to capture handlers, construct a real
`GoogleSearchConsoleClient` with a fake token provider (`async () => "tok"`), then stub global
`fetch` and assert the exact request URL (path + `searchParams`) and request bodies — including the
percent-encoding of site URLs and feedpaths, which is the part most likely to regress.
`analytics.test.ts` uses fake timers to pin `defaultDateRange` and asserts the exact JSON body sent
to `searchAnalytics/query` (filter wrapping into `dimensionFilterGroups`, rowLimit defaulting,
omitted optionals staying absent). `client.test.ts` covers URL building, body-less PUTs, empty
bodies and error handling; `auth.test.ts` signs with a generated RSA key and asserts the JWT
header/claims, the `webmasters` scope and token caching; `config.ts` reads env at import time and
exits if it's missing, so `config.test.ts` `vi.resetModules()` + `vi.stubEnv(...)` then dynamically
`import()`s it.

Gated modules (`sites`, `sitemaps`) take `allowDestructive` as an argument of the test `collect()`
helper and assert the **exact list of registered tool names** when it is false, so a new destructive
tool added above the gate fails the test.
