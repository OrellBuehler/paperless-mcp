import { describe, it, afterEach } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { extractCalls, compare, summarize, render, apiVersion, loadSpec } from "./api-drift.mjs";

const dirs = [];

function source(code) {
  const dir = mkdtempSync(join(tmpdir(), "api-drift-"));
  dirs.push(dir);
  mkdirSync(join(dir, "tests"));
  writeFileSync(join(dir, "tools.rs"), code);
  writeFileSync(join(dir, "tests", "x.rs"), 'client.get("/api/ignored/");');
  writeFileSync(join(dir, "old.ts"), 'client.fetch("/api/ignored/");');
  return extractCalls(dir).map((c) => `${c.method} ${c.path}`);
}

function spec(version, paths) {
  return { info: { version }, paths };
}

const tagList = (props, parameters = []) => ({
  get: {
    parameters,
    responses: {
      200: {
        content: {
          "application/json": {
            schema: { type: "object", properties: { results: { type: "array", items: props } } },
          },
        },
      },
    },
  },
});

afterEach(() => {
  for (const dir of dirs.splice(0)) rmSync(dir, { recursive: true, force: true });
});

describe("extractCalls", () => {
  it("reads method and path from client calls", () => {
    assert.deepEqual(
      source(`
        ctx.client.get("/api/status/").await?;
        ctx.client.get(&format!("/api/tags/{}", build_qs(a.map()))).await?;
        ctx.client
            .post(&format!("/api/documents/{}/notes/", a.num_str("id")), &body)
            .await?;
        ctx.client.delete(&format!("/api/documents/{}/versions/{}/", id, version_id)).await?;
        ctx.client.upload("/api/documents/post_document/", form, "POST").await?;
        ctx.client
            .download(
                &format!("/api/documents/{}/download/{qs}", a.num_str("id")),
                Init::new(),
            )
            .await?;
        ctx.client.fetch("/api/x/", Init::new().method(if replace { "PUT" } else { "PATCH" })).await?;
        ctx.client.fetch_all_pages("/api/y/?full_perms=true").await?;
        // client.get("/api/commented/");
      `),
      [
        "GET /api/status/",
        "GET /api/tags/",
        "POST /api/documents/{}/notes/",
        "DELETE /api/documents/{}/versions/{}/",
        "POST /api/documents/post_document/",
        "GET /api/documents/{}/download/",
        "PUT /api/x/",
        "PATCH /api/x/",
        "GET /api/y/",
      ],
    );
  });

  it("follows a path bound to a variable and an init bound to one", () => {
    assert.deepEqual(
      source(`
        let path = format!("/api/documents/{id}/");
        let doc = client.get(&path).await?;
        let init = Init::new().method("POST").json(&body);
        client.fetch("/api/saved_views/", init).await?;
      `),
      ["GET /api/documents/{}/", "POST /api/saved_views/"],
    );
  });

  it("falls back to any method when it cannot tell", () => {
    assert.deepEqual(
      source(`
        const LISTS: &[&str] = &["/api/tags/"];
        client.fetch("/api/a/", init).await?;
        client.fetch("/api/b/", Init::new().method(verb)).await?;
      `),
      ["ANY /api/tags/", "ANY /api/a/", "ANY /api/b/"],
    );
  });

  it("ignores other hosts' paths, raw-string noise and test files", () => {
    assert.deepEqual(
      source(`let u = format!("{}/api/embed", base); let s = "api/tags/"; let r = r#"x"#;`),
      [],
    );
  });
});

describe("compare", () => {
  const calls = [
    { method: "GET", path: "/api/tags/", where: "a.rs:1" },
    { method: "POST", path: "/api/documents/{}/notes/", where: "a.rs:2" },
    { method: "ANY", path: "/api/status/", where: "a.rs:3" },
  ];
  const notes = { post: { responses: {} } };
  const status = { get: { responses: {} } };
  const tag = {
    type: "object",
    properties: { id: { type: "integer" }, color: { type: "string" } },
  };
  const baseline = spec("6.0.0 (9)", {
    "/api/tags/": tagList(tag, [{ in: "query", name: "name", schema: { type: "string" } }]),
    "/api/documents/{id}/notes/": notes,
    "/api/status/": status,
    "/api/old/": status,
  });

  it("reports nothing for identical specs", () => {
    const report = compare({ calls, baseline, latest: baseline });
    assert.deepEqual(summarize(report), { breaking: false, drift: false });
    assert.ok(render(report).includes("no drift"));
  });

  it("flags called endpoints that disappeared as breaking", () => {
    const latest = spec("6.0.0 (9)", {
      "/api/tags/": baseline.paths["/api/tags/"],
      "/api/documents/{pk}/notes/": { get: { responses: {} } },
      "/api/old/": status,
    });
    const report = compare({ calls, baseline, latest });
    assert.deepEqual(report.missing, [
      { key: "POST /api/documents/{}/notes/", where: ["a.rs:2"] },
      { key: "ANY /api/status/", where: ["a.rs:3"] },
    ]);
    assert.equal(summarize(report).breaking, true);
  });

  it("matches paths regardless of parameter names", () => {
    const latest = spec("6.0.0 (9)", {
      ...baseline.paths,
      "/api/documents/{id}/notes/": undefined,
      "/api/documents/{pk}/notes/": notes,
    });
    delete latest.paths["/api/documents/{id}/notes/"];
    assert.deepEqual(summarize(compare({ calls, baseline, latest })), {
      breaking: false,
      drift: false,
    });
  });

  it("diffs parameters and fields of called endpoints only", () => {
    const changed = {
      type: "object",
      properties: { id: { type: "integer" }, shade: { type: "string", enum: ["dark"] } },
    };
    const latest = spec("6.0.0 (10)", {
      "/api/tags/": tagList(changed, [{ in: "query", name: "title", schema: { type: "string" } }]),
      "/api/documents/{id}/notes/": notes,
      "/api/status/": status,
      "/api/new/": status,
      "/api/old/": tagList(changed),
    });
    const report = compare({ calls, baseline, latest });
    assert.deepEqual(report.versionChange, { before: 9, after: 10 });
    assert.deepEqual(report.changed, [
      {
        key: "GET /api/tags/",
        sections: {
          params: { removed: ["query name: string"], added: ["query title: string"] },
          response: {
            removed: ["results[].color: string"],
            added: ['results[].shade = "dark"', "results[].shade: string"],
          },
        },
      },
    ]);
    assert.deepEqual(report.added, [{ key: "GET /api/new/", used: false }]);
    assert.deepEqual(summarize(report), { breaking: false, drift: true });
    const text = render(report, { label: "dev" });
    assert.ok(text.includes("New endpoints without a tool"));
    assert.ok(text.includes("params removed: `query name: string`"));
  });

  it("lists removed endpoints and resolves refs without looping", () => {
    const node = {
      type: "object",
      properties: { name: { type: "string" }, children: { $ref: "#/components/schemas/Node" } },
    };
    const looped = (extra) => ({
      ...spec("6.0.0 (9)", {
        "/api/tags/": tagList({ $ref: "#/components/schemas/Node" }),
        "/api/documents/{id}/notes/": notes,
        "/api/status/": status,
      }),
      components: { schemas: { Node: { ...node, properties: { ...node.properties, ...extra } } } },
    });
    const report = compare({
      calls,
      baseline: { ...looped({}), paths: { ...looped({}).paths, "/api/old/": status } },
      latest: looped({ icon: { type: "string" } }),
    });
    assert.deepEqual(report.removed, ["GET /api/old/"]);
    assert.ok(report.changed[0].sections.response.added.includes("results[].icon: string"));
  });

  it("checks calls against the baseline when no latest spec is given", () => {
    const report = compare({
      calls: [...calls, { method: "GET", path: "/api/nope/", where: "a.rs:9" }],
      baseline,
    });
    assert.deepEqual(report.missing, [{ key: "GET /api/nope/", where: ["a.rs:9"] }]);
  });
});

describe("committed spec", () => {
  it("has every endpoint the tools call", () => {
    const baseline = loadSpec(new URL("../paperless-openapi.yaml", import.meta.url));
    assert.deepEqual(compare({ calls: extractCalls(), baseline }).missing, []);
  });
});

describe("apiVersion", () => {
  it("reads the version in parentheses", () => {
    assert.equal(apiVersion(spec("6.0.0 (9)", {})), 9);
    assert.equal(apiVersion(spec("6.0.0", {})), undefined);
  });
});
