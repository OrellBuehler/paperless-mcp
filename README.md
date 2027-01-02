# paperless-mcp

[![npm version](https://img.shields.io/npm/v/@orellbuehler/paperless-mcp)](https://www.npmjs.com/package/@orellbuehler/paperless-mcp)
[![npm downloads](https://img.shields.io/npm/dm/@orellbuehler/paperless-mcp)](https://www.npmjs.com/package/@orellbuehler/paperless-mcp)
[![CI](https://github.com/OrellBuehler/paperless-mcp/actions/workflows/ci.yml/badge.svg)](https://github.com/OrellBuehler/paperless-mcp/actions/workflows/ci.yml)
[![license](https://img.shields.io/npm/l/@orellbuehler/paperless-mcp)](LICENSE)

**An MCP server for [Paperless-ngx](https://docs.paperless-ngx.com/).** Search, tag, file and upload your documents by asking Claude, Cursor, VS Code, Codex or any other [Model Context Protocol](https://modelcontextprotocol.io/) client.

It exposes the Paperless-ngx REST API as 135 tools, works with Paperless-ngx 2.x and 3.x, and can optionally search your archive by meaning (embeddings from Ollama or OpenAI, stored locally). Run it with `npx`, as a single native binary, or as a Docker sidecar.

[Website](https://orellbuehler.github.io/paperless-mcp/) · [Quick start](#quick-start) · [Install options](#install) · [Tools](#available-tools) · [Read-only mode](#limiting-tools) · [Docker](#run-as-an-http-sidecar-docker) · [Configuration](#environment-variables)

## Quick start

You need Node 18 or newer and an API token from Paperless-ngx (Settings > Administration, or `POST /api/token/`). For a setup without Node, see [Install](#install).

**Claude Code**

```bash
claude mcp add paperless \
  --env PAPERLESS_URL=https://your-paperless-instance.example.com \
  --env PAPERLESS_TOKEN=your-api-token \
  -- npx -y @orellbuehler/paperless-mcp
```

**Claude Desktop, Cursor and most other clients** (`claude_desktop_config.json`, `~/.cursor/mcp.json`)

```json
{
  "mcpServers": {
    "paperless": {
      "command": "npx",
      "args": ["-y", "@orellbuehler/paperless-mcp"],
      "env": {
        "PAPERLESS_URL": "https://your-paperless-instance.example.com",
        "PAPERLESS_TOKEN": "your-api-token"
      }
    }
  }
}
```

<details>
<summary><strong>VS Code</strong> (<code>.vscode/mcp.json</code>)</summary>

```json
{
  "inputs": [
    {
      "type": "promptString",
      "id": "paperless-token",
      "description": "Paperless-ngx API token",
      "password": true
    }
  ],
  "servers": {
    "paperless": {
      "type": "stdio",
      "command": "npx",
      "args": ["-y", "@orellbuehler/paperless-mcp"],
      "env": {
        "PAPERLESS_URL": "https://your-paperless-instance.example.com",
        "PAPERLESS_TOKEN": "${input:paperless-token}"
      }
    }
  }
}
```

</details>

<details>
<summary><strong>Codex CLI</strong></summary>

```bash
codex mcp add paperless \
  --env PAPERLESS_URL=https://your-paperless-instance.example.com \
  --env PAPERLESS_TOKEN=your-api-token \
  -- npx -y @orellbuehler/paperless-mcp
```

</details>

Restart the client, then ask it something:

> "Find all invoices from my ISP in 2025 and tag them as telecom"
>
> "Upload this PDF, set the correspondent to my landlord, and file it as a contract"
>
> "Which documents in my inbox are missing a correspondent or document type?"
>
> "Give me just the page of my insurance policy that mentions the deductible, as a PDF"
>
> "Find the document about the espresso machine warranty" _(semantic search, no keyword match needed)_

Want to try it without letting it change anything? Add `PAPERLESS_READ_ONLY=true` to the environment and only the tools that read are registered.

## Highlights

- **Full document management** — search, upload, download, update, and bulk-edit documents; manage tags, correspondents, document types, storage paths, custom fields, and saved views
- **Semantic search (optional)** — vector similarity search with OpenAI or Ollama embeddings, stored locally in sqlite-vec; no external vector DB
- **AI-assisted workflows** — auto-classify documents, process your inbox, bulk-tag by content
- **Control over what the agent can do** — a read-only mode, tool groups you can switch off, and annotations on every tool so clients can ask before destructive calls ([Limiting tools](#limiting-tools))
- **Mail, sharing, and trash** — configure mail accounts and rules, create public share links, email documents, and restore from the trash
- **Paperless-ngx 3.0 ready** — document versions, PDF editing, share bundles, and task management, with the REST API version pinned so 2.x and 3.x both behave predictably
- **Single- or multi-user** — stdio transport for personal use, or an HTTP transport where every user authenticates with their own Paperless token and only sees their own documents
- **Docker-ready** — prebuilt image on GHCR, drop-in sidecar for your Paperless-ngx compose stack
- **Small native binary** — written in Rust; run directly it starts in 4 ms and uses about 9 MB of memory, against 377 ms and 99 MB for the last Node.js version ([Why Rust](#why-rust)). Install it with `npx`, `cargo install` or a download

## Install

Get your API token from Paperless-ngx first (Settings > Administration, or `POST /api/token/`). The server is a single native binary; every option below installs the same one.

- **[npx](#npx)** is the convenient option: nothing to install beyond Node 18 or newer.
- **[cargo install](#cargo-install)** is the lean one: the MCP client runs the binary directly, with no Node process next to it. It needs a Rust toolchain and a C compiler.
- A **[prebuilt binary](#prebuilt-binary)** also runs without Node and needs no toolchain.
- **[Docker](#docker)** runs the HTTP transport as a sidecar.

### npx

The package is published as [`@orellbuehler/paperless-mcp`](https://www.npmjs.com/package/@orellbuehler/paperless-mcp) and runs directly with `npx`, no clone or build needed. It needs Node 18 or newer and bundles the prebuilt binaries for Linux (x64, arm64), macOS (x64, arm64) and Windows (x64) behind a small launcher.

The commands and JSON config for each client are under [Quick start](#quick-start).

Use `@latest` (`npx -y @orellbuehler/paperless-mcp@latest`) to pick up new releases, or pin a version (`@orellbuehler/paperless-mcp@1.10.3`) to update only when you choose to.

While the server runs, `npx` also keeps npm and the Node launcher running next to it (see [Why Rust](#why-rust)). For the leanest setup use `cargo install` or a downloaded binary instead.

### cargo install

Needs Rust 1.89 or newer and a C compiler (the bundled SQLite and sqlite-vec are compiled from C). The crate is not on crates.io, so cargo builds it from GitHub:

```bash
cargo install --git https://github.com/OrellBuehler/paperless-mcp
```

This compiles the server and puts `paperless-mcp` in `~/.cargo/bin`. Register it with its absolute path, because an MCP client may not have that directory on its `PATH`. The `--env` flags must come before the `--` separator:

```bash
claude mcp add paperless \
  --env PAPERLESS_URL=https://your-paperless-instance.example.com \
  --env PAPERLESS_TOKEN=your-api-token \
  -- ~/.cargo/bin/paperless-mcp
```

Your shell expands `~` in that command. In a JSON config write the full path (on Windows `C:\Users\you\.cargo\bin\paperless-mcp.exe`) and leave out `args`:

```json
{
  "mcpServers": {
    "paperless": {
      "command": "/home/you/.cargo/bin/paperless-mcp",
      "env": {
        "PAPERLESS_URL": "https://your-paperless-instance.example.com",
        "PAPERLESS_TOKEN": "your-api-token"
      }
    }
  }
}
```

Add `--tag v1.10.3` to install a specific release. To update, run the same command again, with `--force` if cargo reports the package as already installed. A build from git can report version `0.0.0`; the real version is stamped when a release is built.

On musl targets, set `CFLAGS_<target>="-Du_int8_t=uint8_t -Du_int16_t=uint16_t -Du_int64_t=uint64_t"` (for example `CFLAGS_x86_64_unknown_linux_musl`) when building outside a checkout, so sqlite-vec compiles; inside a checkout `.cargo/config.toml` does it.

### Prebuilt binary

Download the file for your system from the [latest GitHub Release](https://github.com/OrellBuehler/paperless-mcp/releases/latest):

| System                         | File                          |
| ------------------------------ | ----------------------------- |
| Linux x64 (static, any distro) | `paperless-mcp-linux-x64`     |
| Linux arm64 (static)           | `paperless-mcp-linux-arm64`   |
| macOS, Intel                   | `paperless-mcp-darwin-x64`    |
| macOS, Apple silicon           | `paperless-mcp-darwin-arm64`  |
| Windows x64                    | `paperless-mcp-win32-x64.exe` |

Check it against `SHA256SUMS` from the same release, and make it executable (not needed on Windows):

```bash
sha256sum --check --ignore-missing SHA256SUMS      # Linux
grep paperless-mcp-darwin-arm64 SHA256SUMS | shasum -a 256 --check   # macOS
chmod +x paperless-mcp-linux-x64
```

On Windows, compare `(Get-FileHash .\paperless-mcp-win32-x64.exe).Hash` with the matching line of `SHA256SUMS`. On macOS a browser download may carry a quarantine flag; remove it with `xattr -d com.apple.quarantine paperless-mcp-darwin-arm64`.

Register the path of the file instead of `npx`, as under [cargo install](#cargo-install) (use the JSON shape from there for other clients). The `--env` flags must come before the `--` separator:

```bash
claude mcp add paperless \
  --env PAPERLESS_URL=https://your-paperless-instance.example.com \
  --env PAPERLESS_TOKEN=your-api-token \
  -- /path/to/paperless-mcp-linux-x64
```

Like the `cargo install` binary, it runs without the Node launcher process that `npx` keeps running next to the server.

### Docker

A prebuilt image runs the HTTP transport as a sidecar next to your Paperless-ngx stack; see [Run as an HTTP sidecar (Docker)](#run-as-an-http-sidecar-docker).

```bash
docker pull ghcr.io/orellbuehler/paperless-mcp:latest
```

### Semantic search

Semantic search is off by default. To enable it, add `"EMBEDDINGS_ENABLED": "true"` (and `"OPENAI_API_KEY"` if using the OpenAI embedding provider), then run `sync_embeddings` once to index your documents. SQLite and sqlite-vec are compiled into the binary, so nothing else needs installing; the core document tools work without it.

## Available Tools

### Core API Tools

| Category            | Tools                                                                                                                                                                                                 |
| ------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Search              | `search_documents`, `search_autocomplete`                                                                                                                                                             |
| Documents           | `list_documents`, `get_document`, `get_documents`, `download_document`, `update_document`, `delete_document`, `upload_document`                                                                       |
| Document details    | `get_document_metadata`, `get_document_suggestions`, `get_document_notes`, `add_document_note`, `delete_document_note`, `get_document_history`, `get_document_thumbnail`                              |
| Bulk operations     | `bulk_edit_documents`, `bulk_set_object_permissions`, `get_next_asn`, `get_selection_data`, `bulk_download_documents`                                                                                 |
| Storage path tools  | `test_storage_path`                                                                                                                                                                                   |
| Correspondents      | `list_correspondents`, `get_correspondent`, `create_correspondent`, `update_correspondent`, `delete_correspondent`                                                                                    |
| Document types      | `list_document_types`, `get_document_type`, `create_document_type`, `update_document_type`, `delete_document_type`                                                                                    |
| Tags                | `list_tags`, `get_tag`, `create_tag`, `update_tag`, `delete_tag`                                                                                                                                      |
| Saved views         | `list_saved_views`, `get_saved_view`, `create_saved_view`, `update_saved_view`                                                                                                                        |
| Storage paths       | `list_storage_paths`, `get_storage_path`, `create_storage_path`, `update_storage_path`, `delete_storage_path`                                                                                         |
| Custom fields       | `list_custom_fields`, `get_custom_field`, `create_custom_field`, `update_custom_field`                                                                                                                |
| Users               | `list_users`, `get_user`, `create_user`, `update_user`                                                                                                                                                |
| Groups              | `list_groups`, `get_group`, `create_group`, `update_group`                                                                                                                                            |
| Paperless workflows | `list_workflows`, `get_workflow`, `create_workflow`, `update_workflow`, `run_workflow`                                                                                                                |
| OCR templates       | `list_ocr_templates`, `get_ocr_template`, `create_ocr_template`, `update_ocr_template`, `get_ocr_page_image`, `test_ocr_zone`, `run_zone_ocr`, `run_zone_ocr_documents`                               |
| Mail accounts       | `list_mail_accounts`, `get_mail_account`, `create_mail_account`, `update_mail_account`, `test_mail_account`, `process_mail_account`                                                                   |
| Mail rules          | `list_mail_rules`, `get_mail_rule`, `create_mail_rule`, `update_mail_rule`, `list_processed_mail`                                                                                                     |
| Sharing             | `list_share_links`, `get_share_link`, `create_share_link`, `get_document_share_links`                                                                                                                 |
| Email               | `email_document`, `email_documents`                                                                                                                                                                   |
| Trash               | `list_trash`, `restore_from_trash`, `empty_trash`                                                                                                                                                     |
| System              | `get_status`, `get_statistics`, `list_tasks`, `acknowledge_tasks`, `get_config`, `update_config`, `get_ui_settings`, `get_profile`, `get_remote_version`, `get_release_notes`, `list_logs`, `get_log` |

> **Note:** `list_documents` and `search_documents` return document metadata only (no OCR text) to keep responses small. Use `get_document` (single) or `get_documents` (batch) to retrieve full content.
>
> For vision-capable models, `get_document_thumbnail` returns a document's first-page preview as an image, and `download_document` returns PNG, JPEG, GIF and WebP documents as image content (pass `original: true`, since images are usually archived as PDF). Images over 5 MB return an error pointing to `get_document_thumbnail`; other image types such as TIFF, BMP and HEIC get the binary summary.
>
> PDFs and other binary files get the binary summary (content type and size) by default. With `as_file: true`, `download_document` returns the file itself as an embedded resource (base64 blob, up to 10 MB), for clients that can handle embedded binary resources, for example by saving them to disk. Larger files return an error pointing to `get_document` and `find_document_pages`.
>
> `list_documents` supports inclusive and exclusive date ranges (`created`/`added` `__date__gt|gte|lt|lte`), multi-value filters (`correspondent__id__in`, `document_type__id__in`, `tags__id__in|all`), and `custom_field_query` (JSON expressions like `["Amount", "gt", 100]`) for filtering by custom field values. `yearly_document_check` compares a year against the previous one per correspondent + document type — useful for spotting missing recurring documents (e.g. when preparing a tax report).
>
> Saved views, users/groups, workflows, and OCR templates support read + create + update only — no delete tools (use the Paperless web UI to delete). User management covers accounts and group membership; it does not set per-document permissions. Notes support add and delete only (no edit), so there is no note-editing tool.
>
> The `update_*` tools for tags, correspondents, document types, storage paths, saved views, and custom fields accept `owner` and `set_permissions` (`{ view, change }` → `{ users, groups }`) to share objects. `bulk_set_object_permissions` sets owner/permissions on many tags, correspondents, document types, or storage paths in one call (saved views and custom fields are not supported by the bulk endpoint — share those individually).

### Extended Tools

| Category        | Tools                                                                                           | Description                                                                                                                                    |
| --------------- | ----------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| Semantic search | `semantic_search`, `sync_embeddings`, `embedding_status`                                        | Vector similarity search using local sqlite-vec database                                                                                       |
| Content         | `get_document_content`                                                                          | Extract OCR'd text content from documents                                                                                                      |
| Workflows       | `auto_classify_document`, `process_inbox`, `bulk_tag_by_content`                                | AI-assisted classification and bulk operations                                                                                                 |
| Helpers         | `get_documents_by_correspondent`, `monthly_summary`, `yearly_document_check`, `upload_from_url` | Convenience tools for common workflows                                                                                                         |
| PDF pages       | `extract_document_pages`, `find_document_pages`                                                 | Extract pages into a new PDF file or find the pages containing a text snippet — processed locally, without modifying the document in Paperless |

### Paperless-ngx 3.0+ Tools

These call endpoints that only exist on Paperless-ngx 3.0 and later. On older servers they return a 404 error; everything else in the table above works on 2.x too.

| Category          | Tools                                                                                                         |
| ----------------- | ------------------------------------------------------------------------------------------------------------- |
| Document versions | `upload_document_version`, `set_document_version_label`, `delete_document_version`, `get_document_root`       |
| Document editing  | `rotate_documents`, `merge_documents`, `edit_pdf_document`, `remove_document_password`, `reprocess_documents` |
| AI                | `get_document_ai_suggestions`                                                                                 |
| Share bundles     | `list_share_link_bundles`, `get_share_link_bundle`, `create_share_link_bundle`, `rebuild_share_link_bundle`   |
| Task management   | `run_task`, `get_task_summary`, `get_task_status_counts`, `get_active_tasks`                                  |

> On Paperless-ngx 2.x, use `bulk_edit_documents` with `method: "rotate" | "merge" | "split"` instead of the dedicated document-editing tools. Both paths still work on 3.x.

### Newer Paperless-ngx releases

Tools and parameters that need a more recent Paperless-ngx than the 3.0 baseline above.

| Paperless-ngx | Added                                                                                                                                                                                                                       |
| ------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 3.1+          | `merge_documents_as_versions`; `icon` on `create_saved_view` / `update_saved_view`; `remote_ocr` on `reprocess_documents`; workflow action types 7 (remote OCR) and 8 (apply AI suggestions)                                |
| 3.2+          | `has_duplicates` filter on `list_documents` (a document's `duplicate_documents` come with `get_document`); `excluded_documents` on `rotate_documents` and `reprocess_documents`; saved view filter rule 50 (has duplicates) |
| 3.3+          | Barcode contents: enable `barcode_store_values` with `update_config`, read `barcodes` from `get_document_metadata`, search `barcodes:<value>` or `barcodes.format:<type>` through the `query` of `list_documents`           |
| 3.4+          | Relative dates such as `today`, `in 30 days` or `1 month ago` in `custom_field_query` on date custom fields                                                                                                                 |
| 3.5+          | `run_workflow` (needs a workflow with a manual trigger, type 5); `format: "markdown"` for `add_document_note`; `trigger_type` and `enabled` filters on `list_workflows`                                                     |
| 3.6+          | Zone OCR: `list_ocr_templates`, `get_ocr_template`, `create_ocr_template`, `update_ocr_template`, `get_ocr_page_image`, `test_ocr_zone`, `run_zone_ocr`, `run_zone_ocr_documents`; `get_release_notes`                      |

Paperless-ngx 3.5 also runs every document bulk operation in the background. `bulk_edit_documents`, `bulk_tag_by_content`, `run_workflow`, `merge_documents_as_versions` and the document-editing tools above then return `{ "result": "OK", "task_id": "…" }` instead of the finished result, and the change only shows up once that task has completed. Pass the `task_id` to `list_tasks` to check on it (bulk tasks have the type `bulk_update`, or `bulk_delete` for deletions).

Paperless-ngx 3.6 adds zone OCR: an OCR template reads fixed regions ("zones") of documents that share a layout into custom fields, the title, the archive serial number or the created date, either automatically on new documents its matching rule selects or on demand. To build one, render a sample page with `get_ocr_page_image` (its pixel size is the template's `source_width` and `source_height`, and zone coordinates are pixels of that image), preview a zone with `test_ocr_zone` (pass that size as `zone_source_width` and `zone_source_height`), save the template with `create_ocr_template` (`matching_algorithm: 0` for a template that only runs on demand), then run it with `run_zone_ocr` or `run_zone_ocr_documents`. Both runs are queued like the bulk operations above and overwrite the fields the zones fill.

## Limiting tools

Every tool carries MCP annotations (`readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint`) so clients can tell reads from writes, ask for confirmation before destructive calls, and flag tools that reach beyond Paperless: `upload_from_url`, `email_document`, `email_documents`, `process_mail_account`, `test_mail_account`, `get_remote_version`, `get_release_notes`, `get_document_ai_suggestions`, `run_task` (its `llm_index` task sends content to the configured LLM), `run_workflow` (a workflow can send emails and webhooks or query an AI service), and the semantic-search tools that call the embedding provider.

All tools are registered by default. To save model context or lock the server down:

- `PAPERLESS_TOOLSETS=core,helpers` registers only those groups. Groups: `core`, `workflow`, `helpers`, `users`, `automation`, `documents`, `mail`, `sharing`, `system`, `search`. An unknown name stops the server at startup. `search` only registers tools when `EMBEDDINGS_ENABLED=true`; selecting it without embeddings logs a warning.
- `PAPERLESS_READ_ONLY=true` registers only tools annotated read-only.
- `PAPERLESS_DISABLED_TOOLS=delete_document,empty_trash` skips individual tools.

The three combine, and apply to both transports. If together they leave no tools at all, the server exits at startup with an error.

## Prompts and resources

Besides tools, the server exposes MCP prompts (reusable task instructions your client can offer as slash commands) and read-only resources (compact lookups agents can load as context).

| Prompt           | Arguments                          | What it does                                                                                          |
| ---------------- | ---------------------------------- | ----------------------------------------------------------------------------------------------------- |
| `triage_inbox`   | —                                  | Proposes a correspondent, document type and tags for inbox documents; applies only after you confirm  |
| `tax_prep`       | `year`                             | Uses `yearly_document_check` to spot missing recurring documents and gathers the year's tax documents |
| `monthly_review` | `month` (`YYYY-MM`, default: last) | Overview of a month, unclassified documents and action items                                          |
| `find_document`  | `description`                      | Search strategy combining filters, full-text search and `semantic_search` when enabled                |
| `cleanup_tags`   | —                                  | Finds unused or near-duplicate tags and proposes merges; never deletes without confirmation           |

| Resource                     | Contents                                                                                  |
| ---------------------------- | ----------------------------------------------------------------------------------------- |
| `paperless://tags`           | id, name, color, inbox flag, parent, document count                                       |
| `paperless://correspondents` | id, name, document count, last correspondence                                             |
| `paperless://document-types` | id, name, document count                                                                  |
| `paperless://storage-paths`  | id, name, path template, document count                                                   |
| `paperless://custom-fields`  | id, name, data type, extra data (e.g. select options), count                              |
| `paperless://saved-views`    | id, name, filter rules, sort order                                                        |
| `paperless://documents/{id}` | Template: one document's full metadata plus its OCR content (capped at 20,000 characters) |

Resources are fetched across all pages on every read and run with the requesting user's token, so in HTTP mode each user only sees their own objects.

## API Versioning

Paperless-ngx negotiates its REST API version through the `Accept` header. This server pins **API v9** by default, which both 2.x and 3.x servers accept.

Paperless-ngx 3.0 made v10 the server-side default. Every tool works under both versions; the ones affected by v10 adapt as follows:

- **Tasks.** v10 paginates `/api/tasks/` and renames `task_name`/`type` to `task_type`/`trigger_source` (status values also become lowercase). `list_tasks` passes the response through in the negotiated shape, takes v10 filter names (`task_type`, `trigger_source`, `status`, `acknowledged`, `task_id`) and translates them to the v9 query params when needed; `page`/`page_size` only apply under v10.
- **Saved views.** v10 drops `show_on_dashboard`/`show_in_sidebar` from saved views; visibility lives in each user's UI settings (`settings.saved_views.dashboard_views_visible_ids` and `sidebar_views_visible_ids`). `create_saved_view` and `update_saved_view` always send their request as v9, which 3.x still serves: its compatibility layer updates those UI settings server-side in the same request and returns both flags. `get_saved_view`/`list_saved_views` use the configured version, so under v10 they omit the flags; use `get_ui_settings` to see visibility.

Set `PAPERLESS_API_VERSION=10` to opt into v10, or `PAPERLESS_API_VERSION=none` to send no header and let the server pick. With `none`, tools that depend on the version use the `X-Api-Version` response header, cached per client (one `GET /api/profile/` probes it if no request has been made yet). Paperless sets that header to the newest version it supports, not the one it served; in every release so far that is also its default (9 on 2.x, 10 on 3.x), so it identifies what a header-less request gets. If the header is missing (e.g. stripped by a proxy), v9 is assumed for that call and nothing is cached.

## Environment Variables

| Variable                       | Required        | Description                                                                                                                                                       |
| ------------------------------ | --------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `PAPERLESS_URL`                | Yes             | Base URL of your Paperless-ngx instance                                                                                                                           |
| `PAPERLESS_TOKEN`              | Yes             | API token. In `stdio` mode this is the user's token; in `http` mode it is the admin/indexer token (builds the shared embedding index and gates `sync_embeddings`) |
| `PAPERLESS_API_VERSION`        | No              | Paperless REST API version to request (default: `9`). Set to `10` for Paperless-ngx 3.0+ v10 semantics, or `none` to send no version header                       |
| `PAPERLESS_TIMEOUT_MS`         | No              | Per-request timeout in milliseconds (default: `60000`; `0` disables). GET downloads are timed until headers arrive; uploads and bulk downloads are not timed      |
| `PAPERLESS_MAX_RETRIES`        | No              | Retries for GET/HEAD requests on network errors, timeouts, 429, 502, 503 and 504, with exponential backoff and `Retry-After` support (default: `2`, max `10`)     |
| `MCP_TRANSPORT`                | No              | `stdio` (default) or `http`                                                                                                                                       |
| `PORT`                         | No              | Port for the HTTP server (default: `3001`, http mode only)                                                                                                        |
| `EMBEDDINGS_ENABLED`           | No              | Set to `true` to enable semantic search tools (default: off)                                                                                                      |
| `PAPERLESS_TOOLSETS`           | No              | Comma-separated tool groups to register (default: all). See [Limiting tools](#limiting-tools)                                                                     |
| `PAPERLESS_READ_ONLY`          | No              | Set to `true` to register only read-only tools (default: off)                                                                                                     |
| `PAPERLESS_DISABLED_TOOLS`     | No              | Comma-separated tool names to skip                                                                                                                                |
| `MCP_ALLOWED_ORIGINS`          | No              | Comma-separated `Origin` allowlist for browser clients (http mode). Empty (default) blocks all cross-origin browser requests; use `*` to allow any                |
| `MCP_ALLOWED_HOSTS`            | No              | Comma-separated `Host` allowlist for DNS-rebinding protection (http mode). Empty (default) disables host validation; the server warns about that at startup       |
| `MCP_OAUTH_ISSUER`             | No              | OIDC issuer URL of your identity provider. Setting it enables [OAuth mode](#oauth-optional) (http mode only)                                                      |
| `MCP_OAUTH_CLIENT_ID`          | With OAuth      | Client ID of the OIDC client Paperless uses                                                                                                                       |
| `MCP_OAUTH_CLIENT_SECRET`      | No              | Client secret of that client (omit for public clients)                                                                                                            |
| `MCP_OAUTH_PAPERLESS_PROVIDER` | With OAuth      | `provider_id` of the OIDC app in `PAPERLESS_SOCIALACCOUNT_PROVIDERS`                                                                                              |
| `MCP_PUBLIC_URL`               | With OAuth      | Externally reachable origin of this server, e.g. `https://mcp.example.com`                                                                                        |
| `MCP_OAUTH_SCOPES`             | No              | Scopes requested from the identity provider (default: `openid email profile`)                                                                                     |
| `MCP_OAUTH_TOKEN_AUTH_METHOD`  | No              | `client_secret_post` or `client_secret_basic` for the IdP token request (default: picked from discovery, like Paperless)                                          |
| `MCP_OAUTH_ACCESS_TOKEN_TTL`   | No              | Lifetime of issued access tokens in seconds (default: `3600`)                                                                                                     |
| `MCP_OAUTH_REFRESH_TOKEN_TTL`  | No              | Maximum lifetime of a sign-in in seconds, counted from authorization; refreshing does not extend it (default: `2592000`, 30 days)                                 |
| `MCP_OAUTH_STATE_KEY`          | No              | Secret (at least 16 characters) that encrypts OAuth state on disk so registrations and sign-ins survive restarts. Unset: in memory only                           |
| `EMBEDDING_PROVIDER`           | No              | `openai` or `ollama` (default: `openai`)                                                                                                                          |
| `OPENAI_API_KEY`               | If using OpenAI | Required for OpenAI embeddings                                                                                                                                    |
| `OLLAMA_URL`                   | If using Ollama | Ollama server URL (default: `http://localhost:11434`)                                                                                                             |
| `EMBEDDING_MODEL`              | No              | Model name (defaults per provider)                                                                                                                                |
| `EMBEDDING_DIMENSIONS`         | No              | Vector dimensions (defaults per provider)                                                                                                                         |
| `EMBEDDING_TIMEOUT_MS`         | No              | Timeout for each request to the embedding provider in milliseconds (default: `60000`; `0` disables)                                                               |
| `PAPERLESS_MCP_DATA`           | No              | Directory for the vector DB and OAuth state (default: `~/.paperless-mcp`)                                                                                         |

## Transports

The server supports two transports, selected by `MCP_TRANSPORT`.

### stdio (default)

Single-user. The MCP client launches the server as a subprocess and it uses
`PAPERLESS_TOKEN` for all requests. This is the configuration shown above.

### HTTP (multi-user)

Run the server as a shared HTTP service (e.g. a sidecar next to your Paperless-ngx
deployment) so other users on your network can connect:

```bash
MCP_TRANSPORT=http PORT=3001 \
  PAPERLESS_URL=https://paperless.example.com \
  PAPERLESS_TOKEN=<admin-token> \
  paperless-mcp
```

Clients connect to `http://<host>:3001/mcp` and authenticate with **their own**
Paperless API token via an `Authorization: Bearer <token>` header (or
`X-Paperless-Token`). Every Paperless call is made with that token, so each user
only sees the documents their account permits. The token must be sent on every
request; a session only accepts the token it was initialized with. A new
session is only opened once Paperless has accepted the token.

Because the server's disk and network are shared by every user, HTTP mode is
restricted compared to stdio:

- The tools that read or write local files (`upload_document`,
  `upload_document_version`, `bulk_download_documents`, `extract_document_pages`)
  are not registered. Use `upload_from_url` to add documents.
- `upload_from_url` refuses URLs that point at private, loopback or link-local
  addresses, so it cannot be used to reach services on the server's network.
- Request bodies are limited to 4 MB. At most 1000 sessions are kept; idle ones
  expire after 24 hours and the least recently used is dropped when the limit is
  reached (clients re-initialize transparently).

`PAPERLESS_TOKEN` is the admin/indexer token: it builds the shared semantic-search
index, and the `sync_embeddings` tool is only available to a session using the
admin token. `semantic_search` results are filtered through the requesting user's
token, so users never see documents they cannot access.

Non-browser MCP clients (which don't send an `Origin` header) work out of the box.
Browser-based clients are blocked unless you list their origin in
`MCP_ALLOWED_ORIGINS`. If the server is reachable on a public hostname, set
`MCP_ALLOWED_HOSTS` to the expected host(s) for DNS-rebinding protection.

#### OAuth (optional)

MCP clients that only support OAuth sign-in (and users who'd rather not copy API
tokens around) can sign in through the same OpenID Connect provider Paperless
already uses for SSO. OAuth is **off** unless `MCP_OAUTH_ISSUER` is set, and it
only applies to the HTTP transport.

When enabled, paperless-mcp acts as the OAuth 2.1 authorization server for MCP
clients (per the MCP authorization spec):

1. It serves `/.well-known/oauth-protected-resource[/mcp]` and
   `/.well-known/oauth-authorization-server`, plus `/register` (dynamic client
   registration), `/authorize` and `/token`. PKCE (`S256`) is required. A request
   to `/mcp` without a valid token gets `401` with
   `WWW-Authenticate: Bearer resource_metadata="…"`.
2. `/authorize` shows a consent page naming the client and where access will be
   handed to. Invalid requests get an error page, never a redirect. After
   **Continue** (a form POST tied to a per-sign-in cookie), the user is redirected to your identity
   provider using Paperless's OIDC client.
3. On `/oauth/callback` the server exchanges the code for an ID token and passes
   it to Paperless's headless login endpoint
   (`/api/auth/headless/app/v1/auth/provider/token`). Paperless verifies the
   token and returns that user's normal API token.
4. The MCP client receives an opaque access token (plus a rotating refresh
   token) that maps to that Paperless token, so every tool call runs as the
   signed-in user.

```bash
MCP_TRANSPORT=http \
  PAPERLESS_URL=https://paperless.example.com \
  PAPERLESS_TOKEN=<admin-token> \
  MCP_PUBLIC_URL=https://mcp.example.com \
  MCP_OAUTH_ISSUER=https://auth.example.com/application/o/paperless/ \
  MCP_OAUTH_CLIENT_ID=<paperless-oidc-client-id> \
  MCP_OAUTH_CLIENT_SECRET=<paperless-oidc-client-secret> \
  MCP_OAUTH_PAPERLESS_PROVIDER=authentik \
  paperless-mcp
```

Setup:

- **Identity provider:** reuse the OIDC client Paperless already has and add
  `{MCP_PUBLIC_URL}/oauth/callback` as an extra redirect URI. Paperless checks
  that the ID token's audience is its own client, so a separate client won't work.
- **Paperless:** OIDC social login must be configured in
  `PAPERLESS_SOCIALACCOUNT_PROVIDERS`. `MCP_OAUTH_PAPERLESS_PROVIDER` is that
  app's `provider_id`, and `MCP_OAUTH_ISSUER` must be the same issuer as its
  `server_url`. A user must have signed in to Paperless via SSO once (so the
  account is linked), unless `PAPERLESS_SOCIALACCOUNT_ALLOW_SIGNUPS` is on.
- **MFA:** if a user has two-factor auth in Paperless, the sign-in stops at the
  MFA step and fails. Set `PAPERLESS_SOCIAL_ACCOUNT_MFA_TRUSTED_AMR` so Paperless
  trusts the provider's MFA.
- **Group sync:** with `PAPERLESS_SOCIAL_ACCOUNT_SYNC_GROUPS` on, every sign-in
  re-syncs the user's groups from the ID token. Make `MCP_OAUTH_SCOPES` match
  the scopes Paperless requests (e.g. `openid email profile groups`) and make
  sure the groups claim is in the ID token. Otherwise the user's groups can be
  removed.

Notes:

- `Authorization: Bearer` must carry an OAuth-issued token in this mode. Raw
  Paperless API tokens still work through `X-Paperless-Token` (e.g. for service
  accounts). This way an expired OAuth token gets a proper `401` challenge
  instead of being passed to Paperless.
- Without `MCP_OAUTH_STATE_KEY`, client registrations and tokens live in memory
  (the server says so at startup): after a restart, clients have to register
  and authorize again. Set it to a long random secret (e.g.
  `openssl rand -base64 32`) to keep them in
  `$PAPERLESS_MCP_DATA/oauth-state.json` (default `~/.paperless-mcp`). The file
  is encrypted with AES-256-GCM using a key derived from the secret with scrypt,
  and written atomically with mode `0600`. Access and refresh tokens are stored
  only as SHA-256 hashes; users' Paperless tokens appear only inside the
  encrypted payload. Sign-ins in progress and authorization codes are not saved.
  Writes are batched (at most one per second) and flushed on `SIGTERM`/`SIGINT`;
  revocations and refresh-token rotation are written immediately (if that write
  fails, a refresh is rolled back and answered with `503`, and a revocation still
  applies in memory while the save is retried). If the file
  can't be decrypted (wrong key or corrupt), the server logs a warning, moves it
  to `oauth-state.json.bak-<timestamp>` and starts empty, so changing the key
  signs everyone out. To recover from a mistyped key, rename the backup back
  and restart with the right key.
- A sign-in lasts at most `MCP_OAUTH_REFRESH_TOKEN_TTL` (30 days by default),
  counted from when the user authorized. Refreshing rotates tokens but doesn't
  extend that limit; after it the user signs in again.
- `/register` and `/authorize` need no authentication, so their in-memory state
  is capped: 1000 registered clients and 10000 sign-ins in progress. Request
  bodies are limited to 8 KB; a client may register at most 10 redirect URIs
  (2000 characters each) and a `client_name` of up to 200 characters. When the
  client store is full, new registrations get `503`; clients that still have
  active tokens or an approved sign-in are never evicted. When the sign-in store
  is full, the oldest sign-ins are evicted (whether or not they were approved). Unapproved sign-ins expire after 3 minutes, and approved ones after 10
  (while the user is at the identity provider). Each grant keeps a single
  access token and a single refresh token. If the server is reachable from the
  internet, rate-limit `/register`, `/authorize` and `/oauth/consent` per client IP at your
  reverse proxy (e.g. 10–30 requests per minute).
- If the same authorization code is used twice, the tokens already issued from
  it are revoked.
- If Paperless rejects a user's token (e.g. they regenerated it), all grants for
  that token are revoked and the client is asked to authorize again.
- `MCP_PUBLIC_URL` must be the externally reachable origin of this server
  (scheme + host, no path). The server refuses to start if it has a path, and
  warns if it isn't `https` (except for `localhost`/`127.0.0.1`). Origin and host
  checks apply to the OAuth endpoints as well. The one exception: the consent
  form may post from `MCP_PUBLIC_URL`'s own origin.

## Run as an HTTP sidecar (Docker)

A prebuilt image is published to the GitHub Container Registry on every release
and every push to `main`:

```
ghcr.io/orellbuehler/paperless-mcp:latest   # tracks main
ghcr.io/orellbuehler/paperless-mcp:1         # latest 1.x release
ghcr.io/orellbuehler/paperless-mcp:1.0.0     # exact version
```

Pull it directly:

```bash
docker pull ghcr.io/orellbuehler/paperless-mcp:latest
```

Add the server as a service next to your existing Paperless-ngx compose stack:

```yaml
paperless-mcp:
  image: ghcr.io/orellbuehler/paperless-mcp:latest
  restart: unless-stopped
  depends_on:
    - webserver
  ports:
    - 3001:3001
  volumes:
    - /mnt/ssd/paperless_ngx/mcp:/data
  environment:
    MCP_TRANSPORT: http
    PORT: 3001
    PAPERLESS_URL: http://webserver:8000
    PAPERLESS_TOKEN: <admin-token>
    PAPERLESS_MCP_DATA: /data
    EMBEDDINGS_ENABLED: "true"
    EMBEDDING_PROVIDER: openai
    OPENAI_API_KEY: <key>
```

The container starts as root only to take ownership of `/data`, then runs the
server as the unprivileged `node` user (uid 1000). Starting it with `user:` set
to another non-root uid also works, as long as that uid can write to `/data`.

The image already defaults to `MCP_TRANSPORT=http`, `PORT=3001`, and
`PAPERLESS_MCP_DATA=/data`, so the only variables you must set are
`PAPERLESS_URL` and `PAPERLESS_TOKEN` (plus `OPENAI_API_KEY` when semantic
search is enabled). Mount a volume at `/data` to persist the embedding index
(and, with `MCP_OAUTH_STATE_KEY`, OAuth sign-ins) across restarts.

LAN clients connect to `http://<host>:3001/mcp` with their own Paperless API
token. Run `sync_embeddings` once with the admin token to build the shared
semantic index.

To build the image yourself instead of pulling it, a multi-stage `Dockerfile` that compiles the binary is included:

```bash
docker build -t paperless-mcp .
```

## Why Rust

Over stdio, every MCP client session starts its own copy of the server, so what one copy costs adds up. Version 1.10.0 replaced the TypeScript implementation with a native Rust binary to cut that cost: no Node.js runtime to start and keep in memory, less overhead per process, and one file to install. Tool names, schemas and outputs did not change (see [Upgrading from the TypeScript releases](#upgrading-from-the-typescript-releases)).

|                                          | Node.js, 1.9.0  | Rust, 1.10.3       |
| ---------------------------------------- | --------------- | ------------------ |
| Start until `initialize` is answered     | 377 ms          | 4 ms               |
| Resident memory (RSS) after `tools/list` | 99 MB           | 9 MB               |
| Size on disk                             | 72 MB installed | 9.6 MB, one binary |

Median of 5 runs on one machine (Ryzen 7 5800X3D, Linux x64, Node 22.17). Both versions were started directly, without `npx`, and the Rust figures are for the code of 1.10.3. They describe the server process, not how long a tool call takes, which depends on Paperless-ngx. The binary includes SQLite and sqlite-vec for semantic search.

The savings apply when the MCP client runs the binary itself, as with [`cargo install`](#cargo-install) or a [downloaded file](#prebuilt-binary). [`npx`](#npx) is the convenient way in (no Rust toolchain, nothing to install beyond Node 18 or newer, and `@latest` picks up new releases), but npm and a small Node launcher keep running next to the server for the whole session, on top of the figures above. That overhead was measured only with homeassistant-mcp 1.2.0, which ships the same launcher script (package already cached): about 175 MB resident in total and 1 to 2 s to start. It was not measured for paperless-mcp.

## Upgrading from the TypeScript releases

Version 1.10 is a Rust rewrite (see [Why Rust](#why-rust) for what it saves). Tool names, descriptions, input schemas, annotations, outputs, environment variables and the Docker image contract are unchanged. What you may notice:

- **PDF text comes from a different extractor.** `find_document_pages` and the other tools that read PDF text locally now use a different library, so words in multi-column layouts are separated differently and text that lies outside the page box is included.
- **Damaged PDFs are recovered more often.** Page extraction and editing now repair more broken files than before instead of failing.
- **Batched JSON-RPC requests over HTTP are not supported.** A POST to `/mcp` carrying a JSON array of several requests is rejected; send one request per POST. The stdio transport was never affected.
- **Node is only needed for `npx`.** Running the binary, the Docker image or a `cargo install` build needs no Node installation.
- `tools/list` entries no longer carry the `execution` field the TypeScript SDK added to every tool.

## Development

Bug reports, ideas and pull requests are welcome; [CONTRIBUTING.md](CONTRIBUTING.md) explains how. If paperless-mcp is useful to you, a star on GitHub helps other Paperless-ngx users find it.

For local development, clone the repo and build with Cargo (Rust 1.89 or newer and a C compiler):

```bash
cargo build --release   # target/release/paperless-mcp
cargo test
```

To run your local build instead of the release, use `"command": "/path/to/paperless-mcp/target/release/paperless-mcp"` in your MCP config.

Optionally enable the git pre-commit hooks, which run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`, the same gates as CI, before each commit. They use [prek](https://github.com/j178/prek) (a fast, dependency-free pre-commit runner); install it, then activate the hooks once per clone:

```bash
prek install
```

### Updating a source install

Rebuild and restart:

```bash
git pull
cargo build --release
```

Then restart your MCP client so it re-spawns the server with the new build. Verify with `claude mcp list` (should show `paperless ✓ connected`) or run `/mcp` inside a session.

To change connection settings (URL, token, embedding provider), edit the `env` block in your config, or re-register the server:

```bash
claude mcp remove paperless
claude mcp add paperless --scope user \
  --env PAPERLESS_URL=http://localhost:8000 \
  --env PAPERLESS_TOKEN=your-api-token \
  -- /path/to/paperless-mcp/target/release/paperless-mcp
```

### Regenerating the API spec

`paperless-openapi.yaml` is the Paperless-ngx OpenAPI schema used as a reference when building tools; `paperless-openapi.version` names the release it belongs to, and CI checks the two agree. To move to a release (boots it with Docker, then check the tools against it):

```bash
scripts/update-openapi.sh 3.6.3
scripts/check-api.sh
```

Or pull a copy straight from a running instance (no Docker needed, does not change the pinned version):

```bash
PAPERLESS_URL=https://your-paperless-instance.example.com \
PAPERLESS_TOKEN=your-api-token \
bash scripts/update-openapi.sh
```

This fetches `GET /api/schema/` and overwrites `paperless-openapi.yaml`. Run it whenever you upgrade Paperless-ngx.

### API drift check

`.github/workflows/api-drift.yml` runs weekly (and on demand, with an image tag of your choice). It starts the latest Paperless-ngx image, downloads its schema and:

- fails if a tool calls an endpoint that no longer exists (`scripts/api-drift.mjs` reads the endpoints from the `*.rs` files in `src/`),
- reports changed parameters and fields of the endpoints in use, new endpoints without a tool, and a changed API version, compared with the committed `paperless-openapi.yaml`,
- runs the live smoke test (`tests/live.rs`) against the instance, once with the pinned API version and once with the server default.

Any drift, or a Paperless-ngx release newer than `paperless-openapi.version`, opens or updates the one issue labelled `api-drift`, which closes itself once a run is clean. To accept a new release as the baseline, run `scripts/update-openapi.sh <version>` as above. Every push also runs the contract check (`scripts/check-api.sh`), which compares the requests the tools make in the tests with the pinned spec and `api-scope.txt`.

Run the same checks locally:

```bash
node scripts/api-drift.mjs                                 # tool endpoints vs. the committed spec
node scripts/api-drift.mjs --latest path/to/schema.yaml    # full comparison with another schema
PAPERLESS_LIVE_URL=http://localhost:8000 PAPERLESS_LIVE_TOKEN=... cargo test --test live
```

The live test creates and deletes objects, so point it at a throwaway instance.

### Releasing

Run Actions > Publish > Run workflow with the version (or `gh workflow run publish.yml -f version=X.Y.Z`).
It builds, publishes to npm, pushes the Docker image, creates the tag and GitHub release, and smoke-tests the published
package; `dry_run` stops before publishing. The version committed in `Cargo.toml`, `Cargo.lock` and `package.json`
is a `0.0.0` placeholder, stamped at build time by `scripts/set-version.sh`.

## License

[MIT](LICENSE)
