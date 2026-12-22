# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

A STDIO MCP server that exposes the **official Google Search Console API** (webmasters v3 +
searchconsole v1) as tools for AI agents, centered on **search performance** (clicks, impressions,
CTR, position by query/page/country/device/date), **index health** (URL inspection) and **sitemap
and property management**. A Rust crate (ported from TypeScript) that builds the binary
`search-console-mcp`. It is distributed three ways: GitHub Release assets, the npm package
`@orellbuehler/search-console-mcp` (prebuilt binaries for five platforms behind a tiny Node launcher,
`bin/search-console-mcp.js`, run via `npx`), and `cargo install --git`. See `README.md` for the tool
catalog and env-var reference.

With `GOOGLE_API_KEY` set it also registers **Core Web Vitals** tools (`get_core_web_vitals`,
`run_pagespeed`) over the Chrome UX Report API and PageSpeed Insights v5, which authenticate with an
API key instead of the service account.

Note the Indexing API (requesting URL (re)indexing) is a **different, unrelated** API restricted to
job postings and livestreams — it is not used here. Neither is Google Analytics.

## Commands

```bash
cargo build --release                        # target/release/search-console-mcp
cargo test                                   # all unit and integration tests
cargo fmt --check                            # cargo fmt to fix
cargo clippy --all-targets -- -D warnings
scripts/check-api.sh                         # tests with request logging, then the contract check against the pinned discovery documents
node scripts/update-discovery.mjs            # pin the live discovery documents
scripts/check-npm-package.sh                 # needs binaries/linux-x64/search-console-mcp (see below)
```

Run a single test file or pattern:

```bash
cargo test --test analytics
cargo test --test analytics top_queries
```

CI (`.github/workflows/ci.yml`) runs fmt, clippy, test, the API contract check, a build of all five
targets (`build.yml`, a reusable workflow also used by `publish.yml`) and
`scripts/check-npm-package.sh`. The first three gates also run locally on every commit via
[prek](https://github.com/j178/prek) hooks (`.pre-commit-config.yaml`); run `prek install` once per
clone. Run them locally before committing.

## Disk hygiene

`target/` grows to several GB. When work in this repo is finished, run `cargo clean`, and remove any
temporary worktrees (`git worktree remove`).

## API coverage and drift

- `api/searchconsole-v1.json` pins the Google discovery document the tools are written against (it
  describes both `searchconsole` v1 and the `webmasters` v3 methods the tools call on
  `www.googleapis.com`); `api/chromeuxreport-v1.json` and `api/pagespeedonline-v5.json` pin the CrUX
  and PageSpeed Insights documents for the Core Web Vitals tools. `api/discovery.version` holds one
  `<api> <version> <revision>` line per document, and `scripts/discovery.mjs` (`DOCS`) and
  `scripts/update-discovery.mjs` list them; the drift workflow compares all three. A discovery
  document has no release tags and its `revision` moves constantly, so the pin cannot be compared
  byte for byte with upstream: `scripts/api-contract.mjs` only checks that the version file matches
  the revision inside the document.
- With `SEARCH_CONSOLE_ENDPOINT_LOG` set, the test harness (`tests/common/mod.rs`) logs every tool a
  test registers and every request `Env::call` makes against the mock (`tool<TAB>method<TAB>path<TAB>query`).
  The mock serves the clients under the real path prefixes (`/webmasters/v3`, `/v1`,
  `/pagespeedonline/v5`) so the paths match the discovery templates.
- `scripts/api-contract.mjs` matches that log against the pinned documents and fails for a request
  no method matches, a deprecated method, a query parameter the method does not list, a tool no
  test calls, and a method that has neither a tool nor a line in `api-scope.txt`. CI runs it after
  the tests; locally run `scripts/check-api.sh`.
- `api-scope.txt` accounts for every method without a tool by method id (`*` globs):
  `[out of scope]`, `[not covered yet]` (the backlog; remove a line when a tool covers it) and
  `[spec gaps]` (exact problem lines that are the spec's fault). Stale lines fail.
- `api-drift.yml` runs weekly and on demand: it fetches the live document and diffs the API surface
  against the pinned one with `scripts/api-drift.mjs` (methods, paths, parameters, request and
  response schemas, deprecation). It opens or updates the `api-drift` issue only when a method the
  tools use changed or was removed, or methods were added; a revision-only bump does nothing.
- To move to the live document: `node scripts/update-discovery.mjs`, then `scripts/check-api.sh`,
  give every new method a tool or a line in `api-scope.txt` and adapt the tools whose methods changed.

## Architecture

Request flow: `main.rs` reads `Config::from_env()` (exits with a message when neither
`GOOGLE_SERVICE_ACCOUNT_KEY` nor `GOOGLE_SERVICE_ACCOUNT_KEY_PATH` is set), builds the `Ctx` with
`config.ctx()`, the `Registry` with `server.rs:build_registry(ctx, allow_destructive)` and serves it
over stdio with `rmcp`.

- **`src/config.rs`** — parses env: `site_url` from `GOOGLE_SEARCH_CONSOLE_SITE_URL`,
  `allow_destructive` from `GOOGLE_SEARCH_CONSOLE_ALLOW_DESTRUCTIVE` (`1`/`true`/`yes`), `api_key`
  from `GOOGLE_API_KEY`. `Config::from_lookup` takes a lookup closure so tests never touch the real
  environment. `Config::ctx` builds the clients: `client` (webmasters v3: analytics, sitemaps,
  sites) and `inspection` (searchconsole v1) share one token provider; with an API key it also
  builds `web_vitals` (`crux`, 30 s timeout; `pagespeed`, 120 s).
- **`src/gsc/auth.rs`** — `TokenProvider`: signs an RS256 service-account JWT with `ring` and
  exchanges it at `https://oauth2.googleapis.com/token` for an OAuth access token, cached until
  expiry with a 60 s buffer. Single scope (`webmasters`). The key JSON is loaded lazily on first use
  (inline or from a file path). `TokenProvider::with` takes the token URL and a `Clock` for tests.
- **`src/gsc/client.rs`** — `GscClient`, a thin `reqwest` wrapper (rustls with ring, no OpenSSL).
  `Auth` is `ServiceAccount` (bearer from the provider), `Bearer` (fixed token, tests) or `ApiKey`
  (sent as `X-Goog-Api-Key`, never in the URL). `get`/`post`/`put`/`del`; `post` and `put` take an
  optional body (`submit_sitemap` and `add_site` are body-less PUTs) and tolerate empty response
  bodies. Errors on non-2xx carry `<status> <reason>: <body>`. Redirects are not followed, so the
  API key and the signed assertion never leave the Google host, and `url` refuses `.` and `..` path
  segments (a sitemap URL of `..` would otherwise address the property). TLS uses the system's CA
  certificates.
- **`src/gsc/format.rs`** — `resolve_site` (per-tool `site_url` overriding the default, throwing a
  helpful error if neither is set), `default_date_range` (28 days ending 3 days ago, UTC — Search
  Console data lags ~2–3 days), `counted` (`{count, ...res}`) and `put` (insert when present).
- **`src/registry.rs`** — `Registry::tool(name, description, schema, handler)`, `Ctx` (clients,
  default site, clock), `Args`. `Registry::call` validates arguments against the schema and turns
  handler results into the MCP text outcome (strings pass through unquoted, everything else via
  `js::stringify`).
- **`src/schema.rs`** — a schema DSL that mirrors zod 4: emits the JSON Schema `tools/list` serves,
  validates arguments and reproduces zod's error messages. `tools/list` is byte-for-byte what the
  TypeScript original served, minus its per-tool `execution` field (`tests/fixtures/tools-list.json`,
  checked by `tests/server.rs`); do not "tidy" descriptions or key order.
- **`src/js.rs`, `src/v8json.rs`** — JavaScript-compatible number formatting, `JSON.stringify` key
  order, `trim`, property `length`/object spread semantics and V8 `JSON.parse` error texts
  (`js::parse` accepts up to 512 levels of nesting). Tool
  output is text, so these keep it identical to the original; use them instead of `serde_json`
  formatting when producing text a client sees.
- **`src/tools/*.rs`** — each exports `pub fn register(r: &mut Registry)` (`sitemaps` and `sites`
  take a second `allow_destructive` argument): `analytics` (searchAnalytics/query + `top_queries`/
  `top_pages` wrappers), `sitemaps`, `sites`, `inspection`, `webvitals` (`get_core_web_vitals`,
  `run_pagespeed`; registers nothing without `ctx.web_vitals`). `run_pagespeed` returns a trimmed
  summary (the raw Lighthouse result is megabytes), unlike the other tools which pass the response
  through.
- **`src/tools/shared.rs`** — schema builders reused across tool modules: `site_arg`,
  `start_date_arg`, `end_date_arg`, `country_arg`, `device_arg`, `scope_arg`. Reuse these instead
  of redeclaring them.

## Release builds and packaging

- `build.yml` (reusable) builds the five targets: linux x64 and arm64 as static musl (native runners,
  `musl-tools`, `CC_<target>=musl-gcc`), macOS x64 and arm64, windows x64 (MSVC).
- The committed version is the placeholder `0.0.0` in `Cargo.toml`, `Cargo.lock` and `package.json`;
  never bump it. A release stamps the real version at build time with `scripts/set-version.sh X.Y.Z`
  (`scripts/check-npm-package.sh` checks both files agree).
- Actions are pinned to commit SHAs in every workflow; dependabot (cargo and github-actions) keeps
  them current.

## Releasing

Actions > Publish > Run workflow > version (or `gh workflow run publish.yml -f version=X.Y.Z`),
from `main`. It builds all targets through `build.yml` with that version, lays the binaries out under
`binaries/<platform>-<arch>/`, tests, publishes to npm with trusted publishing (retried on Sigstore
flakes), then creates the tag `vX.Y.Z` and the GitHub release with
`search-console-mcp-<platform>[.exe]` and `SHA256SUMS`. After publishing it installs the package with
`npx` on Linux, macOS and Windows and checks `initialize` and `tools/list` (`scripts/smoke-test.mjs`).
Tick `dry_run` to build, test, `npm publish --dry-run` and smoke-test the packed tarball without
publishing. Drafting a release in the GitHub UI also publishes (version = tag without the `v`).
Dependabot patch and minor PRs merge themselves once CI passes (`dependabot-automerge.yml`).

## Conventions

- **Tool handler shape:** `r.tool(name, description, object(vec![...]), |ctx, a| async move {
  let site = resolve_site(a.str("site_url"), ctx.site_url.as_deref())?; ... Ok(value) })`. The
  schema is `object(vec![])` when there are no params; errors convert through `?` into the error
  envelope. Match the surrounding style.
- **Tool args are snake_case** and every field gets a `.describe(...)`. Descriptions are long and
  agent-facing: name the fields that come back, state defaults and limits, and cross-reference
  sibling tools ("For other dimensions use query_search_analytics"). A changed description or schema
  changes `tools/list`: update `tests/fixtures/tools-list.json` in the same change.
- **Site-scoped tools take an optional `site_url`** resolved through `resolve_site`. Exceptions:
  `add_site` and `delete_site` require an explicit `site_url` — never add or delete the default
  property implicitly.
- **Always `enc` (encodeURIComponent) site URLs and sitemap feedpaths in request paths** — they
  contain `://` and would otherwise corrupt the URL.
- **Pass the API through, don't fabricate fields.** Surface whatever Google returns rather than
  hand-mapping into a fixed schema, so the server stays correct if fields are added or renamed.
- **Don't add comments, docstrings, or type annotations** unless they already exist in the file
  you're editing (per global preference).
- **Scope of writes:** sitemap submit/delete and site add/delete only. Do **not** add Indexing API
  calls, property verification, or user/permission management.
- **Destructive tools are opt-in.** `delete_sitemap` and `delete_site` are only registered when
  `allow_destructive` is true. Implemented as an early `if !allow_destructive { return; }` in the
  register function, with the gated tools after it, so the gating is one obvious line rather than a
  per-tool condition. Any new delete or irreversible write goes below that line.
- **Secrets:** the repo is public. Never log the service account key or access tokens; only read
  them from env. Tests use a throwaway RSA key (`tests/fixtures/test-key.pem`) that no Google
  account knows.

## Tests

Integration tests live in `tests/*.rs` and drive the registry against a wiremock server.
`tests/common/mod.rs` provides `env()` (all tools, default site `https://example.com/`), `site(..)`
and `with(Setup { site, destructive, web_vitals })`, a fixed clock (`NOW`, 2026-08-23 12:00 UTC) for
`default_date_range`, and the reply builders `ok`/`raw`/`empty`. `e.script(...)` queues replies,
`e.call(name, args)` returns the tool outcome and `e.requests()` the recorded upstream requests, so
tests assert the exact path (including the percent-encoding of site URLs and feedpaths, the part
most likely to regress), query, headers and body. `tests/auth.rs` signs with the fixture key against
a mock token endpoint and verifies the JWT header, claims, signature and caching; `tests/client.rs`
covers URL building, body-less PUTs, empty bodies, error texts and timeouts; `tests/server.rs`
compares `tools/list` and the validation errors with the fixtures captured from the TypeScript
server, checks the destructive and web vitals gating, and runs the binary over stdio. The unit tests
in `src/config.rs` cover the env parsing. Only mock servers are used; never point a test at Google.
