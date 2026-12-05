import { writeFileSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

export const J = (json, extra = {}) => ({ json, ...extra });
export const page = (results, extra = {}) =>
  J({ count: results.length, next: null, previous: null, results, ...extra });
export const MALFORMED_LISTS = [
  ["results missing", J({ count: 1 })],
  ["results null", J({ results: null })],
  ["null reply", J(null)],
  ["string results", J({ results: "ab😀", next: null })],
  ["number results", J({ results: 5 })],
  ["object results", J({ results: { a: 1 } })],
  ["boolean results", J({ results: true })],
  ["array reply", J([])],
  ["string reply", J("x")],
  ["number reply", J(5)],
];
export const NOT_FOUND = {
  status: 404,
  statusText: "Not Found",
  json: { detail: "No Document matches the given query." },
};

export const tool = (name, args, routes, extra = {}) => ({
  name: extra.label ? `${name}: ${extra.label}` : name,
  tool: name,
  ...(args === undefined ? {} : { args }),
  routes,
  ...extra,
});

export const prompt = (name, args, extra = {}) => ({
  name: `prompt ${name}${extra.label ? `: ${extra.label}` : ""}`,
  prompt: name,
  ...(args === undefined ? {} : { args }),
  ...extra,
});

export const resource = (uri, routes, extra = {}) => ({
  name: `resource ${uri}${extra.label ? `: ${extra.label}` : ""}`,
  resource: uri,
  routes,
  ...extra,
});

let scratch;
export function tempFile(name, contents) {
  scratch ??= mkdtempSync(join(tmpdir(), "parity-files-"));
  const path = join(scratch, name);
  writeFileSync(path, contents);
  return path;
}

export const doc = (id, extra = {}) => ({
  id,
  title: `Document ${id}`,
  content: `OCR text of document ${id}`,
  correspondent: null,
  document_type: null,
  tags: [],
  created: "2025-03-14",
  added: "2025-03-15T08:00:00Z",
  archive_serial_number: null,
  ...extra,
});

export function wrongValue(schema) {
  const type = Array.isArray(schema.type) ? schema.type[0] : schema.type;
  if (schema.enum) return "not-in-enum";
  if (schema.anyOf) return [1];
  switch (type) {
    case "string":
      return 42;
    case "number":
    case "integer":
      return "text";
    case "boolean":
      return "yes";
    case "array":
      return "not-an-array";
    case "object":
      return "not-an-object";
    default:
      return undefined;
  }
}

// One validation case per property (wrong type), plus one with no arguments, plus nested item errors.
export function validationCases(tools) {
  const cases = [];
  for (const t of tools) {
    cases.push(
      tool(t.name, {}, [], { label: "validation: empty arguments", transports: ["stdio"] }),
    );
    cases.push(
      tool(t.name, undefined, [], {
        label: "validation: omitted arguments",
        transports: ["stdio"],
      }),
    );
    cases.push(
      tool(t.name, { unexpected_key: 1 }, [], {
        label: "validation: unknown key",
        transports: ["stdio"],
      }),
    );
    for (const [key, schema] of Object.entries(t.inputSchema.properties ?? {})) {
      const bad = wrongValue(schema);
      if (bad === undefined) continue;
      cases.push(
        tool(t.name, { [key]: bad }, [], {
          label: `validation: ${key} wrong type`,
          transports: ["stdio"],
        }),
      );
      if (schema.type === "array" && schema.items) {
        const itemBad = wrongValue(schema.items);
        if (itemBad !== undefined)
          cases.push(
            tool(t.name, { [key]: [itemBad] }, [], {
              label: `validation: ${key} item wrong type`,
              transports: ["stdio"],
            }),
          );
      }
    }
  }
  return cases;
}
