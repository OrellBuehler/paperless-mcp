#!/usr/bin/env node
import { readFileSync, readdirSync, writeFileSync, appendFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { parse } from "yaml";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const METHODS = ["get", "post", "put", "patch", "delete", "head"];
const MAX_DEPTH = 6;

function sourceFiles(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = join(dir, e.name);
    if (e.isDirectory()) return e.name === "__tests__" ? [] : sourceFiles(p);
    return e.name.endsWith(".ts") ? [p] : [];
  });
}

function literalPath(node) {
  if (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) return node.text;
  if (!ts.isTemplateExpression(node)) return undefined;
  let out = node.head.text;
  for (const span of node.templateSpans) {
    const isQuery =
      ts.isCallExpression(span.expression) && span.expression.expression.getText() === "buildQS";
    out += (isQuery ? "" : "{}") + span.literal.text;
  }
  return out;
}

function methodsOf(node) {
  const call = node.parent;
  if (!ts.isCallExpression(call) || call.arguments[0] !== node) return ["ANY"];
  const callee = ts.isPropertyAccessExpression(call.expression) ? call.expression.name.text : "";
  if (callee === "upload") return ["POST"];
  const init = call.arguments[1];
  if (!init) return ["GET"];
  if (!ts.isObjectLiteralExpression(init)) return ["ANY"];
  const prop = init.properties.find(
    (p) => ts.isPropertyAssignment(p) && p.name.getText() === "method",
  );
  if (!prop) {
    const dynamic = init.properties.some(
      (p) => ts.isSpreadAssignment(p) || ts.isShorthandPropertyAssignment(p),
    );
    return dynamic ? ["ANY"] : ["GET"];
  }
  const found = [];
  const visit = (n) => {
    if (ts.isStringLiteral(n) && METHODS.includes(n.text.toLowerCase()))
      found.push(n.text.toUpperCase());
    ts.forEachChild(n, visit);
  };
  visit(prop.initializer);
  return found.length ? found : ["ANY"];
}

export function extractCalls(srcDir = join(ROOT, "src")) {
  const calls = [];
  for (const file of sourceFiles(srcDir)) {
    const sf = ts.createSourceFile(file, readFileSync(file, "utf8"), ts.ScriptTarget.ES2022, true);
    const visit = (node) => {
      const path = literalPath(node);
      if (path?.startsWith("/api/")) {
        const line = sf.getLineAndCharacterOfPosition(node.getStart()).line + 1;
        for (const method of methodsOf(node)) {
          calls.push({
            method,
            path: path.split("?")[0],
            where: `${relative(ROOT, file)}:${line}`,
          });
        }
        return;
      }
      ts.forEachChild(node, visit);
    };
    visit(sf);
  }
  return calls;
}

export function loadSpec(file) {
  return parse(readFileSync(file, "utf8"), { maxAliasCount: -1 });
}

const normalize = (path) => path.replace(/\{[^}]*\}/g, "{}");

export function operations(spec) {
  const ops = new Map();
  for (const [path, item] of Object.entries(spec.paths ?? {})) {
    for (const method of METHODS) {
      if (!item[method]) continue;
      ops.set(`${method.toUpperCase()} ${normalize(path)}`, {
        path,
        op: item[method],
        shared: item.parameters ?? [],
      });
    }
  }
  return ops;
}

function deref(spec, node) {
  const seen = new Set();
  while (node?.$ref && !seen.has(node.$ref)) {
    seen.add(node.$ref);
    node = node.$ref
      .replace(/^#\//, "")
      .split("/")
      .reduce((o, k) => o?.[k], spec);
  }
  return node;
}

function typeOf(schema) {
  if (!schema) return "any";
  const type = Array.isArray(schema.type) ? schema.type.join("|") : schema.type;
  return [type ?? "any", schema.format].filter(Boolean).join(":");
}

function flatten(spec, schema, mode, prefix, out, stack) {
  const ref = schema?.$ref;
  if (ref) {
    if (stack.includes(ref)) return;
    stack = [...stack, ref];
  }
  const s = deref(spec, schema);
  if (!s || stack.length > MAX_DEPTH + 4 || prefix.split(".").length > MAX_DEPTH) return;
  for (const key of ["allOf", "oneOf", "anyOf"]) {
    for (const sub of s[key] ?? []) flatten(spec, sub, mode, prefix, out, stack);
  }
  for (const value of s.enum ?? []) {
    if (value !== null && value !== "") out.add(`${prefix || "(body)"} = ${JSON.stringify(value)}`);
  }
  if (s.items) flatten(spec, s.items, mode, `${prefix}[]`, out, stack);
  for (const [name, raw] of Object.entries(s.properties ?? {})) {
    const prop = deref(spec, raw) ?? {};
    if (mode === "request" && (raw.readOnly || prop.readOnly)) continue;
    if (mode === "response" && (raw.writeOnly || prop.writeOnly)) continue;
    const here = prefix ? `${prefix}.${name}` : name;
    const merged = [prop, ...(prop.allOf ?? []), ...(prop.oneOf ?? []), ...(prop.anyOf ?? [])]
      .map((p) => deref(spec, p))
      .find((p) => p?.type);
    const required = mode === "request" && s.required?.includes(name) ? " (required)" : "";
    out.add(`${here}: ${typeOf(merged)}${required}`);
    flatten(spec, raw, mode, here, out, stack);
  }
}

function contentSchema(content) {
  if (!content) return undefined;
  return (content["application/json"] ?? Object.values(content)[0])?.schema;
}

export function describe(spec, entry) {
  const params = new Set();
  for (const raw of [...entry.shared, ...(entry.op.parameters ?? [])]) {
    const p = deref(spec, raw);
    if (!p || p.in === "header" || p.in === "cookie") continue;
    params.add(
      `${p.in} ${p.name}: ${typeOf(deref(spec, p.schema))}${p.required ? " (required)" : ""}`,
    );
    for (const value of deref(spec, p.schema)?.enum ?? []) {
      if (value !== null && value !== "")
        params.add(`${p.in} ${p.name} = ${JSON.stringify(value)}`);
    }
  }
  const request = new Set();
  const body = contentSchema(deref(spec, entry.op.requestBody)?.content);
  if (body) flatten(spec, body, "request", "", request, []);
  const response = new Set();
  for (const [status, raw] of Object.entries(entry.op.responses ?? {})) {
    if (!status.startsWith("2")) continue;
    const schema = contentSchema(deref(spec, raw)?.content);
    if (schema) flatten(spec, schema, "response", "", response, []);
  }
  return { params, request, response };
}

const minus = (a, b) => [...a].filter((x) => !b.has(x)).sort();

export function apiVersion(spec) {
  const m = /\((\d+)\)/.exec(String(spec?.info?.version ?? ""));
  return m ? Number(m[1]) : undefined;
}

function resolveUsed(calls, ops) {
  const used = new Map();
  const missing = new Map();
  for (const call of calls) {
    const path = normalize(call.path);
    const keys =
      call.method === "ANY"
        ? METHODS.map((m) => `${m.toUpperCase()} ${path}`).filter((k) => ops.has(k))
        : ops.has(`${call.method} ${path}`)
          ? [`${call.method} ${path}`]
          : [];
    if (keys.length === 0) {
      const key = `${call.method} ${call.path}`;
      missing.set(key, [...(missing.get(key) ?? []), call.where]);
    }
    for (const key of keys) used.set(key, [...(used.get(key) ?? []), call.where]);
  }
  return { used, missing };
}

export function compare({ calls, baseline, latest }) {
  const baseOps = operations(baseline);
  const report = {
    baselineVersion: baseline.info?.version,
    latestVersion: latest?.info?.version,
    missing: [],
    versionChange: undefined,
    changed: [],
    added: [],
    removed: [],
  };
  if (!latest) {
    const { missing } = resolveUsed(calls, baseOps);
    report.missing = [...missing].map(([key, where]) => ({ key, where }));
    return report;
  }
  const latestOps = operations(latest);
  const { used, missing } = resolveUsed(calls, latestOps);
  report.missing = [...missing].map(([key, where]) => ({ key, where }));
  const before = apiVersion(baseline);
  const after = apiVersion(latest);
  if (before !== after) report.versionChange = { before, after };
  for (const [key, entry] of latestOps) {
    const label = `${key.split(" ")[0]} ${entry.path}`;
    const base = baseOps.get(key);
    if (!base) {
      report.added.push({ key: label, used: used.has(key) });
      continue;
    }
    if (!used.has(key)) continue;
    const a = describe(baseline, base);
    const b = describe(latest, entry);
    const sections = {};
    for (const part of ["params", "request", "response"]) {
      const gone = minus(a[part], b[part]);
      const fresh = minus(b[part], a[part]);
      if (gone.length || fresh.length) sections[part] = { removed: gone, added: fresh };
    }
    if (Object.keys(sections).length) report.changed.push({ key: label, sections });
  }
  for (const [key, entry] of baseOps) {
    if (!latestOps.has(key)) report.removed.push(`${key.split(" ")[0]} ${entry.path}`);
  }
  return report;
}

export function summarize(report) {
  const breaking = report.missing.length > 0;
  const drift =
    breaking ||
    Boolean(report.versionChange) ||
    report.changed.length > 0 ||
    report.added.length > 0 ||
    report.removed.length > 0;
  return { breaking, drift };
}

export function render(report, { label = "latest" } = {}) {
  const { breaking, drift } = summarize(report);
  const lines = ["# Paperless-ngx API drift report", ""];
  if (report.latestVersion === undefined) {
    lines.push(
      `Checked tool endpoints against \`paperless-openapi.yaml\` (${report.baselineVersion}).`,
    );
  } else {
    lines.push(
      `Compared Paperless-ngx \`${label}\` (schema ${report.latestVersion}) with the committed \`paperless-openapi.yaml\` (schema ${report.baselineVersion}).`,
    );
  }
  lines.push(
    "",
    breaking ? "**Result: breaking drift**" : drift ? "**Result: drift**" : "**Result: no drift**",
    "",
  );
  if (report.missing.length) {
    lines.push("## Endpoints the MCP calls that the API no longer has", "");
    for (const { key, where } of report.missing) lines.push(`- \`${key}\` (${where.join(", ")})`);
    lines.push("");
  }
  if (report.versionChange) {
    const { before, after } = report.versionChange;
    lines.push(
      "## API version",
      "",
      `The schema's API version went from ${before ?? "unknown"} to ${after ?? "unknown"}. The client pins \`Accept: version=9\` by default; check \`resolveApiVersion()\` callers and the version notes in CLAUDE.md.`,
      "",
    );
  }
  if (report.changed.length) {
    lines.push("## Changes in endpoints the MCP calls", "");
    const groups = new Map();
    for (const { key, sections } of report.changed) {
      const id = JSON.stringify(sections);
      groups.set(id, { keys: [...(groups.get(id)?.keys ?? []), key], sections });
    }
    for (const { keys, sections } of groups.values()) {
      lines.push(`### ${keys.map((k) => `\`${k}\``).join(", ")}`, "");
      for (const [part, { removed, added }] of Object.entries(sections)) {
        for (const x of removed) lines.push(`- ${part} removed: \`${x}\``);
        for (const x of added) lines.push(`- ${part} added: \`${x}\``);
      }
      lines.push("");
    }
  }
  const unused = report.added.filter((a) => !a.used);
  if (unused.length) {
    lines.push("## New endpoints without a tool", "");
    for (const { key } of unused) lines.push(`- \`${key}\``);
    lines.push("");
  }
  const covered = report.added.filter((a) => a.used);
  if (covered.length) {
    lines.push("## Endpoints the MCP calls that the committed spec lacks", "");
    for (const { key } of covered) lines.push(`- \`${key}\``);
    lines.push("");
  }
  if (report.removed.length) {
    lines.push("## Endpoints removed from the API", "");
    for (const key of report.removed) lines.push(`- \`${key}\``);
    lines.push("");
  }
  if (drift && report.latestVersion !== undefined) {
    lines.push(
      "## Resolving",
      "",
      "Adjust the affected tools, then replace `paperless-openapi.yaml` with the schema attached to the workflow run (artifact `paperless-openapi`) so it becomes the new baseline.",
      "",
    );
  }
  return lines.join("\n");
}

function main(argv) {
  const args = {};
  for (let i = 0; i < argv.length; i += 2) args[argv[i].replace(/^--/, "")] = argv[i + 1];
  const baseline = loadSpec(args.baseline ?? join(ROOT, "paperless-openapi.yaml"));
  const latest = args.latest ? loadSpec(args.latest) : undefined;
  const report = compare({ calls: extractCalls(), baseline, latest });
  const { breaking, drift } = summarize(report);
  const markdown = render(report, { label: args.label });
  if (args.report) writeFileSync(args.report, markdown);
  else console.log(markdown);
  if (process.env.GITHUB_OUTPUT) {
    appendFileSync(process.env.GITHUB_OUTPUT, `drift=${drift}\nbreaking=${breaking}\n`);
  }
  console.error(breaking ? "breaking drift" : drift ? "drift" : "no drift");
  process.exitCode = breaking ? 1 : 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv.slice(2));
}
