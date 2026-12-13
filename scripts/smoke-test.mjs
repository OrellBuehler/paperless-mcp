import { spawn, spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { resolve } from "node:path";

const serverEnv = { PAPERLESS_URL: "http://127.0.0.1:1", PAPERLESS_TOKEN: "fixture" };
const timeoutMs = 180_000;

const [spec, expected] = process.argv.slice(2);
if (!spec || !expected) {
  console.error("usage: smoke-test.mjs <package-spec> <expected-version>");
  process.exit(2);
}

const win = process.platform === "win32";
const target = existsSync(spec) ? `file:${resolve(spec).replaceAll("\\", "/")}` : spec;
const child = spawn(win ? "npx.cmd" : "npx", ["-y", win ? `"${target}"` : target], {
  stdio: ["pipe", "pipe", "pipe"],
  env: { ...process.env, ...serverEnv },
  shell: win,
  detached: !win,
});

let stderr = "";
child.stderr.on("data", (chunk) => (stderr += chunk));
child.stdin.on("error", () => {});

function finish(code, message) {
  (code === 0 ? console.log : console.error)(message);
  if (code !== 0 && stderr) console.error(`server stderr:\n${stderr}`);
  child.stdin.destroy();
  try {
    if (win) spawnSync("taskkill", ["/pid", String(child.pid), "/t", "/f"]);
    else process.kill(-child.pid, "SIGKILL");
  } catch {}
  process.exit(code);
}

const timer = setTimeout(() => finish(1, `timed out after ${timeoutMs / 1000}s`), timeoutMs);
timer.unref();

child.on("error", (error) => finish(1, `failed to start: ${error.message}`));
child.on("exit", (code, signal) => finish(1, `server exited early (code ${code}, signal ${signal})`));

const send = (message) => child.stdin.write(JSON.stringify({ jsonrpc: "2.0", ...message }) + "\n");

function handle(message) {
  if (message.id === 1) {
    const info = message.result?.serverInfo;
    if (!info || info.version !== expected) {
      finish(1, `expected version ${expected}, got ${JSON.stringify(info)}`);
    }
    console.log(`initialize ok: ${info.name} ${info.version}`);
    send({ method: "notifications/initialized" });
    send({ id: 2, method: "tools/list" });
  } else if (message.id === 2) {
    const tools = message.result?.tools;
    if (!Array.isArray(tools) || tools.length === 0) {
      finish(1, `tools/list returned no tools: ${JSON.stringify(message)}`);
    }
    finish(0, `tools/list ok: ${tools.length} tools`);
  }
}

let buffer = "";
child.stdout.on("data", (chunk) => {
  buffer += chunk;
  let newline;
  while ((newline = buffer.indexOf("\n")) >= 0) {
    const line = buffer.slice(0, newline).trim();
    buffer = buffer.slice(newline + 1);
    if (!line) continue;
    try {
      handle(JSON.parse(line));
    } catch (error) {
      finish(1, `bad server output: ${line}`);
    }
  }
});

send({
  id: 1,
  method: "initialize",
  params: {
    protocolVersion: "2025-06-18",
    capabilities: {},
    clientInfo: { name: "smoke-test", version: "0" },
  },
});
