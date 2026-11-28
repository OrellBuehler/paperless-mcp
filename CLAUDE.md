# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

An MCP server that exposes the Paperless-ngx REST API as tools for AI agents, plus optional local-vector semantic search. Published to npm as `@orellbuehler/paperless-mcp` and runs via `npx`; the compiled `dist/index.js` is the `bin` entry. See `README.md` for the full tool catalog and env-var reference.

## Commands

```bash
npm run build         # tsc -> dist/
npm test              # vitest run (all tests)
npm run test:watch    # vitest watch
npm run lint          # eslint src
npm run typecheck     # tsc --noEmit
npm run format        # prettier --write .
npm run format:check  # prettier --check . (what CI runs)
npm run spec:update   # refetch paperless-openapi.yaml from a live instance (needs PAPERLESS_URL + PAPERLESS_TOKEN)
npm run spec:drift    # check tool endpoints against paperless-openapi.yaml (--latest <schema> diffs against another schema)
npm run test:live     # smoke test against a throwaway instance (needs PAPERLESS_LIVE_URL + PAPERLESS_LIVE_TOKEN)
```

Run a single test file or pattern:

```bash
npx vitest run src/__tests__/core-tools.test.ts
npx vitest run -t "update_correspondent PATCHes"
```

CI (`.github/workflows/ci.yml`) runs `format:check`, `lint`, `typecheck`, and `test` in that order — all must pass. The same four gates run locally on every commit via [prek](https://github.com/j178/prek) pre-commit hooks (`.pre-commit-config.yaml`); run `prek install` once per clone to enable them. Bypass with `git commit --no-verify` if needed.

`.github/workflows/api-drift.yml` (weekly, manual, and on PRs touching its inputs) boots the latest Paperless-ngx image and runs `scripts/api-drift.mjs` against its schema plus `src/__tests__/live.test.ts` against the instance; drift opens an `api-drift` issue. The script finds endpoints by walking `src/` for string/template literals starting with `/api/` and reading `method` from the call's options, so keep paths as literals in the `client.*` call (a path built elsewhere is only checked for existence, not method). When a new tool can be exercised on an empty instance, add it to the live test.

## Architecture

Request flow: `index.ts` picks a transport based on `MCP_TRANSPORT`, then `server.ts:createServer(client)` registers all tool groups against a `PaperlessClient`. Every tool ultimately calls `client.fetch(...)` against the Paperless REST API.

- **`src/server.ts`** — reads its version from `package.json` (resolved relative to the module, so it works from `dist/`), and registers tools through a proxy of the server that attaches each tool's annotations from `tools/annotations.ts` and skips tools filtered out by `PAPERLESS_TOOLSETS` (whole register groups), `PAPERLESS_READ_ONLY` (only `readOnlyHint: true`) and `PAPERLESS_DISABLED_TOOLS`. The tool files call `server.tool(...)` without annotations. `index.ts` runs `checkToolSelection()` at startup, which dry-runs registration with the admin client, warns about unknown disabled tools, and exits if the filters leave no tools.
- **`src/index.ts`** — entry point. `http` transport → `startHttpServer()`; otherwise stdio with `adminClient`.
- **`src/config.ts`** — reads env at import time and **exits the process** if `PAPERLESS_URL`/`PAPERLESS_TOKEN` are missing. Exports `adminClient` and `clientFor(token)` (an LRU cache of per-token clients, used in http mode).
- **`src/paperless/client.ts`** — thin `fetch` wrapper. Auth is `Authorization: Token <token>`. Provides `fetchAllPages`, `download`, `upload`, `getDocumentContent`. Throws on non-2xx with the response body in the message.
- **Timeouts and retries.** `fetch` requests (any method) are aborted after `PAPERLESS_TIMEOUT_MS` (default 60000, `0` disables, values above 2^31-1 fall back to the default), combined with any caller `signal`; the timer covers reading the body. `download` times only GET/HEAD and stops the timer once headers arrive so large bodies can stream; POST downloads (`bulk_download`, which builds the zip before responding) and `upload` are never timed. Only GET/HEAD are retried (`PAPERLESS_MAX_RETRIES`, default 2, capped at 10) on network errors, timeouts, 429/502/503/504, with jittered exponential backoff and `Retry-After` capped at 10s; uploads and other methods never are.
- **API version is pinned.** The client sends `Accept: application/json; version=<apiVersion>`, defaulting to **9** (`PAPERLESS_API_VERSION`; `none` sends no header). Paperless-ngx 3.0 made v10 the server-side default, and v10 paginates `/api/tasks/`, renames its fields, and removes `show_on_dashboard`/`show_in_sidebar` from saved views (they live in UI settings `saved_views.*_views_visible_ids`). Tools that depend on the version call `client.resolveApiVersion()`: the pinned version or, for `none`, the cached `X-Api-Version` header (probing `/api/profile/` if none seen yet; a missing header means 9 and is not cached). That header is the server's highest supported version, which so far always equals its default. `list_tasks` translates filters per version; `create_saved_view`/`update_saved_view` always send `version=9` so the server applies visibility itself.
- **`src/paperless/format.ts`** — shared helpers used by every tool: `buildQS` (array values are comma-joined), `ok`/`err` (MCP content envelopes), and `summarizeDocs` (strips OCR `content` from list/search responses to keep payloads small).
- **`src/tools/*.ts`** — each exports a `register*Tools(server, client)` function. `server.ts` calls them all. Tool groups: `core` (documents, search, organization CRUD, bulk ops), `workflow` (AI-assisted classify/inbox), `helpers` (content extraction, convenience), `users` (users/groups), `automation` (Paperless workflows), `documents` (history, versions, PDF editing, bulk download), `mail` (mail accounts/rules/processed mail), `sharing` (share links, bundles, emailing documents), `system` (config, UI settings, logs, trash, tasks).
- **Prompts and resources** live in `src/tools/prompts.ts` (`registerPrompts(server)`, static instructions that reference tools by name; a test checks every backticked name is a registered tool) and `src/tools/resources.ts` (`registerResources(server, client)`: compact `paperless://<objects>` lists via `fetchAllPages`, plus the `paperless://documents/{id}` template with no list callback). Resources must use the passed `client`, never `adminClient`.
- **Some tools require Paperless-ngx 3.0+** and 404 on 2.x: document versions, `rotate`/`merge`/`edit_pdf`/`remove_password`/`reprocess` (2.x reaches these through `bulk_edit_documents`), `ai_suggestions`, share link bundles, and the `run`/`summary`/`status_counts`/`active` task endpoints. Say so in the tool description when adding more of these.
- **Semantic search is optional and lazily loaded.** `server.ts` dynamically imports `tools/search.ts` only when `config.embeddingsEnabled`. That subsystem (`embeddings.ts` provider abstraction over OpenAI/Ollama, `vectordb.ts` sqlite-vec store at `~/.paperless-mcp/vectors.db`) depends on `better-sqlite3`/`sqlite-vec`, which are **optionalDependencies** — never import them from always-loaded modules.

### Two transports, one server

- **stdio** (default): single-user. All requests use `PAPERLESS_TOKEN`.
- **http** (`src/http.ts`): multi-user. Each request carries the user's own token (`Authorization: Bearer` or `X-Paperless-Token`); a fresh `createServer(clientFor(token))` is built per session so every Paperless call runs as that user. `PAPERLESS_TOKEN` is the admin/indexer token. Security is enforced by `MCP_ALLOWED_ORIGINS` (browser origin allowlist) and `MCP_ALLOWED_HOSTS` (DNS-rebinding protection) — see `originAllowed`/`hostAllowed`.
- **http mode is hardened because disk and network are shared.** `localFileTools` in `tools/annotations.ts` (tools that `readFile`/`writeFile` a caller-supplied path) are not registered over http; add any new such tool to that list (`toolsets.test.ts` checks). `upload_from_url` downloads through `src/download.ts` (node http with a pinned DNS lookup, no redirects, streamed size cap, idle timeout) and blocks private/local addresses in http mode; use it for any other caller-supplied URL rather than global `fetch`. `createHttpHandler` verifies non-OAuth tokens against `/api/profile/` before opening a session, caps body size and session count (`HttpLimits`: LRU eviction, idle expiry swept when a session opens), and never returns raw error text (500s are logged to stderr). The Docker image drops to the `node` user in `docker-entrypoint.sh` after chowning `/data`.
- **OAuth (optional, http only)** (`src/oauth.ts`): enabled only when `MCP_OAUTH_ISSUER` is set (`config.oauthEnabled`), and lazily imported by `startHttpServer`, so the default http path must stay byte-for-byte unchanged (tests in `oauth.test.ts` pin this). It is a hand-rolled OAuth 2.1 facade (metadata, `/register`, `/authorize` with a cookie-bound consent page, `/oauth/callback`, `/token`; no express): the upstream IdP's `id_token` is exchanged at Paperless's allauth headless endpoint (`/api/auth/headless/app/v1/auth/provider/token`) for the user's DRF token, and the MCP client gets an opaque token mapped to it. We don't verify the id_token ourselves (Paperless does); we only check the nonce. State is capped (`OAuthLimits`): a full client store rejects with 503 rather than evicting clients with live grants, and a full pending store evicts the oldest sign-ins (unconsented ones expire after 3 min, approved ones after 10). Sessions bind to the OAuth grant (so they survive a refresh), and `PaperlessClient.onUnauthorized` revokes grants when Paperless returns 401. In OAuth mode `Authorization: Bearer` must be an OAuth token; raw tokens go via `X-Paperless-Token`. State is in memory unless `MCP_OAUTH_STATE_KEY` is set; then `src/oauth-state.ts` persists clients and grants (access/refresh tokens as SHA-256 hashes, Paperless tokens inside the payload) to `<PAPERLESS_MCP_DATA>/oauth-state.json`, AES-256-GCM encrypted with a scrypt-derived key, written atomically (0600). Writes are coalesced (`persist()`), but revocations and refresh rotation call `persist(true)` so a revoked token can't return after a restart (a refresh whose write fails is rolled back with 503; a revocation stays in memory and the write is retried); restored entries are shape-checked and malformed ones dropped; `startHttpServer` flushes on exit/SIGTERM/SIGINT. An unreadable file (wrong key, corrupt) is moved to `.bak-<timestamp>` and the server starts empty. Pending sign-ins and codes are never persisted. Call `persist()` after any new mutation of `clients`/`access`/`refresh`.

In http mode, **admin-gated tools check `client.token === config.adminToken`** (e.g. `sync_embeddings` only registers for the admin session). `semantic_search` over-fetches from the shared index and then filters hits through the requesting user's token so users never see documents they can't access — preserve this pattern when touching search.

## Conventions

- **ESM with Node16 module resolution: all relative imports must end in `.js`** (e.g. `import { ok } from "../paperless/format.js"`), even though the source is `.ts`.
- **Every new tool needs an entry in `src/tools/annotations.ts`** (`readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint`), judged from what the handler actually does. `toolsets.test.ts` fails on unclassified or stale entries, and read-only mode hides tools without `readOnlyHint: true`. A new tool group also needs a `TOOLSETS` name in `config.ts` and an entry in `server.ts`.
- **Tool handler shape:** `server.tool(name, description, zodSchema, async (args) => { try { return ok(await client.fetch(...)); } catch (e) { return err(e); } })`. Match the surrounding try/catch-`ok`/`err` style exactly.
- **Don't add comments, docstrings, or type annotations** unless they already exist in the file you're editing (per global preference).
- **Scope is intentionally read + create + update.** Saved views, users/groups, workflows, custom fields, mail accounts/rules, and share links have no delete tools by design — don't add them. Update tools for organization objects accept `owner` and `set_permissions` (`{ view, change }` → `{ users, groups }`) for sharing. Document lifecycle is the exception: `delete_document`, `delete_document_version`, and `empty_trash` exist because deleting documents is already in scope.
- **Keep the GitHub Pages site in sync.** `site/index.html` (deployed by `.github/workflows/pages.yml`) lists every tool, prompt and resource and the headline features. When adding, renaming or removing tools or user-facing features, update its catalog counts/entries and feature cards in the same change.
- `paperless-openapi.yaml` is the reference schema for what endpoints/fields exist — consult it when adding tools rather than guessing field names. It is the baseline of the API drift check and was last taken from Paperless-ngx 3.5.1; refresh it from the `paperless-openapi` artifact of a drift run (or `spec:update` against an instance on the latest release, since the file only documents the version it was fetched from). `scripts/api-drift.test.mjs` fails if a tool calls an endpoint the file lacks. It is generated at the server's default API version (10), while the client pins 9, so v10-only shapes (paginated tasks, saved views without `show_on_dashboard`) are expected there. Upstream `src/documents/views.py` / `serialisers.py` is the source of truth, and request schemas can be drf-spectacular artifacts rather than reality.

## Tests

Tests live in `src/__tests__/*.test.ts` and mock at two layers. Because `config.ts` reads env at import time and exits if it's missing, tests **`vi.stubEnv("PAPERLESS_URL"/"PAPERLESS_TOKEN")` and then dynamically `await import(...)`** the modules under test — keep that ordering. Tool tests typically pass a fake `{ tool: (name, desc, schema, handler) => ... }` server to the `register*Tools` function to capture handlers, then stub global `fetch` (or override `client.fetch`/`client.download`) to assert the exact request path/method/body.
