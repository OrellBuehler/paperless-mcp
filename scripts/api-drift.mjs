#!/usr/bin/env node
import { readFileSync, readdirSync, writeFileSync, appendFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { parseYaml } from "./yaml.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const METHODS = ["get", "post", "put", "patch", "delete", "head"];
const MAX_DEPTH = 6;
const VERBS = new Map([
  ["get", "GET"],
  ["fetch_all_pages", "GET"],
  ["post", "POST"],
  ["put", "PUT"],
  ["patch", "PATCH"],
  ["delete", "DELETE"],
]);

function sourceFiles(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const p = join(dir, e.name);
    if (e.isDirectory()) return e.name === "tests" ? [] : sourceFiles(p);
    return e.name.endsWith(".rs") ? [p] : [];
  });
}

function unescapeRust(body) {
  return body.replace(/\\(?:x([0-9a-fA-F]{2})|u\{([0-9a-fA-F_]+)\}|(.))/gs, (_, x, u, c) => {
    if (x) return String.fromCharCode(parseInt(x, 16));
    if (u) return String.fromCodePoint(parseInt(u.replace(/_/g, ""), 16));
    return { n: "\n", r: "\r", t: "\t", 0: "\0" }[c] ?? c;
  });
}

function tokenize(text) {
  const tokens = [];
  let i = 0;
  while (i < text.length) {
    const c = text[i];
    if (c === "/" && text[i + 1] === "/") {
      while (i < text.length && text[i] !== "\n") i++;
    } else if (c === "/" && text[i + 1] === "*") {
      let depth = 1;
      i += 2;
      while (i < text.length && depth > 0) {
        if (text[i] === "/" && text[i + 1] === "*") (depth++, (i += 2));
        else if (text[i] === "*" && text[i + 1] === "/") (depth--, (i += 2));
        else i++;
      }
    } else if (c === "r" && /^r#*"/.test(text.slice(i, i + 40)) && !/\w/.test(text[i - 1] ?? "")) {
      const hashes = /^r(#*)"/.exec(text.slice(i, i + 40))[1];
      const open = i + 2 + hashes.length - 1;
      const close = text.indexOf(`"${hashes}`, open);
      if (close < 0) break;
      tokens.push({ type: "str", value: text.slice(open, close), start: i });
      i = close + 1 + hashes.length;
    } else if (c === '"') {
      const start = i;
      i++;
      while (i < text.length && text[i] !== '"') i += text[i] === "\\" ? 2 : 1;
      tokens.push({ type: "str", value: unescapeRust(text.slice(start + 1, i)), start });
      i++;
    } else if (c === "'") {
      const m = /^'(?:\\.[^']*|[^\\'])'/s.exec(text.slice(i, i + 12));
      i += m ? m[0].length : 1;
    } else if (/[A-Za-z_]/.test(c)) {
      const start = i;
      while (i < text.length && /\w/.test(text[i])) i++;
      tokens.push({ type: "ident", value: text.slice(start, i), start });
    } else {
      if ("()[]{},".includes(c)) tokens.push({ type: "punct", value: c, start: i });
      i++;
    }
  }
  return tokens;
}

function literalPath(value) {
  const path = value.replace(/\{[^{}]*\}/g, (match, offset) =>
    offset + match.length === value.length && value[offset - 1] === "/" ? "" : "{}",
  );
  return path.split("?")[0];
}

function callOf(text, tokens, index) {
  const before = text.slice(0, tokens[index].start);
  const m = /\.?(\w+)\s*\(\s*&?\s*(?:format!\s*\(\s*)?$/.exec(before);
  if (!m) return undefined;
  const open = tokens.findIndex(
    (t, k) => k < index && t.type === "punct" && t.value === "(" && t.start >= m.index,
  );
  if (open < 0) return undefined;
  const rest = [];
  let depth = 0;
  let seenComma = false;
  for (let k = open; k < tokens.length; k++) {
    const t = tokens[k];
    if (t.type === "punct") {
      if ("([{".includes(t.value)) depth++;
      else if (")]}".includes(t.value)) depth--;
      if (depth === 0) break;
      if (t.value === "," && depth === 1 && !seenComma) {
        seenComma = true;
        continue;
      }
    }
    if (seenComma) rest.push(t);
  }
  return { name: m[1], rest };
}

function bound(text, tokens, index) {
  const m = /let\s+(?:mut\s+)?(\w+)\s*=\s*(?:format!\s*\(\s*)?$/.exec(
    text.slice(0, tokens[index].start),
  );
  if (!m) return undefined;
  for (let k = index + 1; k < tokens.length; k++) {
    if (tokens[k].type !== "ident" || tokens[k].value !== m[1]) continue;
    const call = callOf(text, tokens, k);
    if (call) return call;
  }
  return undefined;
}

function methodsOf(text, tokens, index) {
  const call = callOf(text, tokens, index) ?? bound(text, tokens, index);
  if (!call) return ["ANY"];
  if (VERBS.has(call.name)) return [VERBS.get(call.name)];
  if (!["fetch", "download", "upload"].includes(call.name)) return ["ANY"];
  const found = call.rest
    .filter((t) => t.type === "str" && METHODS.includes(t.value.toLowerCase()))
    .map((t) => t.value.toUpperCase());
  if (found.length) return [...new Set(found)];
  if (call.name === "upload") return ["POST"];
  const second = call.rest
    .map((t) => t.value)
    .join("")
    .replace(/,$/, "");
  if (second === "" || second === "Initnew()") return ["GET"];
  if (call.rest.length === 1 && call.rest[0].type === "ident") {
    const name = call.rest[0].value;
    const before = text.slice(Math.max(0, tokens[index].start - 1500), tokens[index].start);
    const declared = [...before.matchAll(new RegExp(`let(?: mut)? ${name}\\b[^;]*;`, "g"))].pop();
    const strings = declared
      ? tokenize(declared[0])
          .filter((t) => t.type === "str" && METHODS.includes(t.value.toLowerCase()))
          .map((t) => t.value.toUpperCase())
      : [];
    if (strings.length) return [...new Set(strings)];
  }
  return ["ANY"];
}

export function extractCalls(srcDir = join(ROOT, "src")) {
  const calls = [];
  for (const file of sourceFiles(srcDir)) {
    const text = readFileSync(file, "utf8");
    const tokens = tokenize(text);
    tokens.forEach((token, index) => {
      if (token.type !== "str" || !token.value.startsWith("/api/")) return;
      const line = text.slice(0, token.start).split("\n").length;
      for (const method of methodsOf(text, tokens, index)) {
        calls.push({
          method,
          path: literalPath(token.value),
          where: `${relative(ROOT, file)}:${line}`,
        });
      }
    });
  }
  return calls;
}

export function loadSpec(file) {
  return parseYaml(readFileSync(file, "utf8"));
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
