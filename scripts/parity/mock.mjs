import { createServer } from "node:http";
import { createHash } from "node:crypto";

function parseMultipart(buffer, contentType) {
  const match = /boundary=(?:"([^"]+)"|([^;]+))/i.exec(contentType);
  if (!match) return null;
  const boundary = `--${match[1] ?? match[2]}`;
  const parts = [];
  const text = buffer.toString("latin1");
  for (const raw of text.split(boundary).slice(1)) {
    if (raw.startsWith("--")) break;
    const body = raw.replace(/^\r\n/, "").replace(/\r\n$/, "");
    const split = body.indexOf("\r\n\r\n");
    const head = body.slice(0, split);
    const data = Buffer.from(body.slice(split + 4), "latin1");
    const header = (name) => new RegExp(`^${name}:\\s*(.*)$`, "im").exec(head)?.[1]?.trim();
    const disposition = header("content-disposition") ?? "";
    const part = {
      name: /name="([^"]*)"/.exec(disposition)?.[1],
      filename: /filename="([^"]*)"/.exec(disposition)?.[1],
      type: header("content-type"),
    };
    if (part.filename !== undefined) {
      part.size = data.length;
      part.sha256 = createHash("sha256").update(data).digest("hex").slice(0, 16);
    } else part.value = data.toString("utf8");
    parts.push(part);
  }
  return parts;
}

export class Mock {
  constructor() {
    this.log = [];
    this.routes = [];
    this.counters = new Map();
    this.server = createServer((req, res) => this.handle(req, res));
  }

  async start() {
    await new Promise((resolve) => this.server.listen(0, "127.0.0.1", resolve));
    this.port = this.server.address().port;
    this.url = `http://127.0.0.1:${this.port}`;
    return this;
  }

  stop() {
    this.server.closeAllConnections?.();
    return new Promise((resolve) => this.server.close(resolve));
  }

  reset(routes = []) {
    this.log = [];
    this.counters = new Map();
    this.routes = Array.isArray(routes) ? routes : Object.entries(routes);
  }

  async handle(req, res) {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const body = Buffer.concat(chunks);
    const contentType = req.headers["content-type"] ?? "";
    const entry = {
      method: req.method,
      url: req.url,
      authorization: req.headers.authorization,
      accept: req.headers.accept,
      contentType: contentType.replace(/boundary=[^;]+/i, "boundary=*"),
    };
    if (contentType.startsWith("multipart/")) entry.parts = parseMultipart(body, contentType);
    else if (body.length) entry.body = body.toString("utf8");
    this.log.push(entry);
    const key = `${req.method} ${req.url}`;
    const bare = `${req.method} ${req.url.split("?")[0]}`;
    let reply;
    for (const [pattern, value] of this.routes) {
      const hit =
        pattern instanceof RegExp ? pattern.test(key) : pattern === key || pattern === bare;
      if (!hit) continue;
      const n = this.counters.get(pattern) ?? 0;
      this.counters.set(pattern, n + 1);
      reply = typeof value === "function" ? value(req, body, n) : value;
      if (Array.isArray(reply)) reply = reply[Math.min(n, reply.length - 1)];
      break;
    }
    if (reply === undefined) {
      entry.unmatched = true;
      reply = { status: 404, json: { detail: "Not found." } };
    }
    if (reply.hang) return;
    if (reply.destroy) return req.socket.destroy();
    if (reply.delay) await new Promise((resolve) => setTimeout(resolve, reply.delay));
    const headers = { ...(reply.headers ?? {}) };
    let payload = reply.body;
    if (reply.json !== undefined) {
      payload = JSON.stringify(reply.json);
      headers["content-type"] ??= "application/json";
    } else if (reply.text !== undefined) {
      payload = reply.text;
      headers["content-type"] ??= "text/plain";
    }
    if (reply.statusText) res.writeHead(reply.status ?? 200, reply.statusText, headers);
    else res.writeHead(reply.status ?? 200, headers);
    res.end(payload);
  }

  takeLog({ unordered = false } = {}) {
    const log = this.log.map(({ unmatched, ...rest }) =>
      unmatched ? { ...rest, unmatched } : rest,
    );
    this.log = [];
    if (unordered) log.sort((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b)));
    return log;
  }
}
