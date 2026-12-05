#!/usr/bin/env node
// Differential parity harness: the Node original against the Rust port, both talking to one
// mock Paperless. Usage: node scripts/parity.mjs [module ...] [--transport stdio|http]
//   [--only <text>] [--no-build] [--strict] [-v]
// Modules: core workflow helpers users automation documents mail sharing system search
//          prompts resources server http oauth config
// Env: PARITY_NODE_ROOT (checkout with dist/ and node_modules), PARITY_RUST_BIN.
import { pathToFileURL } from "node:url";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { existsSync } from "node:fs";
import { validationCases } from "./parity/cases.mjs";
import { Mock } from "./parity/mock.mjs";
import {
  MODULES,
  buildRust,
  cleanupHomes,
  diff,
  moduleTools,
  normalizeResult,
  same,
  sortKeysDeep,
  startPair,
  stopPair,
  stripExecution,
} from "./parity/lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const argv = process.argv.slice(2);
const flag = (name) => argv.includes(name);
const option = (name) => {
  const i = argv.indexOf(name);
  return i >= 0 ? argv[i + 1] : undefined;
};
const valueFlags = new Set(["--transport", "--only"]);
const requested = argv.filter((a, i) => !a.startsWith("-") && !valueFlags.has(argv[i - 1]));
const ALL = [
  ...MODULES.map(([n]) => n),
  "prompts",
  "resources",
  "server",
  "http",
  "oauth",
  "config",
];
const selected = requested.length ? requested : ALL;
for (const m of selected)
  if (!ALL.includes(m)) {
    console.error(`unknown module ${m}; known: ${ALL.join(" ")}`);
    process.exit(2);
  }
const transports = option("--transport") ? [option("--transport")] : ["stdio", "http"];
const only = option("--only");
const verbose = flag("-v");

buildRust();
const mock = await new Mock().start();
const DEFAULT_ROUTES = [["GET /api/profile/", { json: { id: 1, username: "parity" } }]];

const results = [];
function record(module, label, status, detail = "") {
  results.push({ module, label, status, detail });
  const mark = { pass: ".", fail: "F", missing: "M", skip: "s", known: "k" }[status];
  if (verbose || status === "fail") {
    console.log(`${status.toUpperCase().padEnd(7)} ${module}: ${label}`);
    if (detail && status === "fail") console.log(detail.replace(/^/gm, "        "));
  } else process.stdout.write(mark);
}

const pairs = new Map();
let freshCounter = 0;
async function getPair(env = {}, transport = "stdio", token = "admin", fresh = false) {
  const key = JSON.stringify([env, transport, token, fresh ? ++freshCounter : 0]);
  if (!pairs.has(key)) {
    const resolved = Object.fromEntries(
      Object.entries(env).map(([k, v]) => [k, String(v).replaceAll("${MOCK}", mock.url)]),
    );
    mock.reset(DEFAULT_ROUTES);
    const pair = await startPair({ PAPERLESS_URL: mock.url, ...resolved }, transport, token);
    pair.lists = {};
    for (const impl of ["node", "rust"]) {
      const res = await pair[impl].rpc.request("tools/list", {});
      pair.lists[impl] = (res.result?.tools ?? []).map((t) => t.name);
    }
    pairs.set(key, pair);
  }
  return pairs.get(key);
}

function scrub(value, home) {
  const raw = JSON.stringify(value);
  if (raw === undefined) return value;
  return JSON.parse(raw.split(home).join("<home>").split(mock.url).join("<mock>"));
}

async function perform(rpc, step) {
  let res;
  if (step.tool !== undefined) {
    const params = { name: step.tool };
    if ("args" in step) params.arguments = step.args;
    res = await rpc.request("tools/call", params);
  } else if (step.prompt !== undefined) {
    const params = { name: step.prompt };
    if ("args" in step) params.arguments = step.args;
    res = await rpc.request("prompts/get", params);
  } else if (step.resource !== undefined) {
    res = await rpc.request("resources/read", { uri: step.resource });
  } else res = await rpc.request(step.method, step.params);
  if (res.httpStatus !== undefined) return { httpStatus: res.httpStatus, raw: res.raw };
  return res.error ? { error: res.error } : { result: res.result };
}

async function runCase(module, c, transport) {
  const label = `${c.name ?? c.tool ?? c.prompt ?? c.resource}${transports.length > 1 ? ` [${transport}]` : ""}`;
  if (only && !label.includes(only)) return;
  if (c.transports && !c.transports.includes(transport)) return;
  let pair;
  try {
    pair = await getPair(c.env, transport, c.token, c.fresh);
  } catch (e) {
    return record(module, label, "fail", `could not start servers: ${e.message}`);
  }
  const steps = c.steps ?? [c];
  const names = steps.map((s) => s.tool).filter(Boolean);
  const absentRust = names.filter(
    (n) => pair.lists.node.includes(n) && !pair.lists.rust.includes(n),
  );
  if (absentRust.length)
    return record(module, label, "missing", `tool not ported: ${absentRust.join(", ")}`);
  const notInNode = names.filter((n) => !pair.lists.node.includes(n));
  if (notInNode.length) {
    const rustHas = notInNode.filter((n) => pair.lists.rust.includes(n));
    if (rustHas.length)
      return record(module, label, "fail", `registered in rust only: ${rustHas.join(", ")}`);
    return record(module, label, "skip", "tool not registered in this mode");
  }
  const out = {};
  for (const impl of ["node", "rust"]) {
    const routes = Array.isArray(c.routes) ? c.routes : Object.entries(c.routes ?? {});
    mock.reset([...routes, ...DEFAULT_ROUTES]);
    const seen = [];
    for (const step of steps) {
      try {
        seen.push(await perform(pair[impl].rpc, step));
      } catch (e) {
        seen.push({ thrown: String(e) });
      }
    }
    if (c.unordered) await new Promise((resolve) => setTimeout(resolve, 150));
    const strict = steps.some((st) => st.method === "tools/list");
    const shaped = c.steps ? seen : seen[0];
    out[impl] = {
      result: scrub(strict ? shaped : sortKeysDeep(shaped), pair[impl].home),
      log: scrub(mock.takeLog({ unordered: c.unordered }), pair[impl].home),
    };
  }
  if (flag("--dump")) console.log(`\n== ${label}\n${JSON.stringify(out.node).slice(0, 700)}`);
  const problems = [];
  if (!same(out.node.result, out.rust.result))
    problems.push(`result differs\n${diff(out.node.result, out.rust.result)}`);
  if (!same(out.node.log, out.rust.log))
    problems.push(`upstream requests differ\n${diff(out.node.log, out.rust.log)}`);
  if (c.check) {
    const verdict = c.check(out.node.result, out.node.log);
    if (verdict) problems.push(`case does not exercise what it claims (node): ${verdict}`);
  }
  if (c.fresh) {
    for (const [key, p] of pairs) if (p === pair) pairs.delete(key);
    await stopPair(pair);
  }
  if (problems.length && c.known)
    record(module, label, "known", `${c.known}\n${problems.join("\n")}`);
  else if (problems.length) record(module, label, "fail", problems.join("\n"));
  else record(module, label, "pass");
}

const harness = {
  mock,
  transports,
  getPair,
  perform,
  record,
  same,
  diff,
  normalize: (v) => normalizeResult(v, mock.url),
  stripExecution,
  DEFAULT_ROUTES,
  verbose,
  only,
};

for (const module of selected) {
  const file = join(here, "parity", `${module}.mjs`);
  if (!existsSync(file)) {
    record(
      module,
      "(no parity cases yet)",
      "missing",
      `scripts/parity/${module}.mjs does not exist`,
    );
    continue;
  }
  const mod = await import(pathToFileURL(file));
  for (const c of mod.cases ?? [])
    for (const transport of transports) await runCase(module, c, transport);
  if (MODULES.some(([n]) => n === module) && !flag("--no-validation")) {
    const pair = await getPair({}, "stdio");
    const list = await pair.node.rpc.request("tools/list", {});
    const owned = new Set(moduleTools(list.result.tools)[module]);
    const mine = list.result.tools.filter((t) => owned.has(t.name));
    for (const c of validationCases(mine)) await runCase(module, c, "stdio");
  }
  if (mod.suite) await mod.suite(harness, module);
  if (mod.tools !== undefined && mod.cases !== undefined) {
    const pair = await getPair({}, "stdio");
    const node = await pair.node.rpc.request("tools/list", {});
    const owned = moduleTools(node.result.tools)[module] ?? [];
    const rust = new Set(pair.lists.rust);
    const absent = owned.filter((n) => !rust.has(n));
    if (absent.length)
      record(
        module,
        `tools/list: ${absent.length} of ${owned.length} tools not ported`,
        "missing",
        absent.join(", "),
      );
  }
}

for (const pair of pairs.values()) await stopPair(pair);
await mock.stop();
cleanupHomes();

const count = (s) => results.filter((r) => r.status === s).length;
console.log(
  `\n\nparity: ${count("pass")} passed, ${count("fail")} failed, ${count("missing")} missing, ${count("skip")} skipped, ${count("known")} known differences`,
);
const byModule = {};
for (const r of results)
  (byModule[r.module] ??= { pass: 0, fail: 0, missing: 0, skip: 0 })[r.status]++;
for (const [m, c] of Object.entries(byModule))
  console.log(
    `  ${m.padEnd(10)} pass ${c.pass}  fail ${c.fail}  missing ${c.missing}  skip ${c.skip}`,
  );
const missing = results.filter((r) => r.status === "missing");
if (missing.length && !verbose) console.log("  (run with -v to list missing items)");
process.exit(count("fail") > 0 || (flag("--strict") && missing.length) ? 1 : 0);
