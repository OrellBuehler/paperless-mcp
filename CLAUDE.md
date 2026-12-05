# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

An MCP server that exposes the Paperless-ngx REST API as tools for AI agents, plus optional local-vector semantic search. A Rust crate (ported from TypeScript in 1.10.0) that builds the binary `paperless-mcp`. It is distributed four ways: GitHub Release assets, the npm package `@orellbuehler/paperless-mcp` (prebuilt binaries for five platforms behind a tiny Node launcher, `bin/paperless-mcp.js`), a Docker image on GHCR, and `cargo install --git`. See `README.md` for the full tool catalog and env-var reference.

## Commands

```bash
cargo build --release                        # target/release/paperless-mcp
cargo test                                   # all unit and integration tests
cargo fmt --check                            # cargo fmt to fix
cargo clippy --all-targets -- -D warnings
scripts/check-npm-package.sh                 # needs binaries/linux-x64/paperless-mcp (see below)
node --test scripts/                         # api-drift and yaml parser tests
node scripts/api-drift.mjs                   # tool endpoints vs. paperless-openapi.yaml (--latest <schema> diffs against another schema)
bash scripts/update-openapi.sh               # refetch paperless-openapi.yaml from a live instance (needs PAPERLESS_URL + PAPERLESS_TOKEN)
cargo test --test live                       # smoke test against a throwaway instance (needs PAPERLESS_LIVE_URL + PAPERLESS_LIVE_TOKEN; skips otherwise)
```

Run a single test file or pattern:

```bash
cargo test --test core_tools
cargo test --test core_tools update_correspondent
```

CI (`.github/workflows/ci.yml`) runs fmt, clippy, test, a build of all five targets (`build.yml`, a reusable workflow also used by `publish.yml`) and `scripts/check-npm-package.sh`. The same three gates run locally on every commit via [prek](https://github.com/j178/prek) hooks (`.pre-commit-config.yaml`); run `prek install` once per clone. Run fmt, clippy and test locally before committing.

`.github/workflows/api-drift.yml` (weekly, manual, and on PRs touching its inputs) boots the latest Paperless-ngx image and runs `scripts/api-drift.mjs` against its schema plus `cargo test --test live` against the instance; drift opens an `api-drift` issue. The scripts are dependency-free Node (`scripts/yaml.mjs` is a small YAML reader for the schema). The script finds endpoints by scanning `src/**/*.rs` for string literals starting with `/api/` and reading the method from the `client.get/post/patch/put/delete/fetch/download/upload` call around them (a `let` bound path or `Init` is followed to its use), so keep paths as literals in the call; one passed through other functions is only checked for existence, not method. When a new tool can be exercised on an empty instance, add it to `tests/live.rs`.

## Disk hygiene

`target/` grows to many GB. When work in this repo is finished, run `cargo clean`, and remove any temporary worktrees (`git worktree remove`).

## Architecture

Request flow: `main.rs` reads `Config::from_env()`, builds a `ClientPool` and `Shared`, runs `check_tool_selection` (dry-runs registration, exits when the filters leave no tools), then serves stdio with `rmcp` or hands over to `http::start_http_server`.

- **`src/server.rs`** — `build_registry(ctx)` registers the tool groups listed in `TOOLSETS` (filtered by `PAPERLESS_TOOLSETS`), then prompts and resources; `PaperlessServer` implements the rmcp handler over a `Registry`. `Shared::ctx_for(token)` builds a per-token `Ctx`.
- **`src/registry.rs`** — `Registry::tool(name, description, schema, handler)`, `Ctx`/`Args`, the MCP result items. Gating by `PAPERLESS_READ_ONLY` (only `readOnlyHint: true`) and `PAPERLESS_DISABLED_TOOLS` happens at registration, with annotations from `src/annotations.rs`.
- **`src/schema.rs`** — a schema DSL that mirrors zod 4: emits the JSON Schema `tools/list` serves, validates arguments and reproduces zod's error messages. `tools/list` is byte-for-byte what the TypeScript original served; do not "tidy" descriptions or key order.
- **`src/config.rs`** — parses env; exits with a message when `PAPERLESS_URL`/`PAPERLESS_TOKEN` are missing. `Config::from_lookup` takes a lookup closure so tests never touch the real environment.
- **`src/paperless/client.rs`** — `PaperlessClient` over reqwest (rustls, ring). Auth is `Authorization: Token <token>`. Provides `get/post/patch/put/delete/fetch`, `fetch_all_pages`, `download`, `upload`, `get_document_content`. Errors on non-2xx carry the response body. `ClientPool::client_for(token)` caches per-token clients (http mode).
- **Timeouts and retries.** `fetch` requests (any method) are aborted after `PAPERLESS_TIMEOUT_MS` (default 60000, `0` disables, values above 2^31-1 fall back to the default); the timer covers reading the body. `download` times only GET/HEAD and stops the timer once headers arrive so large bodies can stream; POST downloads (`bulk_download`, which builds the zip before responding) and `upload` are never timed. Only GET/HEAD are retried (`PAPERLESS_MAX_RETRIES`, default 2, capped at 10) on network errors, timeouts, 429/502/503/504, with jittered exponential backoff and `Retry-After` capped at 10s; uploads and other methods never are.
- **API version is pinned.** The client sends `Accept: application/json; version=<apiVersion>`, defaulting to **9** (`PAPERLESS_API_VERSION`; `none` sends no header). Paperless-ngx 3.0 made v10 the server-side default, and v10 paginates `/api/tasks/`, renames its fields, and removes `show_on_dashboard`/`show_in_sidebar` from saved views (they live in UI settings `saved_views.*_views_visible_ids`). Tools that depend on the version call `client.resolve_api_version()`: the pinned version or, for `none`, the cached `X-Api-Version` header (probing `/api/profile/` if none seen yet; a missing header means 9 and is not cached). `list_tasks` translates filters per version; `create_saved_view`/`update_saved_view` always send `version=9` so the server applies visibility itself.
- **`src/paperless/format.rs`** — shared helpers used by every tool: `build_qs` (array values are comma-joined), `ok`/`err` (MCP content envelopes), and `summarize_docs` (strips OCR `content` from list/search responses to keep payloads small).
- **`src/js.rs`, `src/v8json.rs`** — JavaScript-compatible number formatting, `JSON.stringify` key order and V8 `JSON.parse` error texts. Tool output is text, so these keep it identical to the original; use them instead of `serde_json` formatting when producing text a client sees.
- **`src/tools/*.rs`** — each exports `pub fn register(r: &mut Registry)`. Tool groups: `core` (documents, search, organization CRUD, bulk ops), `workflow` (AI-assisted classify/inbox), `helpers` (content extraction, convenience), `users` (users/groups), `automation` (Paperless workflows), `documents` (history, versions, PDF editing, bulk download), `mail` (mail accounts/rules/processed mail), `sharing` (share links, bundles, emailing documents), `system` (config, UI settings, logs, trash, tasks), `search` (semantic search, only with embeddings).
- **Prompts and resources** live in `src/tools/prompts.rs` (static instructions that reference tools by name; a test checks every backticked name is a registered tool) and `src/tools/resources.rs` (compact `paperless://<objects>` lists via `fetch_all_pages`, plus the `paperless://documents/{id}` template with no list callback). Resources must use the requesting `ctx.client`, never the admin one.
- **Some tools require Paperless-ngx 3.0+** and 404 on 2.x: document versions, `rotate`/`merge`/`edit_pdf`/`remove_password`/`reprocess` (2.x reaches these through `bulk_edit_documents`), `ai_suggestions`, share link bundles, and the `run`/`summary`/`status_counts`/`active` task endpoints. Say so in the tool description when adding more of these.
- **PDF pages** (`src/pdf.rs`): `lopdf` copies pages and repairs damaged files, `pdf-inspector` extracts the text `find_document_pages` searches.
- **Semantic search is optional.** Registered only when `EMBEDDINGS_ENABLED` is set. `embeddings.rs` is the provider abstraction over OpenAI/Ollama, `vectordb.rs` the sqlite-vec store at `~/.paperless-mcp/vectors.db` (rusqlite with bundled SQLite; `sqlite-vec` is compiled from C, which is why the musl targets need `.cargo/config.toml`, see Release builds).

### Two transports, one server

- **stdio** (default): single-user. All requests use `PAPERLESS_TOKEN`.
- **http** (`src/http.rs`, axum with rmcp's streamable-http service): multi-user. Each request carries the user's own token (`Authorization: Bearer` or `X-Paperless-Token`); a per-session `Ctx` is built from it so every Paperless call runs as that user. `PAPERLESS_TOKEN` is the admin/indexer token. Security is enforced by `MCP_ALLOWED_ORIGINS` (browser origin allowlist) and `MCP_ALLOWED_HOSTS` (DNS-rebinding protection). A POST carrying a one-element JSON array is unwrapped; larger batches are not supported.
- **http mode is hardened because disk and network are shared.** `LOCAL_FILE_TOOLS` in `src/annotations.rs` (tools that read or write a caller-supplied path) are not registered over http; add any new such tool to that list (`tests/toolsets.rs` checks). `upload_from_url` downloads through `src/download.rs` (pinned DNS resolution, no redirects, streamed size cap, idle timeout) and blocks private/local addresses in http mode; use it for any other caller-supplied URL rather than a plain reqwest client. The HTTP handler verifies non-OAuth tokens against `/api/profile/` before opening a session, caps body size and session count (LRU eviction, idle expiry swept when a session opens), and never returns raw error text (500s are logged to stderr). The Docker image drops to the `node` user in `docker-entrypoint.sh` after chowning `/data`.
- **OAuth (optional, http only)** (`src/oauth.rs`): enabled only when `MCP_OAUTH_ISSUER` is set, so the default http path stays unchanged. It is a hand-rolled OAuth 2.1 facade (metadata, `/register`, `/authorize` with a cookie-bound consent page, `/oauth/callback`, `/token`): the upstream IdP's `id_token` is exchanged at Paperless's allauth headless endpoint (`/api/auth/headless/app/v1/auth/provider/token`) for the user's DRF token, and the MCP client gets an opaque token mapped to it. We don't verify the id_token ourselves (Paperless does); we only check the nonce. State is capped: a full client store rejects with 503 rather than evicting clients with live grants, and a full pending store evicts the oldest sign-ins (unconsented ones expire after 3 min, approved ones after 10). Sessions bind to the OAuth grant (so they survive a refresh), and a 401 from Paperless revokes grants. In OAuth mode `Authorization: Bearer` must be an OAuth token; raw tokens go via `X-Paperless-Token`. State is in memory unless `MCP_OAUTH_STATE_KEY` is set; then `src/oauth_state.rs` persists clients and grants (access/refresh tokens as SHA-256 hashes, Paperless tokens inside the payload) to `<PAPERLESS_MCP_DATA>/oauth-state.json`, AES-256-GCM encrypted with a scrypt-derived key, written atomically (0600). Writes are coalesced, but revocations and refresh rotation write immediately so a revoked token can't return after a restart; an unreadable file is moved to `.bak-<timestamp>` and the server starts empty. Pending sign-ins and codes are never persisted. Persist after any new mutation of the client/grant maps.

In http mode, **admin-gated tools check the session token against the admin token** (e.g. `sync_embeddings` only registers for the admin session). `semantic_search` over-fetches from the shared index and then filters hits through the requesting user's token so users never see documents they can't access; preserve this pattern when touching search.

## Release builds and packaging

- `build.yml` (reusable) builds the five targets: linux x64 and arm64 as static musl (native runners, `musl-tools`, `CC_<target>=musl-gcc`), macOS x64 and arm64, windows x64 (MSVC). The C code (bundled SQLite via `libsqlite3-sys`, `sqlite-vec`, `ring`) compiles with each runner's native C compiler. `sqlite-vec.c` uses glibc-only `u_int8_t` typedefs, so `.cargo/config.toml` defines them for the musl targets via `CFLAGS_<target>`.
- `publish.yml` (on a pushed `v*` tag or manually) rebuilds, lays the binaries out under `binaries/<platform>-<arch>/`, runs `scripts/check-npm-package.sh` and publishes to npm with trusted publishing; for a tag it then creates the GitHub Release as a draft, attaches `paperless-mcp-<platform>[.exe]` and `SHA256SUMS` and publishes it (releases in this repo are immutable, so assets cannot be added after publishing). To release: bump the version, merge, then `git tag vX.Y.Z && git push origin vX.Y.Z`; do not create the release by hand. `docker-publish.yml` pushes the versioned image for the same tag. `Cargo.toml` and `package.json` must carry the same version.
- `Dockerfile` builds the binary in a `rust:alpine` stage and runs it on `alpine` as the unprivileged `node` user (uid 1000) via `docker-entrypoint.sh` (`su-exec`); defaults `MCP_TRANSPORT=http`, `PORT=3001`, `PAPERLESS_MCP_DATA=/data`.

## Conventions

- **Every new tool needs an entry in `src/annotations.rs`** (`readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint`), judged from what the handler actually does. `tests/toolsets.rs` fails on unclassified or stale entries, and read-only mode hides tools without `readOnlyHint: true`. A new tool group also needs a toolset name in `config.rs` and an entry in `TOOLSETS` in `server.rs`.
- **Tool handler shape:** `r.tool(name, description, schema, |ctx, a| async move { Ok(ok(ctx.client.get(...).await?)) })`. Match the surrounding style; errors convert through `?` into the error envelope.
- **Don't add comments or docstrings** unless they already exist in the file you're editing (per global preference).
- **Scope is intentionally read + create + update.** Saved views, users/groups, workflows, custom fields, mail accounts/rules, and share links have no delete tools by design; don't add them. Update tools for organization objects accept `owner` and `set_permissions` (`{ view, change }` -> `{ users, groups }`) for sharing. Document lifecycle is the exception: `delete_document`, `delete_document_version`, and `empty_trash` exist because deleting documents is already in scope.
- **Keep the GitHub Pages site in sync.** `site/index.html` (deployed by `.github/workflows/pages.yml`) lists every tool, prompt and resource, the headline features and the downloads. When adding, renaming or removing tools or user-facing features, update its catalog counts/entries and feature cards in the same change.
- `paperless-openapi.yaml` is the reference schema for what endpoints/fields exist; consult it when adding tools rather than guessing field names. It is the baseline of the API drift check and was last taken from Paperless-ngx 3.5.1; refresh it from the `paperless-openapi` artifact of a drift run (or `scripts/update-openapi.sh` against an instance on the latest release, since the file only documents the version it was fetched from). `scripts/api-drift.test.mjs` fails if a tool calls an endpoint the file lacks. It is generated at the server's default API version (10), while the client pins 9, so v10-only shapes (paginated tasks, saved views without `show_on_dashboard`) are expected there. Upstream `src/documents/views.py` / `serialisers.py` is the source of truth, and request schemas can be drf-spectacular artifacts rather than reality.

## Tests

Integration tests live in `tests/*.rs` and drive the registry against a wiremock server: `tests/common/mod.rs` provides `Env` (mock server, config, registry), with `Env::call(name, args)` returning the tool outcome and `Env::requests()` the recorded upstream requests, so tests assert the exact path, query, headers and body. Config is built from a lookup closure, never from the process environment. Raw-socket tests (`tests/client.rs`, `tests/download.rs`) script TCP servers for timeouts and failures. `tests/live.rs` runs the real binary against a live instance and skips without `PAPERLESS_LIVE_URL`/`PAPERLESS_LIVE_TOKEN`.
