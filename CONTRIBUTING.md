# Contributing

Thanks for helping out. Bug fixes, new tools for Paperless-ngx endpoints and documentation improvements are welcome.

## Before you start

- For anything larger than a small fix, open an issue first so we can agree on the approach before you write code.
- Scope is read + create + update. Saved views, users/groups, workflows, custom fields, mail accounts/rules and share links have no delete tools by design; pull requests adding them will be declined.
- New behaviour that changes what an existing tool returns should be opt-in.

## Setup

```bash
npm install
prek install   # optional, needs https://github.com/j178/prek: runs the CI gates on every commit
```

Node 18 or newer is required; CI tests on 20, 22 and 24.

## Checks

CI runs these on every pull request, and all must pass:

```bash
npm run format:check
npm run lint
npm run typecheck
npm test
```

Workflows on a first pull request from a fork wait for a maintainer to approve them, so run the checks locally first.

## Adding or changing tools

- Follow the handler shape of the surrounding tools (`try { return ok(...) } catch (e) { return err(e) }`) and keep `/api/...` paths as literals in the `client.*` call.
- Check `paperless-openapi.yaml` for endpoint and field names instead of guessing.
- Every new tool needs an entry in `src/tools/annotations.ts`. Tools that read or write a caller-supplied local path also go in `localFileTools`.
- Say so in the tool description if it needs Paperless-ngx 3.0+.
- Add tests in `src/__tests__/` that assert the request path, method and body. If the tool works on an empty instance, add it to `src/__tests__/live.test.ts`.
- Update the tool catalog in `README.md` and `site/index.html` when adding, renaming or removing tools or user-facing features.
- Relative imports end in `.js`. Don't add comments or docstrings unless the file already has them.

## Pull requests

- One change per pull request, based on `main`.
- Commit messages are lowercase and imperative ("add feature", "fix bug"). Pull requests are squash-merged, so the title becomes the commit message.
- Describe what changed, why, and how you tested it.

## Security

Please don't open public issues for vulnerabilities. Report them through [GitHub security advisories](https://github.com/OrellBuehler/paperless-mcp/security/advisories/new).
