#!/usr/bin/env node
import { appendFileSync, existsSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadSpec, operations } from "./api-drift.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const GAPS = "spec gaps";
const UNCHECKED = "unchecked tools";
const IGNORED = "ignored requests";
const LOCAL = "no api calls";

const args = {};
for (let i = 2; i < process.argv.length; i += 2) args[process.argv[i].replace(/^--/, "")] = process.argv[i + 1];
const logPath = args.log ?? join(ROOT, "target", "api", "requests.log");
const scopePath = args.scope ?? join(ROOT, "api-scope.txt");
const spec = loadSpec(args.spec ?? join(ROOT, "paperless-openapi.yaml"));

const wildcard = (pattern) =>
  new RegExp(`^${pattern.split("*").map((p) => p.replace(/[.+?^${}()|[\]\\]/g, "\\$&")).join(".*")}$`);

function readScope() {
  const rules = [];
  let section = "";
  for (const raw of readFileSync(scopePath, "utf8").split("\n")) {
    const line = raw.split("#")[0].trim();
    if (!line) continue;
    if (line.startsWith("[")) section = line.replace(/[[\]]/g, "");
    else rules.push({ section, line });
  }
  return rules;
}

function deref(node) {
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

const table = new Map();
for (const [key, entry] of operations(spec)) {
  const method = key.split(" ")[0];
  table.set(`${method} ${entry.path}`, entry);
}

function match(method, path) {
  const parts = path.split("/");
  let best;
  for (const [key, entry] of table) {
    if (!key.startsWith(`${method} `)) continue;
    const template = entry.path.split("/");
    if (template.length !== parts.length) continue;
    if (!template.every((t, i) => t === parts[i] || (t.startsWith("{") && parts[i]))) continue;
    const literal = template.filter((t, i) => t === parts[i]).length;
    if (!best || literal > best.literal) best = { literal, key, entry };
  }
  return best;
}

function queryParams(entry) {
  const names = new Set();
  for (const raw of [...entry.shared, ...(entry.op.parameters ?? [])]) {
    const p = deref(raw);
    if (p?.in === "query") names.add(p.name);
  }
  return names;
}

const rules = readScope();
const unchecked = new Set(rules.filter((r) => r.section === UNCHECKED).map((r) => r.line));
const ignored = new Set(rules.filter((r) => r.section === IGNORED).map((r) => r.line));
const local = new Set(rules.filter((r) => r.section === LOCAL).map((r) => r.line));
const tools = new Map();
const used = new Set();
const problems = new Set();

if (!existsSync(logPath)) {
  console.error(`${logPath} does not exist: run the tests with PAPERLESS_ENDPOINT_LOG set (scripts/check-api.sh)`);
  process.exit(2);
}

for (const line of readFileSync(logPath, "utf8").split("\n")) {
  if (!line) continue;
  const [tool, method, path, query] = line.split("\t");
  if (!tools.has(tool)) tools.set(tool, 0);
  if (!method || ignored.has(`${method} ${path}`)) continue;
  tools.set(tool, tools.get(tool) + 1);
  const hit = match(method, path);
  if (hit) used.add(hit.key);
  if (unchecked.has(tool)) continue;
  if (!hit) {
    problems.add(`${tool}: ${method} ${path.replace(/\/\d+(?=\/|$)/g, "/{}")} is not in the spec`);
    continue;
  }
  if (hit.entry.op.deprecated) problems.add(`${tool}: ${hit.key} is deprecated`);
  const allowed = queryParams(hit.entry);
  for (const pair of query ? query.split("&") : []) {
    const name = decodeURIComponent(pair.split("=")[0].replace(/\+/g, " "));
    if (!allowed.has(name)) problems.add(`${tool}: ${hit.key} has no query parameter ${name}`);
  }
}

for (const [tool, calls] of tools) {
  if (calls === 0 && !local.has(tool)) problems.add(`${tool}: no test calls it, so its endpoints are unknown`);
}

const hits = new Map(rules.filter((r) => ![GAPS, UNCHECKED, IGNORED, LOCAL].includes(r.section)).map((r) => [r, 0]));
const matchers = new Map([...hits.keys()].map((r) => [r, wildcard(r.line)]));
const excluded = new Map();
let unaccounted = 0;
for (const key of table.keys()) {
  if (used.has(key)) continue;
  const rule = [...hits.keys()].find((r) => matchers.get(r).test(key));
  if (rule) {
    hits.set(rule, hits.get(rule) + 1);
    excluded.set(rule.section, (excluded.get(rule.section) ?? 0) + 1);
  } else {
    unaccounted++;
    problems.add(`${key} has no tool and is not listed in api-scope.txt`);
  }
}
for (const [rule, count] of hits) {
  if (count === 0) problems.add(`api-scope.txt: [${rule.section}] ${rule.line} matches nothing without a tool`);
}
for (const rule of rules.filter((r) => [UNCHECKED, LOCAL].includes(r.section))) {
  if (!tools.has(rule.line)) problems.add(`api-scope.txt: [${rule.section}] ${rule.line} is not a tool`);
}

const known = new Set(rules.filter((r) => r.section === GAPS).map((r) => r.line));
const failures = [
  ...[...problems].sort().filter((p) => !known.has(p)),
  ...[...known].filter((p) => !problems.has(p)).sort().map((p) => `api-scope.txt: known problem no longer occurs: ${p}`),
];

const text = [
  `## Paperless-ngx API coverage (spec ${spec.info?.version})`,
  "",
  [
    `${table.size} operations: ${used.size} used by ${tools.size} tools`,
    ...[...excluded].sort().map(([section, n]) => `${n} ${section}`),
    `${unaccounted} unaccounted for.`,
  ].join(", "),
  "",
  ...(failures.length ? [`**${failures.length} problems**`, "", ...failures.map((p) => `- ${p}`), ""] : []),
].join("\n");
console.log(text);
if (args.summary) appendFileSync(args.summary, `${text}\n`);
process.exit(failures.length ? 1 : 0);
