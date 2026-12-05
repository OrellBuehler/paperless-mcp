#!/usr/bin/env node
"use strict";

const { spawn } = require("node:child_process");
const { existsSync, chmodSync } = require("node:fs");
const { join } = require("node:path");

const target = `${process.platform}-${process.arch}`;
const binary = join(
  __dirname,
  "..",
  "binaries",
  target,
  process.platform === "win32" ? "paperless-mcp.exe" : "paperless-mcp",
);

if (!existsSync(binary)) {
  console.error(
    `paperless-mcp: no prebuilt binary for ${target}. Download one or build from source: https://github.com/OrellBuehler/paperless-mcp/releases`,
  );
  process.exit(1);
}

if (process.platform !== "win32") {
  try {
    chmodSync(binary, 0o755);
  } catch {}
}

const child = spawn(binary, process.argv.slice(2), { stdio: "inherit", env: process.env });

const forwarders = ["SIGINT", "SIGTERM", "SIGHUP"].map((signal) => {
  const forward = () => child.kill(signal);
  process.on(signal, forward);
  return [signal, forward];
});

child.on("error", (error) => {
  console.error(`paperless-mcp: failed to start ${binary}: ${error.message}`);
  process.exit(1);
});

child.on("exit", (code, signal) => {
  for (const [name, forward] of forwarders) process.removeListener(name, forward);
  if (signal) {
    process.kill(process.pid, signal);
    setTimeout(() => process.exit(1), 100);
    return;
  }
  process.exit(code ?? 1);
});
