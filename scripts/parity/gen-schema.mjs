#!/usr/bin/env node
// Prints Rust schema DSL for tools of the Node original, so descriptions and input schemas
// are copied byte for byte instead of retyped.
// usage: node scripts/parity/gen-schema.mjs <tool> [<tool>...]   |   --all
import { join } from "node:path";
import { StdioRpc } from "./rpc.mjs";
import { nodeRoot } from "./root.mjs";

export async function loadTools() {
  const rpc = new StdioRpc("node", [join(nodeRoot(), "dist", "index.js")], {
    PATH: process.env.PATH,
    HOME: "/tmp/parity-gen-home",
    PAPERLESS_URL: "http://127.0.0.1:1",
    PAPERLESS_TOKEN: "gen",
    EMBEDDINGS_ENABLED: "true",
  });
  await rpc.initialize();
  const tools = (await rpc.request("tools/list", {})).result.tools;
  await rpc.close();
  return tools;
}

const MAX_SAFE = 9007199254740991;

function str(value) {
  for (let n = 1; ; n++) {
    const hashes = "#".repeat(n);
    if (!value.includes(`"${hashes}`)) return `r${hashes}"${value}"${hashes}`;
  }
}

function num(n) {
  return Number.isInteger(n) ? `${n}.0` : String(n);
}

export function dsl(schema, required, indent) {
  const pad = "    ".repeat(indent);
  let s = schema;
  let nullable = false;
  if (Array.isArray(s.anyOf) && s.anyOf.length === 2 && s.anyOf[1].type === "null") {
    const { anyOf, ...outer } = s;
    s = { ...outer, ...anyOf[0] };
    nullable = true;
  } else if (Array.isArray(s.type)) {
    nullable = true;
    s = { ...s, type: s.type.find((t) => t !== "null") };
  }
  let out;
  if (s.enum) out = `string_enum(&[${s.enum.map((e) => JSON.stringify(e)).join(", ")}])`;
  else if (s.type === "string") {
    out = "string()";
    if (s.minLength !== undefined && s.minLength === s.maxLength) out += `.length(${s.minLength})`;
    else {
      if (s.minLength !== undefined) out += `.min(${s.minLength})`;
      if (s.maxLength !== undefined) out += `.max(${s.maxLength})`;
    }
    if (s.pattern) out += `.regex(${str(s.pattern)}, |_| todo!())`;
  } else if (s.type === "number" || s.type === "integer") {
    const int = s.type === "integer";
    out = int ? "int()" : "number()";
    if (s.minimum !== undefined && !(int && s.minimum === -MAX_SAFE))
      out += `.min(${num(s.minimum)})`;
    if (s.maximum !== undefined && !(int && s.maximum === MAX_SAFE))
      out += `.max(${num(s.maximum)})`;
    if (s.exclusiveMinimum !== undefined) out += `.gt(${num(s.exclusiveMinimum)})`;
    if (s.exclusiveMaximum !== undefined) out += `.lt(${num(s.exclusiveMaximum)})`;
  } else if (s.type === "boolean") out = "boolean()";
  else if (s.type === "array") {
    out = `array(${dsl(s.items, true, indent)})`;
    if (s.minItems !== undefined) out += `.min(${s.minItems}.0)`;
    if (s.maxItems !== undefined) out += `.max(${s.maxItems}.0)`;
  } else if (s.type === "object" && s.properties) {
    const req = new Set(s.required ?? []);
    const fields = Object.entries(s.properties).map(
      ([k, v]) => `${pad}    (${JSON.stringify(k)}, ${dsl(v, req.has(k), indent + 1)}),`,
    );
    out = fields.length ? `object(vec![\n${fields.join("\n")}\n${pad}])` : "object(vec![])";
  } else if (s.type === "object") out = "record()";
  else if (Object.keys(s).filter((k) => k !== "description" && k !== "default").length === 0)
    out = "unknown()";
  else throw new Error(`unsupported schema ${JSON.stringify(s)}`);
  if (nullable) out += ".nullable()";
  if (s.default !== undefined) out += `.default(json!(${JSON.stringify(s.default)}))`;
  else if (!required && out !== "unknown()") out += ".optional()";
  if (s.description !== undefined) out += `.describe(${str(s.description)})`;
  return out;
}

export function toolSource(tool, body = "todo!()") {
  const { $schema, ...schema } = tool.inputSchema;
  return `    r.tool(
        ${JSON.stringify(tool.name)},
        ${str(tool.description ?? "")},
        ${dsl(schema, true, 2)},
        |ctx, ${/\ba\./.test(body) ? "a" : "_a"}| async move { ${body} },
    );
`;
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const list = await loadTools();
  const names = process.argv.slice(2);
  const wanted = names.includes("--all")
    ? list
    : names.map((n) => {
        const tool = list.find((t) => t.name === n);
        if (!tool) throw new Error(`no such tool: ${n}`);
        return tool;
      });
  for (const tool of wanted) console.log(toolSource(tool));
}
