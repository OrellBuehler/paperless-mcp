import { createHash, randomBytes } from "node:crypto";
import { mkdtempSync, rmSync, readdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Process, sortKeysDeep, freePort } from "./lib.mjs";
import { httpRaw } from "./rpc.mjs";

const REDIRECT = "http://localhost:7777/cb";
const SHOWN = [
  "content-type",
  "cache-control",
  "location",
  "set-cookie",
  "www-authenticate",
  "x-frame-options",
  "content-security-policy",
  "referrer-policy",
  "access-control-expose-headers",
];

const sha = (v) => createHash("sha256").update(v).digest("base64url");
const rnd = () => randomBytes(32).toString("base64url");
const form = (o) => new URLSearchParams(o).toString();
const FORM = { "content-type": "application/x-www-form-urlencoded" };

class Names {
  constructor() {
    this.pairs = [];
    this.counts = new Map();
  }
  add(value, kind) {
    if (!value || this.pairs.some(([v]) => v === value)) return value;
    const n = (this.counts.get(kind) ?? 0) + 1;
    this.counts.set(kind, n);
    this.pairs.push([value, `<${kind}-${n}>`]);
    return value;
  }
  scrub(text) {
    let out = text;
    for (const [v, label] of [...this.pairs].sort((a, b) => b[0].length - a[0].length)) {
      out = out.split(v).join(label);
      out = out.split(encodeURIComponent(v)).join(label);
    }
    return out;
  }
}

function idToken(nonce) {
  const part = (o) => Buffer.from(JSON.stringify(o)).toString("base64url");
  return `${part({ alg: "none" })}.${part({ nonce, sub: "u" })}.sig`;
}

function cookieOf(res) {
  const raw = res.headers["set-cookie"];
  return raw ? raw.split(";")[0] : undefined;
}

class Flow {
  constructor(base, mock, names) {
    this.base = base;
    this.mock = mock;
    this.names = names;
    this.steps = [];
    this.nonce = "";
    this.idpFail = false;
    this.tokenFail = 0;
  }

  async call(label, path, { method = "GET", headers = {}, body, base } = {}) {
    const res = await httpRaw(`${base ?? this.base}${path}`, { method, headers, body });
    this.record(label, res);
    return res;
  }

  record(label, res, extra = {}) {
    const key = /name="id" value="([^"]+)"/.exec(res.text ?? "")?.[1];
    if (key) {
      this.names.add(key, "pending");
      this.names.add(key.slice(0, 16), "pending-prefix");
    }
    const loc = res.headers.location;
    if (loc && loc.includes("/idp/authorize")) {
      const u = new URL(loc);
      this.nonce = u.searchParams.get("nonce") ?? this.nonce;
      this.names.add(this.nonce, "nonce");
      this.names.add(u.searchParams.get("code_challenge"), "idp-challenge");
    }
    const cookie = res.headers["set-cookie"];
    if (cookie) this.names.add(cookie.split(";")[0].split("=").slice(1).join("="), "cookie");
    const shown = Object.fromEntries(
      SHOWN.filter((h) => res.headers[h] !== undefined).map((h) => [h, res.headers[h]]),
    );
    const body = res.json !== undefined ? res.json : res.text;
    this.steps.push({
      label,
      status: res.status,
      headers: shown,
      body,
      mock: this.mock.takeLog({ unordered: true }),
      ...extra,
    });
  }

  finish() {
    const text = this.names
      .scrub(
        JSON.stringify(sortKeysDeep(this.steps))
          .split(this.base)
          .join("<base>")
          .split(encodeURIComponent(this.base))
          .join("<base>")
          .split(this.mock.url)
          .join("<mock>")
          .split(this.mock.url.replace("http://", ""))
          .join("<mock-host>"),
      )
      .replace(/paperless_mcp_oauth_[A-Za-z0-9_-]{16}=/g, "paperless_mcp_oauth_<id>=")
      .replace(/code_verifier=[A-Za-z0-9_-]{43}/g, "code_verifier=<idp-verifier>")
      .replace(/"id_token\\":\\"[A-Za-z0-9_.-]+\\"/g, '"id_token\\":\\"<idtoken>\\"');
    return JSON.parse(text, (k, v) => {
      if (k === "execution" && v?.taskSupport) return undefined;
      if (k === "client_id_issued_at") return "<ts>";
      if (k === "expires_in" && typeof v === "number" && v >= 3590) return 3600;
      return v;
    });
  }

  async register(label, meta) {
    const res = await this.call(label, "/register", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: typeof meta === "string" ? meta : JSON.stringify(meta),
    });
    if (res.json?.client_id) {
      this.names.add(res.json.client_id, "client");
      this.names.add(res.json.client_secret, "secret");
    }
    return res.json;
  }

  authorizeQuery(client, over = {}) {
    const verifier = rnd();
    this.names.add(verifier, "verifier");
    const q = {
      response_type: "code",
      client_id: client.client_id,
      redirect_uri: REDIRECT,
      code_challenge: sha(verifier),
      code_challenge_method: "S256",
      state: "client-state",
      scope: "docs",
      ...over,
    };
    for (const k of Object.keys(q)) if (q[k] === undefined) delete q[k];
    return { verifier, query: form(q) };
  }

  async consentPage(client, over) {
    const { verifier, query } = this.authorizeQuery(client, over);
    const res = await this.call("authorize", `/authorize?${query}`);
    const key = /name="id" value="([^"]+)"/.exec(res.text)?.[1];
    const cookie = cookieOf(res);
    this.names.add(key, "pending");
    if (cookie) this.names.add(cookie.split("=")[1], "cookie");
    return { verifier, key, cookie };
  }

  async approve(label, key, cookie) {
    const res = await this.call(label, "/oauth/consent", {
      method: "POST",
      headers: { ...FORM, ...(cookie ? { cookie } : {}) },
      body: form({ id: key, action: "approve" }),
    });
    const loc = res.headers.location;
    if (loc) {
      const u = new URL(loc);
      this.nonce = u.searchParams.get("nonce") ?? "";
      this.names.add(this.nonce, "nonce");
      this.names.add(u.searchParams.get("code_challenge"), "idp-challenge");
    }
    return res;
  }

  async callback(label, key, cookie, extra = {}) {
    const q = form({ state: key, code: "idp-code", ...extra });
    return this.call(label, `/oauth/callback?${q}`, {
      headers: cookie ? { cookie } : {},
    });
  }

  async fullGrant(client, verifier0, label = "grant") {
    const { verifier, key, cookie } = await this.consentPage(client);
    await this.approve(`${label}: consent`, key, cookie);
    const cb = await this.callback(`${label}: callback`, key, cookie);
    const code = new URL(cb.headers.location ?? "http://x/").searchParams.get("code");
    this.names.add(code, "code");
    return { verifier, code };
  }

  async exchange(label, client, code, verifier, extra = {}) {
    const res = await this.call(label, "/token", {
      method: "POST",
      headers: FORM,
      body: form({
        grant_type: "authorization_code",
        code,
        redirect_uri: REDIRECT,
        code_verifier: verifier,
        client_id: client.client_id,
        ...extra,
      }),
    });
    if (res.json?.access_token) {
      this.names.add(res.json.access_token, "access");
      this.names.add(res.json.refresh_token, "refresh");
    }
    return res.json;
  }

  async refresh(label, client, refreshToken, extra = {}) {
    const res = await this.call(label, "/token", {
      method: "POST",
      headers: FORM,
      body: form({
        grant_type: "refresh_token",
        refresh_token: refreshToken,
        client_id: client.client_id,
        ...extra,
      }),
    });
    if (res.json?.access_token) {
      this.names.add(res.json.access_token, "access");
      this.names.add(res.json.refresh_token, "refresh");
    }
    return res.json;
  }

  async mcp(label, access, message, headers = {}) {
    return this.call(label, "/mcp", {
      method: "POST",
      headers: {
        "content-type": "application/json",
        accept: "application/json, text/event-stream",
        ...(access ? { authorization: `Bearer ${access}` } : {}),
        ...headers,
      },
      body: JSON.stringify(message),
    });
  }
}

const INIT = {
  jsonrpc: "2.0",
  id: 1,
  method: "initialize",
  params: {
    protocolVersion: "2025-06-18",
    capabilities: {},
    clientInfo: { name: "p", version: "1" },
  },
};

function idpRoutes(flow, { tokenStatus = 200, paperlessStatus = 200, profile } = {}) {
  const issuer = `${flow.mock.url}/idp`;
  return [
    [
      "GET /idp/.well-known/openid-configuration",
      {
        json: {
          issuer,
          authorization_endpoint: `${issuer}/authorize`,
          token_endpoint: `${issuer}/token`,
          token_endpoint_auth_methods_supported: ["client_secret_post", "client_secret_basic"],
        },
      },
    ],
    [
      "POST /idp/token",
      () =>
        tokenStatus === 200
          ? { json: { id_token: flow.names.add(idToken(flow.nonce), "idtoken") } }
          : { status: tokenStatus, json: { error: "boom" } },
    ],
    [
      "POST /api/auth/headless/app/v1/auth/provider/token",
      () =>
        paperlessStatus === 200
          ? { json: { meta: { access_token: "paperless-user-token" } } }
          : { status: paperlessStatus, json: { detail: "no" } },
    ],
    ["GET /api/profile/", profile ?? { json: { id: 1 } }],
    [/^GET \/api\/tags\//, { json: { count: 0, next: null, previous: null, results: [] } }],
  ];
}

const BASE_ENV = (mock) => ({
  PAPERLESS_URL: mock.url,
  MCP_PUBLIC_URL: "http://127.0.0.1:${PORT}",
  MCP_OAUTH_ISSUER: `${mock.url}/idp`,
  MCP_OAUTH_CLIENT_ID: "paperless-client",
  MCP_OAUTH_PAPERLESS_PROVIDER: "oidc",
});

async function scenario(h, impl, name, env, body) {
  const flowMock = h.mock;
  const names = new Names();
  const p = new Process(impl, { ...BASE_ENV(flowMock), ...env }, "http", "admin");
  let started;
  try {
    started = await p.start();
  } catch (e) {
    return { error: String(e.message).slice(0, 300) };
  }
  const flow = new Flow(started.base, flowMock, names);
  flow.idpOptions = {};
  try {
    flowMock.reset(idpRoutes(flow));
    await body(flow, started, impl);
    return flow.finish();
  } catch (e) {
    return { thrown: String(e.stack ?? e).slice(0, 500) };
  } finally {
    await p.stop();
  }
}

const PUBLIC_CLIENT = { redirect_uris: [REDIRECT], client_name: "Parity <b>client</b>" };
const SECRET_CLIENT = {
  redirect_uris: [REDIRECT],
  client_name: "secret",
  token_endpoint_auth_method: "client_secret_post",
};

const SCENARIOS = [
  [
    "metadata and challenges",
    {},
    async (f) => {
      await f.call("protected resource", "/.well-known/oauth-protected-resource");
      await f.call("protected resource /mcp", "/.well-known/oauth-protected-resource/mcp");
      await f.call("authorization server", "/.well-known/oauth-authorization-server");
      await f.mcp("no token", undefined, INIT);
      await f.mcp("bad bearer", "nope", INIT);
      await f.mcp("raw token header", undefined, INIT, { "x-paperless-token": "raw" });
      await f.call("get /register", "/register");
      await f.call("options /token", "/token", {
        method: "OPTIONS",
        headers: { origin: "https://app.example" },
      });
    },
  ],
  [
    "registration",
    {},
    async (f) => {
      await f.register("not json", "{nope");
      await f.register("empty object", {});
      await f.register("no redirect uris", { client_name: "x" });
      await f.register("empty redirect uris", { redirect_uris: [] });
      await f.register("bad uri", { redirect_uris: ["not a uri"] });
      await f.register("javascript scheme", { redirect_uris: ["javascript:alert(1)"] });
      await f.register("too many uris", {
        redirect_uris: Array.from({ length: 11 }, (_, i) => `http://localhost/${i}`),
      });
      await f.register("long uri", { redirect_uris: [`http://localhost/${"a".repeat(2100)}`] });
      await f.register("long name", { redirect_uris: [REDIRECT], client_name: "n".repeat(300) });
      await f.register("wrong types", { redirect_uris: "http://localhost/cb" });
      await f.register("public client", PUBLIC_CLIENT);
      await f.register("secret client", SECRET_CLIENT);
      await f.register("basic client", {
        ...SECRET_CLIENT,
        token_endpoint_auth_method: "client_secret_basic",
      });
      await f.register("extra fields", {
        ...PUBLIC_CLIENT,
        grant_types: ["implicit"],
        scope: "a b",
        logo_uri: "https://x.example/l.png",
      });
    },
  ],
  [
    "authorize validation",
    {},
    async (f) => {
      const c = await f.register("client", PUBLIC_CLIENT);
      const ok = f.authorizeQuery(c).query;
      const params = new URLSearchParams(ok);
      const without = (k, v) => {
        const q = new URLSearchParams(params);
        if (v === undefined) q.delete(k);
        else q.set(k, v);
        return q.toString();
      };
      await f.call("unknown client", `/authorize?${without("client_id", "nope")}`);
      await f.call("bad redirect", `/authorize?${without("redirect_uri", "http://evil/cb")}`);
      await f.call("bad response type", `/authorize?${without("response_type", "token")}`);
      await f.call("no challenge", `/authorize?${without("code_challenge")}`);
      await f.call("short challenge", `/authorize?${without("code_challenge", "abc")}`);
      await f.call("plain method", `/authorize?${without("code_challenge_method", "plain")}`);
      await f.call("bad resource", `/authorize?${without("resource", "http://other.example/mcp")}`);
      await f.call("good resource", `/authorize?${without("resource", `${f.base}/mcp`)}`);
      await f.call("long state", `/authorize?${without("state", "s".repeat(3000))}`);
      await f.call("no params", "/authorize");
      await f.call("valid", `/authorize?${ok}`);
    },
  ],
  [
    "consent errors",
    {},
    async (f) => {
      const c = await f.register("client", PUBLIC_CLIENT);
      const a = await f.consentPage(c);
      await f.call("consent without cookie", "/oauth/consent", {
        method: "POST",
        headers: FORM,
        body: form({ id: a.key, action: "approve" }),
      });
      await f.call("consent wrong cookie", "/oauth/consent", {
        method: "POST",
        headers: { ...FORM, cookie: a.cookie.replace(/=.*/, "=wrong") },
        body: form({ id: a.key, action: "approve" }),
      });
      await f.call("consent unknown id", "/oauth/consent", {
        method: "POST",
        headers: { ...FORM, cookie: a.cookie },
        body: form({ id: "nope", action: "approve" }),
      });
      await f.call("consent deny", "/oauth/consent", {
        method: "POST",
        headers: { ...FORM, cookie: a.cookie },
        body: form({ id: a.key, action: "deny" }),
      });
      await f.call("consent after deny", "/oauth/consent", {
        method: "POST",
        headers: { ...FORM, cookie: a.cookie },
        body: form({ id: a.key, action: "approve" }),
      });
      const b = await f.consentPage(c);
      await f.approve("approve", b.key, b.cookie);
      await f.approve("approve twice", b.key, b.cookie);
      await f.call(
        "callback without cookie",
        `/oauth/callback?${form({ state: b.key, code: "x" })}`,
      );
      await f.call(
        "callback unknown state",
        `/oauth/callback?${form({ state: "nope", code: "x" })}`,
      );
    },
  ],
  [
    "consent origin and cors",
    {},
    async (f) => {
      const c = await f.register("client", PUBLIC_CLIENT);
      const a = await f.consentPage(c);
      await f.call("consent with foreign origin", "/oauth/consent", {
        method: "POST",
        headers: { ...FORM, cookie: a.cookie, origin: "https://evil.example" },
        body: form({ id: a.key, action: "approve" }),
      });
      await f.call("consent with own origin", "/oauth/consent", {
        method: "POST",
        headers: { ...FORM, cookie: a.cookie, origin: f.base },
        body: form({ id: a.key, action: "approve" }),
      });
      await f.call("token with foreign origin", "/token", {
        method: "POST",
        headers: { ...FORM, origin: "https://evil.example" },
        body: form({ grant_type: "x" }),
      });
    },
  ],
  [
    "full flow",
    {},
    async (f) => {
      const c = await f.register("client", PUBLIC_CLIENT);
      const { verifier, code } = await f.fullGrant(c);
      await f.exchange("bad verifier", c, code, rnd());
      await f.exchange("wrong redirect", c, code, verifier, { redirect_uri: "http://x/other" });
      await f.exchange("unknown client", c, code, verifier, { client_id: "nope" });
      await f.exchange("bad code", c, "nope", verifier);
      const t = await f.exchange("exchange", c, code, verifier);
      await f.exchange("replay revokes the grant", c, code, verifier);
      await f.mcp("revoked access token", t.access_token, INIT);
      await f.refresh("revoked refresh", c, t.refresh_token);

      const g2 = await f.fullGrant(c, undefined, "second");
      const t2 = await f.exchange("exchange second", c, g2.code, g2.verifier);
      const init = await f.mcp("initialize", t2.access_token, INIT);
      const sid = init.headers["mcp-session-id"];
      f.names.add(sid, "session");
      const sh = { "mcp-session-id": sid };
      await f.mcp(
        "initialized",
        t2.access_token,
        { jsonrpc: "2.0", method: "notifications/initialized" },
        sh,
      );
      await f.mcp(
        "call tool",
        t2.access_token,
        {
          jsonrpc: "2.0",
          id: 2,
          method: "tools/call",
          params: { name: "list_tags", arguments: {} },
        },
        sh,
      );
      await f.mcp(
        "session with another token",
        "nope",
        { jsonrpc: "2.0", id: 3, method: "prompts/list" },
        sh,
      );
      await f.mcp(
        "raw token on oauth session",
        undefined,
        { jsonrpc: "2.0", id: 3, method: "prompts/list" },
        {
          ...sh,
          "x-paperless-token": "raw",
        },
      );
      const r = await f.refresh("refresh", c, t2.refresh_token);
      await f.refresh("old refresh token", c, t2.refresh_token);
      await f.mcp(
        "old access token",
        t2.access_token,
        { jsonrpc: "2.0", id: 4, method: "prompts/list" },
        sh,
      );
      await f.mcp(
        "session survives refresh",
        r.access_token,
        { jsonrpc: "2.0", id: 5, method: "prompts/list" },
        sh,
      );
      await f.refresh("refresh unknown client", c, r.refresh_token, { client_id: "nope" });
      await f.call("unsupported grant", "/token", {
        method: "POST",
        headers: FORM,
        body: form({ grant_type: "password", client_id: c.client_id }),
      });
      await f.call("bad token body", "/token", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: "{}",
      });
      await f.mcp("delete session", r.access_token, undefined, sh).catch(() => {});
    },
  ],
  [
    "confidential client",
    {},
    async (f) => {
      const c = await f.register("client", SECRET_CLIENT);
      const { verifier, code } = await f.fullGrant(c);
      await f.exchange("missing secret", c, code, verifier);
      await f.exchange("wrong secret", c, code, verifier, { client_secret: "nope" });
      const t = await f.exchange("post secret", c, code, verifier, {
        client_secret: c.client_secret,
      });
      const basic = `Basic ${Buffer.from(`${c.client_id}:${c.client_secret}`).toString("base64")}`;
      const res = await f.call("refresh with basic", "/token", {
        method: "POST",
        headers: { ...FORM, authorization: basic },
        body: form({ grant_type: "refresh_token", refresh_token: t.refresh_token }),
      });
      f.names.add(res.json?.access_token, "access");
      f.names.add(res.json?.refresh_token, "refresh");
    },
  ],
  [
    "callback failures",
    {},
    async (f) => {
      const c = await f.register("client", PUBLIC_CLIENT);
      let a = await f.consentPage(c);
      await f.approve("approve", a.key, a.cookie);
      await f.callback("upstream error", a.key, a.cookie, {
        error: "access_denied",
        error_description: "nope",
      });

      a = await f.consentPage(c);
      await f.approve("approve", a.key, a.cookie);
      f.nonce = "wrong";
      await f.callback("nonce mismatch", a.key, a.cookie);

      a = await f.consentPage(c);
      await f.approve("approve", a.key, a.cookie);
      await f.callback("issuer mismatch", a.key, a.cookie, { iss: "https://other.example" });

      f.mock.reset(idpRoutes(f, { tokenStatus: 500 }));
      a = await f.consentPage(c);
      await f.approve("approve", a.key, a.cookie);
      await f.callback("idp token failure", a.key, a.cookie);

      for (const status of [401, 403, 500]) {
        f.mock.reset(idpRoutes(f, { paperlessStatus: status }));
        a = await f.consentPage(c);
        await f.approve("approve", a.key, a.cookie);
        await f.callback(`paperless ${status}`, a.key, a.cookie);
      }

      f.mock.reset([["GET /idp/.well-known/openid-configuration", { status: 500, text: "x" }]]);
      a = await f.consentPage(c);
      await f.call("consent when discovery fails", "/oauth/consent", {
        method: "POST",
        headers: { ...FORM, cookie: a.cookie },
        body: form({ id: a.key, action: "approve" }),
      });
    },
  ],
  [
    "paperless 401 revokes the grant",
    {},
    async (f) => {
      const c = await f.register("client", PUBLIC_CLIENT);
      const { verifier, code } = await f.fullGrant(c);
      const t = await f.exchange("exchange", c, code, verifier);
      f.mock.reset([
        ...idpRoutes(f).filter(([p]) => p !== "GET /api/profile/" && !(p instanceof RegExp)),
        ["GET /api/profile/", { json: { id: 1 } }],
        [/^GET \/api\/tags\//, { status: 401, json: { detail: "Invalid token." } }],
      ]);
      const init = await f.mcp("initialize", t.access_token, INIT);
      const sid = init.headers["mcp-session-id"];
      f.names.add(sid, "session");
      const sh = { "mcp-session-id": sid };
      await f.mcp(
        "initialized",
        t.access_token,
        { jsonrpc: "2.0", method: "notifications/initialized" },
        sh,
      );
      await f.mcp(
        "tool call gets 401",
        t.access_token,
        {
          jsonrpc: "2.0",
          id: 2,
          method: "tools/call",
          params: { name: "list_tags", arguments: {} },
        },
        sh,
      );
      await f.mcp(
        "token revoked",
        t.access_token,
        { jsonrpc: "2.0", id: 3, method: "prompts/list" },
        sh,
      );
      await f.refresh("refresh revoked", c, t.refresh_token);
    },
  ],
  [
    "ttl settings",
    { MCP_OAUTH_ACCESS_TOKEN_TTL: "120", MCP_OAUTH_SCOPES: "openid custom" },
    async (f) => {
      const c = await f.register("client", PUBLIC_CLIENT);
      const a = await f.consentPage(c);
      const res = await f.approve("approve", a.key, a.cookie);
      f.record("idp redirect", { status: 0, headers: {}, text: res.headers.location ?? "" });
      const cb = await f.callback("callback", a.key, a.cookie);
      const code = new URL(cb.headers.location).searchParams.get("code");
      f.names.add(code, "code");
      const t = await f.exchange("exchange", c, code, a.verifier);
      void t;
    },
  ],
];

async function persistence(h, first, second) {
  const dir = mkdtempSync(join(tmpdir(), "parity-oauth-state-"));
  const key = "k".repeat(40);
  const env = { PAPERLESS_MCP_DATA: dir, MCP_OAUTH_STATE_KEY: key };
  const out = {};
  try {
    const port = await freePort();
    const state = {};
    const phase1 = await scenarioFixed(h, first, port, env, async (f) => {
      const c = await f.register("client", PUBLIC_CLIENT);
      const { verifier, code } = await f.fullGrant(c);
      const t = await f.exchange("exchange", c, code, verifier);
      state.client = c;
      state.tokens = t;
      state.names = f.names;
      f.record("state files", { status: 0, headers: {}, text: readdirSync(dir).join(",") });
    });
    const phase2 = await scenarioFixed(h, second, port, env, async (f) => {
      for (const [v, label] of state.names.pairs) f.names.pairs.push([v, label]);
      const c = state.client;
      await f.mcp("old access token after restart", state.tokens.access_token, INIT);
      await f.refresh("old refresh token after restart", c, state.tokens.refresh_token);
      const code = await f.call(
        "authorize registered client survives",
        `/authorize?${f.authorizeQuery(c).query}`,
      );
      void code;
    });
    out.phase1 = phase1;
    out.phase2 = phase2;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
  return out;
}

async function scenarioFixed(h, impl, port, env, body) {
  return scenario(h, impl, "persist", { ...env, PORT: String(port) }, body);
}

export const cases = [];

export async function suite(h, module) {
  for (const [name, env, body] of SCENARIOS) {
    if (h.only && !name.includes(h.only)) continue;
    const out = {};
    for (const impl of ["node", "rust"]) out[impl] = await scenario(h, impl, name, env, body);
    const a = h.normalize(out.node);
    const b = h.normalize(out.rust);
    if (h.same(a, b)) h.record(module, name, "pass");
    else h.record(module, name, "fail", h.diff(a, b));
  }
  const runs = [
    ["state persists across restart", "node", "node", "rust", "rust"],
    ["state written by node is read by rust", "node", "rust", "node", "node"],
    ["state written by rust is read by node", "rust", "node", "rust", "rust"],
  ];
  for (const [name, aFirst, aSecond, bFirst, bSecond] of runs) {
    if (h.only && !name.includes(h.only)) continue;
    const reference = await persistence(h, aFirst, aSecond);
    const candidate = await persistence(h, bFirst, bSecond);
    const a = h.normalize(reference);
    const b = h.normalize(candidate);
    if (h.same(a, b)) h.record(module, name, "pass");
    else h.record(module, name, "fail", h.diff(a, b));
  }
}
