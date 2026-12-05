import { spawn } from "node:child_process";

export class StdioRpc {
  constructor(command, args, env) {
    this.pending = new Map();
    this.nextId = 1;
    this.buffer = "";
    this.stderr = "";
    this.proc = spawn(command, args, { env, stdio: ["pipe", "pipe", "pipe"] });
    this.exited = new Promise((resolve) => this.proc.on("exit", (code) => resolve(code)));
    this.proc.stdout.on("data", (chunk) => {
      this.buffer += chunk;
      let i;
      while ((i = this.buffer.indexOf("\n")) >= 0) {
        const line = this.buffer.slice(0, i);
        this.buffer = this.buffer.slice(i + 1);
        if (!line.trim()) continue;
        let message;
        try {
          message = JSON.parse(line);
        } catch {
          continue;
        }
        const resolve = this.pending.get(message.id);
        if (resolve) {
          this.pending.delete(message.id);
          resolve(message);
        }
      }
    });
    this.proc.stderr.on("data", (chunk) => (this.stderr += chunk));
  }

  request(method, params) {
    const id = this.nextId++;
    return new Promise((resolve) => {
      this.pending.set(id, resolve);
      this.proc.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
    });
  }

  notify(method, params) {
    this.proc.stdin.write(JSON.stringify({ jsonrpc: "2.0", method, params }) + "\n");
  }

  async initialize(protocolVersion = "2025-06-18") {
    const init = await this.request("initialize", {
      protocolVersion,
      capabilities: {},
      clientInfo: { name: "parity", version: "1" },
    });
    this.notify("notifications/initialized");
    return init;
  }

  async close() {
    this.proc.stdin.end();
    const timer = setTimeout(() => this.proc.kill("SIGKILL"), 3000);
    await this.exited;
    clearTimeout(timer);
  }
}

export function parseBody(text, contentType = "") {
  if (contentType.includes("text/event-stream")) {
    const messages = [];
    for (const block of text.split(/\r?\n\r?\n/)) {
      const data = block
        .split(/\r?\n/)
        .filter((line) => line.startsWith("data:"))
        .map((line) => line.slice(5).trimStart())
        .join("\n");
      if (!data) continue;
      try {
        messages.push(JSON.parse(data));
      } catch {}
    }
    return messages.length === 1 ? messages[0] : messages;
  }
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}

export async function httpRaw(url, { method = "GET", headers = {}, body } = {}) {
  const response = await fetch(url, { method, headers, body, redirect: "manual" });
  const text = await response.text();
  const responseHeaders = {};
  response.headers.forEach((value, key) => (responseHeaders[key] = value));
  return {
    status: response.status,
    headers: responseHeaders,
    text,
    json: parseBody(text, responseHeaders["content-type"] ?? ""),
  };
}

export class HttpRpc {
  constructor(base, { token = "admin", headers = {} } = {}) {
    this.url = `${base}/mcp`;
    this.token = token;
    this.extra = headers;
    this.nextId = 1;
    this.sessionId = undefined;
  }

  headers(extra = {}) {
    const h = {
      "content-type": "application/json",
      accept: "application/json, text/event-stream",
      ...(this.token ? { authorization: `Bearer ${this.token}` } : {}),
      ...this.extra,
      ...extra,
    };
    if (this.sessionId) h["mcp-session-id"] = this.sessionId;
    return h;
  }

  async post(message, extra) {
    const res = await httpRaw(this.url, {
      method: "POST",
      headers: this.headers(extra),
      body: JSON.stringify(message),
    });
    const sid = res.headers["mcp-session-id"];
    if (sid && !this.sessionId) this.sessionId = sid;
    return res;
  }

  async request(method, params) {
    const id = this.nextId++;
    const res = await this.post({ jsonrpc: "2.0", id, method, params });
    const messages = Array.isArray(res.json) ? res.json : [res.json];
    return messages.find((m) => m && m.id === id) ?? { httpStatus: res.status, raw: res.text };
  }

  async notify(method, params) {
    return this.post({ jsonrpc: "2.0", method, params });
  }

  async initialize(protocolVersion = "2025-06-18") {
    const init = await this.request("initialize", {
      protocolVersion,
      capabilities: {},
      clientInfo: { name: "parity", version: "1" },
    });
    await this.notify("notifications/initialized");
    return init;
  }

  async close() {
    if (!this.sessionId) return;
    await httpRaw(this.url, { method: "DELETE", headers: this.headers() }).catch(() => {});
  }
}
