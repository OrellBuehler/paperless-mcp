import { Process, sortKeysDeep, stopPair } from "./lib.mjs";
import { httpRaw, parseBody } from "./rpc.mjs";

const INIT = {
  jsonrpc: "2.0",
  id: 1,
  method: "initialize",
  params: {
    protocolVersion: "2025-06-18",
    capabilities: {},
    clientInfo: { name: "parity", version: "1" },
  },
};
const JSON_HEADERS = {
  "content-type": "application/json",
  accept: "application/json, text/event-stream",
};
const SHOWN = [
  "content-type",
  "access-control-allow-origin",
  "access-control-allow-methods",
  "access-control-allow-headers",
  "access-control-expose-headers",
  "vary",
  "www-authenticate",
  "allow",
  "cache-control",
  "location",
];

function shape(res, sessions) {
  const headers = Object.fromEntries(
    SHOWN.filter((h) => res.headers[h] !== undefined).map((h) => [h, res.headers[h]]),
  );
  if (res.headers.connection === "close") headers.connection = "close";
  const sid = res.headers["mcp-session-id"];
  if (sid) headers["mcp-session-id"] = sessions.label(sid);
  let body = res.json !== undefined ? res.json : res.text;
  body = JSON.parse(
    JSON.stringify(body ?? null)
      .split(res.base ?? "\u0000")
      .join("<base>"),
  );
  return { status: res.status, headers, body: sortKeysDeep(body) };
}

class Sessions {
  constructor() {
    this.seen = new Map();
  }
  label(sid) {
    if (!this.seen.has(sid)) this.seen.set(sid, `<session-${this.seen.size + 1}>`);
    return this.seen.get(sid);
  }
}

async function post(base, body, headers = {}, raw = false) {
  const res = await httpRaw(`${base}/mcp`, {
    method: "POST",
    headers: { ...JSON_HEADERS, ...headers },
    body: raw ? body : JSON.stringify(body),
  });
  return res;
}

async function sessionStart(base, token = "admin") {
  const res = await post(base, INIT, { authorization: `Bearer ${token}` });
  return res.headers["mcp-session-id"];
}

const FLOWS = [
  [
    "options preflight",
    {},
    async (b) => [
      await httpRaw(`${b}/mcp`, { method: "OPTIONS", headers: { origin: "https://x.example" } }),
    ],
  ],
  ["options on any path", {}, async (b) => [await httpRaw(`${b}/other`, { method: "OPTIONS" })]],
  [
    "unknown path",
    {},
    async (b) => [
      await httpRaw(`${b}/health`),
      await httpRaw(`${b}/mcp/extra`, { method: "POST", headers: JSON_HEADERS, body: "{}" }),
    ],
  ],
  ["missing token", {}, async (b) => [await post(b, INIT)]],
  [
    "token via x-paperless-token",
    {},
    async (b) => [await post(b, INIT, { "x-paperless-token": "admin" })],
  ],
  [
    "bearer scheme is case sensitive",
    {},
    async (b) => [
      await post(b, INIT, { authorization: "bearer admin" }),
      await post(b, INIT, { authorization: "Bearer  admin " }),
    ],
  ],
  ["bearer empty", {}, async (b) => [await post(b, INIT, { authorization: "Bearer " })]],
  [
    "invalid json",
    {},
    async (b) => [await post(b, "{not json", { authorization: "Bearer admin" }, true)],
  ],
  ["empty body", {}, async (b) => [await post(b, "", { authorization: "Bearer admin" }, true)]],
  [
    "body too large",
    {},
    async (b) => [
      await post(
        b,
        JSON.stringify({ ...INIT, pad: "x".repeat(5 * 1024 * 1024) }),
        { authorization: "Bearer admin" },
        true,
      ),
    ],
  ],
  [
    "initialize creates a session",
    {},
    async (b) => [await post(b, INIT, { authorization: "Bearer admin" })],
  ],
  [
    "initialize with batch body",
    {},
    async (b) => [await post(b, [INIT], { authorization: "Bearer admin" })],
  ],
  [
    "accept header missing event-stream",
    {},
    async (b) => [
      await post(b, INIT, { authorization: "Bearer admin", accept: "application/json" }),
    ],
  ],
  [
    "accept header missing",
    {},
    async (b) => [await post(b, INIT, { authorization: "Bearer admin", accept: "" })],
  ],
  [
    "wrong content type",
    {},
    async (b) => [
      await post(
        b,
        JSON.stringify(INIT),
        { authorization: "Bearer admin", "content-type": "text/plain" },
        true,
      ),
    ],
  ],
  [
    "non-initialize without session",
    {},
    async (b) => [
      await post(
        b,
        { jsonrpc: "2.0", id: 2, method: "tools/list" },
        { authorization: "Bearer admin" },
      ),
    ],
  ],
  [
    "notification without session",
    {},
    async (b) => [
      await post(
        b,
        { jsonrpc: "2.0", method: "notifications/initialized" },
        { authorization: "Bearer admin" },
      ),
    ],
  ],
  [
    "not a json-rpc message",
    {},
    async (b) => [await post(b, { hello: "world" }, { authorization: "Bearer admin" })],
  ],
  [
    "unknown session",
    {},
    async (b) => [
      await post(
        b,
        { jsonrpc: "2.0", id: 2, method: "tools/list" },
        { authorization: "Bearer admin", "mcp-session-id": "nope" },
      ),
    ],
  ],
  [
    "unknown session without token",
    {},
    async (b) => [
      await post(b, { jsonrpc: "2.0", id: 2, method: "tools/list" }, { "mcp-session-id": "nope" }),
    ],
  ],
  [
    "session reuse",
    {},
    async (b) => {
      const sid = await sessionStart(b);
      const h = { authorization: "Bearer admin", "mcp-session-id": sid };
      return [
        await post(b, { jsonrpc: "2.0", method: "notifications/initialized" }, h),
        await post(b, { jsonrpc: "2.0", id: 2, method: "ping" }, h),
        await post(
          b,
          {
            jsonrpc: "2.0",
            id: 3,
            method: "tools/call",
            params: { name: "get_status", arguments: {} },
          },
          h,
        ),
      ];
    },
  ],
  [
    "session with another token",
    {},
    async (b) => {
      const sid = await sessionStart(b, "user-a");
      return [
        await post(
          b,
          { jsonrpc: "2.0", id: 2, method: "ping" },
          { authorization: "Bearer user-b", "mcp-session-id": sid },
        ),
        await post(b, { jsonrpc: "2.0", id: 2, method: "ping" }, { "mcp-session-id": sid }),
        await post(
          b,
          { jsonrpc: "2.0", id: 2, method: "ping" },
          { authorization: "Bearer user-a", "mcp-session-id": sid },
        ),
        await post(
          b,
          { jsonrpc: "2.0", id: 2, method: "ping" },
          { "x-paperless-token": "user-a", "mcp-session-id": sid },
        ),
      ];
    },
  ],
  [
    "second initialize in a session",
    {},
    async (b) => {
      const sid = await sessionStart(b);
      return [await post(b, INIT, { authorization: "Bearer admin", "mcp-session-id": sid })];
    },
  ],
  [
    "delete ends the session",
    {},
    async (b) => {
      const sid = await sessionStart(b);
      const h = { authorization: "Bearer admin", "mcp-session-id": sid };
      return [
        await httpRaw(`${b}/mcp`, { method: "DELETE", headers: h }),
        await post(b, { jsonrpc: "2.0", id: 2, method: "ping" }, h),
        await httpRaw(`${b}/mcp`, { method: "DELETE", headers: h }),
      ];
    },
  ],
  [
    "delete without session",
    {},
    async (b) => [
      await httpRaw(`${b}/mcp`, { method: "DELETE", headers: { authorization: "Bearer admin" } }),
    ],
  ],
  [
    "get without session",
    {},
    async (b) => [
      await httpRaw(`${b}/mcp`, {
        headers: { authorization: "Bearer admin", accept: "text/event-stream" },
      }),
    ],
  ],
  [
    "get with wrong accept",
    {},
    async (b) => {
      const sid = await sessionStart(b);
      return [
        await httpRaw(`${b}/mcp`, {
          headers: {
            authorization: "Bearer admin",
            "mcp-session-id": sid,
            accept: "application/json",
          },
        }),
      ];
    },
  ],
  [
    "other methods",
    {},
    async (b) => [
      await httpRaw(`${b}/mcp`, { method: "PUT", headers: { authorization: "Bearer admin" } }),
      await httpRaw(`${b}/mcp`, { method: "PATCH", headers: { authorization: "Bearer admin" } }),
    ],
  ],
  [
    "profile rejects the token (401)",
    { profile: { status: 401, json: { detail: "bad" } } },
    async (b) => [await post(b, INIT, { authorization: "Bearer bad" })],
  ],
  [
    "profile rejects the token (403)",
    { profile: { status: 403, json: { detail: "bad" } } },
    async (b) => [await post(b, INIT, { authorization: "Bearer bad" })],
  ],
  [
    "profile fails (500)",
    { profile: { status: 500, text: "boom" } },
    async (b) => [await post(b, INIT, { authorization: "Bearer bad" })],
  ],
  [
    "profile unreachable",
    { profile: { destroy: true } },
    async (b) => [await post(b, INIT, { authorization: "Bearer bad" })],
  ],
  [
    "host not allowed",
    { env: { MCP_ALLOWED_HOSTS: "mcp.example.com,localhost:9" } },
    async (b) => [
      await post(b, INIT, { authorization: "Bearer admin" }),
      await post(b, INIT, { authorization: "Bearer admin", host: "mcp.example.com" }),
      await post(b, INIT, { authorization: "Bearer admin", host: "mcp.example.com:8080" }),
      await post(b, INIT, { authorization: "Bearer admin", host: "localhost:9" }),
      await httpRaw(`${b}/mcp`, { method: "OPTIONS" }),
    ],
  ],
  [
    "origin allow list",
    { env: { MCP_ALLOWED_ORIGINS: "https://app.example, https://other.example" } },
    async (b) => [
      await post(b, INIT, { authorization: "Bearer admin", origin: "https://evil.example" }),
      await post(b, INIT, { authorization: "Bearer admin", origin: "https://app.example" }),
      await httpRaw(`${b}/mcp`, {
        method: "OPTIONS",
        headers: { origin: "https://other.example" },
      }),
      await httpRaw(`${b}/mcp`, { method: "OPTIONS", headers: { origin: "https://evil.example" } }),
      await post(b, INIT, { authorization: "Bearer admin" }),
    ],
  ],
  [
    "origin wildcard",
    { env: { MCP_ALLOWED_ORIGINS: "*" } },
    async (b) => [
      await post(b, INIT, { authorization: "Bearer admin", origin: "https://anything.example" }),
      await httpRaw(`${b}/mcp`, {
        method: "OPTIONS",
        headers: { origin: "https://anything.example" },
      }),
    ],
  ],
];

export async function suite(h, module) {
  for (const [name, options, flow] of FLOWS) {
    const label = name;
    const out = {};
    for (const impl of ["node", "rust"]) {
      h.mock.reset([
        ["GET /api/profile/", options.profile ?? { json: { id: 1 } }],
        ["GET /api/status/", { json: { ok: true } }],
      ]);
      const p = new Process(
        impl,
        { PAPERLESS_URL: h.mock.url, ...(options.env ?? {}) },
        "http",
        "admin",
      );
      let started;
      try {
        started = await p.start();
      } catch (e) {
        out[impl] = { error: String(e.message).slice(0, 200) };
        continue;
      }
      const sessions = new Sessions();
      try {
        const responses = await flow(started.base);
        out[impl] = responses.map((r) => shape({ ...r, base: started.base }, sessions));
      } catch (e) {
        out[impl] = { thrown: String(e) };
      }
      await p.stop();
    }
    const a = h.normalize(out.node);
    const b = h.normalize(out.rust);
    if (h.only && !label.includes(h.only)) continue;
    if (h.same(a, b)) h.record(module, label, "pass");
    else h.record(module, label, "fail", h.diff(a, b));
  }
}

export const unused = [parseBody, stopPair];
