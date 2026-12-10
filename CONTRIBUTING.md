# Contributing

Thanks for helping out. Bug fixes, new tools for Paperless-ngx endpoints and documentation improvements are welcome.

## Before you start

- For anything larger than a small fix, open an issue first so we can agree on the approach before you write code.
- Scope is read + create + update. Saved views, users/groups, workflows, custom fields, mail accounts/rules and share links have no delete tools by design; pull requests adding them will be declined.
- New behaviour that changes what an existing tool returns should be opt-in.

## Setup

```bash
cargo build --release
cargo test
```

You need a recent stable Rust toolchain (1.89 or newer) and a C compiler; SQLite and sqlite-vec are compiled from C. Node 18 or newer is only needed for the API drift scripts and the npm package check. The README's [Development](README.md#development) section covers running a local build in an MCP client, the optional [prek](https://github.com/j178/prek) pre-commit hooks (`prek install`), and the API spec and drift tooling.

## Checks

CI runs these on every pull request, and all must pass:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
node --test scripts/*.test.mjs
```

CI also builds the binaries for all five platforms and the Docker image, and pull requests that touch tool endpoints run the API drift check against the latest Paperless-ngx image. Workflows on a first pull request from a fork wait for a maintainer to approve them, so run the checks locally first.

## Adding or changing tools

- Follow the handler shape of the surrounding tools (`r.tool(name, description, schema, |ctx, a| async move { Ok(ok(...)) })`) and keep `/api/...` paths as literals in the `ctx.client.*` call.
- Check `paperless-openapi.yaml` for endpoint and field names instead of guessing.
- Every new tool needs an entry in `src/annotations.rs`, judged from what the handler actually does; `tests/toolsets.rs` fails without one. Tools that read or write a caller-supplied local path also go in `LOCAL_FILE_TOOLS`, which keeps them out of HTTP mode.
- Fetch caller-supplied URLs through `src/download.rs`, never a plain HTTP client.
- Say so in the tool description if it needs Paperless-ngx 3.0+.
- Add tests in `tests/` (wiremock based) that assert the request path, method and body. If the tool works on an empty instance, add it to `tests/live.rs`.
- Update the tool lists in `README.md` and the catalog and counts in `site/index.html` when adding, renaming or removing tools, prompts, resources or user-facing features.
- Don't add comments or docstrings unless the file already has them. Tool descriptions and input schemas are part of the public contract; change them deliberately.

## Pull requests

- One change per pull request, based on `main`.
- Commit messages are lowercase and imperative ("add feature", "fix bug"). Pull requests are squash-merged, so the title becomes the commit message.
- Describe what changed, why, and how you tested it.

## Security

Please don't open public issues for vulnerabilities. Report them through [GitHub security advisories](https://github.com/OrellBuehler/paperless-mcp/security/advisories/new).
