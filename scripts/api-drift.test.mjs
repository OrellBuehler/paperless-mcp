import { describe, it, expect, afterEach } from "vitest";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { extractCalls, compare, summarize, render, apiVersion, loadSpec } from "./api-drift.mjs";

const dirs = [];

function source(code) {
  const dir = mkdtempSync(join(tmpdir(), "api-drift-"));
  dirs.push(dir);
  mkdirSync(join(dir, "__tests__"));
  writeFileSync(join(dir, "tools.ts"), code);
  writeFileSync(join(dir, "__tests__", "x.test.ts"), 'client.fetch("/api/ignored/");');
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
    expect(
      source(`
        client.fetch("/api/status/");
        client.fetch(\`/api/tags/\${buildQS(params)}\`);
        client.fetch(\`/api/documents/\${id}/notes/\`, { method: "POST", body: "{}" });
        client.fetch(\`/api/documents/\${id}/versions/\${version_id}/\`, { method: "DELETE" });
        client.upload("/api/documents/post_document/", form);
        client.download(\`/api/documents/\${id}/download/\${buildQS({ original })}\`);
        client.fetch("/api/x/", { method: replace ? "PUT" : "PATCH" });
        client.fetch("/api/y/?full_perms=true");
      `),
    ).toEqual([
      "GET /api/status/",
      "GET /api/tags/",
      "POST /api/documents/{}/notes/",
      "DELETE /api/documents/{}/versions/{}/",
      "POST /api/documents/post_document/",
      "GET /api/documents/{}/download/",
      "PUT /api/x/",
      "PATCH /api/x/",
      "GET /api/y/",
    ]);
  });

  it("falls back to any method when it cannot tell", () => {
    expect(
      source(`
        const lists = { tags: "/api/tags/" };
        client.fetch("/api/a/", init);
        client.fetch("/api/b/", { ...init });
      `),
    ).toEqual(["ANY /api/tags/", "ANY /api/a/", "ANY /api/b/"]);
  });

  it("ignores other hosts' paths and test files", () => {
    expect(source("fetch(`${base}/api/embed`); const s = 'api/tags/';")).toEqual([]);
  });
});

describe("compare", () => {
  const calls = [
    { method: "GET", path: "/api/tags/", where: "a.ts:1" },
    { method: "POST", path: "/api/documents/{}/notes/", where: "a.ts:2" },
    { method: "ANY", path: "/api/status/", where: "a.ts:3" },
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
    expect(summarize(report)).toEqual({ breaking: false, drift: false });
    expect(render(report)).toContain("no drift");
  });

  it("flags called endpoints that disappeared as breaking", () => {
    const latest = spec("6.0.0 (9)", {
      "/api/tags/": baseline.paths["/api/tags/"],
      "/api/documents/{pk}/notes/": { get: { responses: {} } },
      "/api/old/": status,
    });
    const report = compare({ calls, baseline, latest });
    expect(report.missing).toEqual([
      { key: "POST /api/documents/{}/notes/", where: ["a.ts:2"] },
      { key: "ANY /api/status/", where: ["a.ts:3"] },
    ]);
    expect(summarize(report).breaking).toBe(true);
  });

  it("matches paths regardless of parameter names", () => {
    const latest = spec("6.0.0 (9)", {
      ...baseline.paths,
      "/api/documents/{id}/notes/": undefined,
      "/api/documents/{pk}/notes/": notes,
    });
    delete latest.paths["/api/documents/{id}/notes/"];
    expect(summarize(compare({ calls, baseline, latest }))).toEqual({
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
    expect(report.versionChange).toEqual({ before: 9, after: 10 });
    expect(report.changed).toEqual([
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
    expect(report.added).toEqual([{ key: "GET /api/new/", used: false }]);
    expect(summarize(report)).toEqual({ breaking: false, drift: true });
    const text = render(report, { label: "dev" });
    expect(text).toContain("New endpoints without a tool");
    expect(text).toContain("params removed: `query name: string`");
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
    expect(report.removed).toEqual(["GET /api/old/"]);
    expect(report.changed[0].sections.response.added).toContain("results[].icon: string");
  });

  it("checks calls against the baseline when no latest spec is given", () => {
    const report = compare({
      calls: [...calls, { method: "GET", path: "/api/nope/", where: "a.ts:9" }],
      baseline,
    });
    expect(report.missing).toEqual([{ key: "GET /api/nope/", where: ["a.ts:9"] }]);
  });
});

describe("committed spec", () => {
  it("has every endpoint the tools call", () => {
    const baseline = loadSpec(new URL("../paperless-openapi.yaml", import.meta.url));
    expect(compare({ calls: extractCalls(), baseline }).missing).toEqual([]);
  });
});

describe("apiVersion", () => {
  it("reads the version in parentheses", () => {
    expect(apiVersion(spec("6.0.0 (9)", {}))).toBe(9);
    expect(apiVersion(spec("6.0.0", {}))).toBeUndefined();
  });
});
