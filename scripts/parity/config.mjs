import { runToExit } from "./lib.mjs";

const URL_ = "http://127.0.0.1:9";
const base = { PAPERLESS_URL: URL_, PAPERLESS_TOKEN: "admin" };

const CASES = [
  ["missing url", { PAPERLESS_TOKEN: "admin" }],
  ["missing token", { PAPERLESS_URL: URL_ }],
  ["missing both", {}],
  ["bad url", { ...base, PAPERLESS_URL: "not a url" }],
  ["bad api version", { ...base, PAPERLESS_API_VERSION: "abc" }],
  ["api version none", { ...base, PAPERLESS_API_VERSION: "none" }],
  ["unknown toolset", { ...base, PAPERLESS_TOOLSETS: "core,nope" }],
  ["only unknown toolsets", { ...base, PAPERLESS_TOOLSETS: "nope" }],
  ["empty toolsets", { ...base, PAPERLESS_TOOLSETS: "" }],
  ["disabled unknown tool", { ...base, PAPERLESS_DISABLED_TOOLS: "no_such_tool" }],
  ["everything filtered", { ...base, PAPERLESS_TOOLSETS: "core", PAPERLESS_DISABLED_TOOLS: "x" }],
  ["read only", { ...base, PAPERLESS_READ_ONLY: "true" }],
  ["bad timeout", { ...base, PAPERLESS_TIMEOUT_MS: "abc" }],
  ["negative retries", { ...base, PAPERLESS_MAX_RETRIES: "-1" }],
  ["bad transport", { ...base, MCP_TRANSPORT: "carrier-pigeon" }],
  ["http without allowed hosts", { ...base, MCP_TRANSPORT: "http" }, "http"],
  [
    "oauth without state key",
    { ...base, MCP_TRANSPORT: "http", MCP_OAUTH_ISSUER: "https://idp.example" },
    "http",
  ],
  ["oauth issuer on stdio", { ...base, MCP_OAUTH_ISSUER: "https://idp.example" }],
  ["embeddings openai without key", { ...base, EMBEDDINGS_ENABLED: "true" }],
  [
    "embeddings unknown provider",
    { ...base, EMBEDDINGS_ENABLED: "true", EMBEDDING_PROVIDER: "bogus" },
  ],
  ["embeddings ollama", { ...base, EMBEDDINGS_ENABLED: "true", EMBEDDING_PROVIDER: "ollama" }],
  ["search toolset without embeddings", { ...base, PAPERLESS_TOOLSETS: "core,search" }],
  [
    "bad embedding dimensions",
    {
      ...base,
      EMBEDDINGS_ENABLED: "true",
      EMBEDDING_PROVIDER: "ollama",
      EMBEDDING_DIMENSIONS: "x",
    },
  ],
];

export const cases = [];

export async function suite(h, module) {
  for (const [name, env, transport] of CASES) {
    if (h.only && !name.includes(h.only)) continue;
    const out = {};
    for (const impl of ["node", "rust"]) {
      const r = await runToExit(impl, env, { transport: transport ?? "stdio", wait: 3000 });
      out[impl] = { code: r.code ?? (r.running ? "running" : r.signal), stderr: r.stderr };
    }
    const a = h.normalize(out.node);
    const b = h.normalize(out.rust);
    if (h.same(a, b)) h.record(module, name, "pass");
    else h.record(module, name, "fail", h.diff(a, b));
  }
}
