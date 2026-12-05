import { spawn, execFileSync } from "node:child_process";
import { createServer } from "node:net";
import { mkdtempSync, rmSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { StdioRpc, HttpRpc } from "./rpc.mjs";
import { nodeRoot, repoRoot } from "./root.mjs";

export const MODULES = [
  ["core", 47],
  ["workflow", 3],
  ["helpers", 6],
  ["users", 8],
  ["automation", 5],
  ["documents", 18],
  ["mail", 11],
  ["sharing", 10],
  ["system", 15],
  ["search", 3],
];

export function moduleTools(nodeTools) {
  const out = {};
  let at = 0;
  for (const [name, count] of MODULES) {
    out[name] = nodeTools.slice(at, at + count).map((t) => t.name);
    at += count;
  }
  return out;
}

export function rustBinary() {
  return process.env.PARITY_RUST_BIN ?? join(repoRoot, "target", "debug", "paperless-mcp");
}

export function buildRust() {
  if (process.env.PARITY_RUST_BIN || process.argv.includes("--no-build")) return;
  execFileSync("cargo", ["build", "--quiet"], { cwd: repoRoot, stdio: "inherit" });
}

export async function freePort() {
  return new Promise((resolve) => {
    const server = createServer();
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

export function sortKeysDeep(value) {
  if (Array.isArray(value)) return value.map(sortKeysDeep);
  if (value && typeof value === "object")
    return Object.fromEntries(
      Object.keys(value)
        .sort()
        .map((k) => [k, sortKeysDeep(value[k])]),
    );
  return value;
}

export function text(value) {
  return JSON.stringify(value, null, 2) ?? "undefined";
}

export function diff(a, b) {
  const x = text(a).split("\n");
  const y = text(b).split("\n");
  for (let i = 0; i < Math.max(x.length, y.length); i++) {
    if (x[i] !== y[i]) {
      const from = Math.max(0, i - 2);
      const show = (lines) => lines.slice(from, i + 3).join("\n");
      return `first difference at line ${i + 1}\n--- node\n${clip(show(x))}\n--- rust\n${clip(show(y))}`;
    }
  }
  return "";
}

function clip(s) {
  return s.length > 1500 ? `${s.slice(0, 1500)}...` : s;
}

export function same(a, b) {
  return JSON.stringify(a) === JSON.stringify(b);
}

const HOMES = [];
export function cleanupHomes() {
  for (const dir of HOMES) rmSync(dir, { recursive: true, force: true });
}

export class Process {
  constructor(impl, env, transport, token) {
    this.impl = impl;
    this.env = env;
    this.transport = transport;
    this.token = token;
  }

  command() {
    return this.impl === "node"
      ? ["node", [join(nodeRoot(), "dist", "index.js")]]
      : [rustBinary(), []];
  }

  async start() {
    const home = mkdtempSync(join(tmpdir(), `parity-${this.impl}-`));
    HOMES.push(home);
    this.home = home;
    const env = {
      PATH: process.env.PATH,
      HOME: home,
      PAPERLESS_MCP_DATA: join(home, "data"),
      PAPERLESS_TOKEN: "admin",
      PAPERLESS_MAX_RETRIES: "0",
      ...this.env,
    };
    const [cmd, args] = this.command();
    if (this.transport === "stdio") {
      this.rpc = new StdioRpc(cmd, args, env);
      this.exited = this.rpc.exited;
      this.stderr = () => this.rpc.stderr;
      this.init = await Promise.race([
        this.rpc.initialize(),
        this.rpc.exited.then((code) => ({ exited: code })),
      ]);
      if (this.init.exited !== undefined)
        throw new Error(`${this.impl} exited early: ${this.rpc.stderr}`);
      return this;
    }
    const port = await freePort();
    this.port = port;
    this.child = spawn(cmd, args, {
      env: { ...env, MCP_TRANSPORT: "http", PORT: String(port) },
      stdio: ["ignore", "pipe", "pipe"],
    });
    let stderr = "";
    this.child.stderr.on("data", (c) => (stderr += c));
    this.stderr = () => stderr;
    this.exited = new Promise((resolve) => this.child.on("exit", resolve));
    const deadline = Date.now() + 15000;
    while (!/listening on/.test(stderr)) {
      if (Date.now() > deadline || this.child.exitCode !== null)
        throw new Error(`${this.impl} http server failed to start: ${stderr}`);
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
    this.base = `http://127.0.0.1:${port}`;
    this.rpc = new HttpRpc(this.base, { token: this.token });
    this.init = await this.rpc.initialize();
    return this;
  }

  async stop() {
    if (this.transport === "stdio") await this.rpc.close();
    else {
      await this.rpc.close();
      this.child.kill("SIGTERM");
      await Promise.race([this.exited, new Promise((r) => setTimeout(r, 3000))]);
      this.child.kill("SIGKILL");
    }
  }
}

export async function startPair(env, transport, token) {
  const node = await new Process("node", env, transport, token).start();
  const rust = await new Process("rust", env, transport, token).start();
  return { node, rust };
}

export async function stopPair(pair) {
  await Promise.allSettled([pair.node.stop(), pair.rust.stop()]);
}

export async function listAll(rpc) {
  const out = {};
  for (const m of ["tools/list", "prompts/list", "resources/list", "resources/templates/list"]) {
    const res = await rpc.request(m, {});
    out[m] = res.result ?? res;
  }
  return out;
}

export function stripExecution(tool) {
  const { execution, ...rest } = tool;
  return rest;
}

export function normalizeResult(value, mockUrl) {
  const raw = JSON.stringify(value);
  if (raw === undefined) return value;
  return JSON.parse(
    raw.split(mockUrl).join("<mock>").split(mockUrl.replace("http://", "")).join("<mock-host>"),
  );
}

export function homeExists(p) {
  return existsSync(p.home);
}
