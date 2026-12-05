import { J, MALFORMED_LISTS, doc, page, tool } from "./cases.mjs";

const env = {
  EMBEDDINGS_ENABLED: "true",
  EMBEDDING_PROVIDER: "ollama",
  OLLAMA_URL: "${MOCK}",
  EMBEDDING_MODEL: "test-model",
  EMBEDDING_DIMENSIONS: "4",
};

function vectorFor(text) {
  let a = 1;
  let b = 2;
  let c = 3;
  let d = 4;
  for (const [i, ch] of [...text].entries()) {
    const code = ch.codePointAt(0);
    if (i % 4 === 0) a += code;
    if (i % 4 === 1) b += code;
    if (i % 4 === 2) c += code;
    if (i % 4 === 3) d += code;
  }
  const n = Math.hypot(a, b, c, d);
  return [a / n, b / n, c / n, d / n];
}

const ollama = {
  "POST /api/embed": (req, body) => {
    const { input } = JSON.parse(body.toString());
    return J({ embeddings: input.map(vectorFor) });
  },
};

const docs = [
  doc(1, { title: "Rent contract", content: "Monthly rent for the flat" }),
  doc(2, { title: "Tax", content: "Steuererklärung 2024" }),
  doc(3, { title: "Empty", content: "" }),
  doc(4, { title: "Long", content: "x".repeat(9000) }),
];
const list = { "GET /api/documents/?page=1&page_size=100": page(docs) };
const detail = { "GET /api/documents/3/": J(doc(3, { content: "filled in on detail" })) };
const search = (ids, results) => ({
  [`GET /api/documents/?id__in=${ids.join("%2C")}&page_size=${ids.length}`]: page(
    results.map((id) => doc(id)),
  ),
});

export const cases = [
  tool("embedding_status", {}, { ...ollama }, { env, label: "empty database", fresh: true }),
  {
    name: "sync, status and search flow",
    env,
    fresh: true,
    steps: [
      { tool: "embedding_status", args: {} },
      { tool: "sync_embeddings", args: {} },
      { tool: "embedding_status", args: {} },
      { tool: "sync_embeddings", args: {} },
      { tool: "sync_embeddings", args: { force: true } },
      { tool: "semantic_search", args: { query: "rent for the flat" } },
      { tool: "semantic_search", args: { query: "rent", limit: 1 } },
      { tool: "semantic_search", args: { query: "tax" } },
    ],
    routes: [
      ...Object.entries({ ...ollama, ...list, ...detail }),
      [
        /^GET \/api\/documents\/\?id__in=/,
        (req) => {
          const ids = new URL(req.url, "http://x").searchParams
            .get("id__in")
            .split(",")
            .map(Number);
          return page(ids.filter((id) => id !== 2).map((id) => doc(id)));
        },
      ],
    ],
    transports: ["stdio"],
  },
  {
    name: "removed documents are dropped from the index",
    env,
    fresh: true,
    steps: [
      { tool: "sync_embeddings", args: {} },
      { tool: "sync_embeddings", args: {} },
      { tool: "embedding_status", args: {} },
    ],
    routes: [
      ...Object.entries(ollama),
      ["GET /api/documents/?page=1&page_size=100", [page(docs), page([docs[0]])]],
      ...Object.entries(detail),
    ],
    transports: ["stdio"],
  },
  tool(
    "sync_embeddings",
    {},
    {
      ...ollama,
      "GET /api/documents/?page=1&page_size=100": page(docs),
      ...detail,
      "POST /api/embed": { status: 500, text: "model not found" },
    },
    { env, label: "embedding provider error", fresh: true, transports: ["stdio"] },
  ),
  tool(
    "sync_embeddings",
    {},
    {
      ...ollama,
      "GET /api/documents/?page=1&page_size=100": page(docs),
      "GET /api/documents/3/": { status: 500, text: "x" },
    },
    { env, label: "detail fetch error", fresh: true, transports: ["stdio"] },
  ),
  tool(
    "sync_embeddings",
    {},
    { "GET /api/documents/?page=1&page_size=100": { status: 500, text: "x" } },
    { env, label: "listing error", fresh: true, transports: ["stdio"] },
  ),
  ...MALFORMED_LISTS.map(([label, reply]) =>
    tool(
      "sync_embeddings",
      {},
      { ...ollama, "GET /api/documents/?page=1&page_size=100": reply },
      { env, label: `malformed list: ${label}`, fresh: true, transports: ["stdio"] },
    ),
  ),
  tool(
    "semantic_search",
    { query: "anything" },
    { "POST /api/embed": { status: 500, text: "down" } },
    { env, label: "provider error", fresh: true, transports: ["stdio"] },
  ),
  tool(
    "semantic_search",
    { query: "anything" },
    { "POST /api/embed": J({ embeddings: [[1, 2]] }) },
    { env, label: "wrong dimension", fresh: true, transports: ["stdio"] },
  ),
  tool(
    "semantic_search",
    { query: "anything" },
    { "POST /api/embed": { delay: 600, json: { embeddings: [[1, 2, 3, 4]] } } },
    {
      env: { ...env, EMBEDDING_TIMEOUT_MS: "100" },
      label: "provider timeout",
      fresh: true,
      transports: ["stdio"],
    },
  ),
  tool(
    "semantic_search",
    { query: "anything" },
    { ...ollama },
    { env, label: "empty index", fresh: true, transports: ["stdio"] },
  ),
  tool(
    "sync_embeddings",
    { force: "yes" },
    {},
    { env, label: "validation", transports: ["stdio"] },
  ),
];

export const unused = [search];

export async function suite(h, module) {
  const { Process } = await import("./lib.mjs");
  const { mkdtempSync, rmSync, existsSync } = await import("node:fs");
  const { tmpdir } = await import("node:os");
  const { join } = await import("node:path");
  const routes = [
    ...Object.entries({ ...ollama, ...list, ...detail }),
    [
      /^GET \/api\/documents\/\?id__in=/,
      (req) => {
        const ids = new URL(req.url, "http://x").searchParams.get("id__in").split(",").map(Number);
        return page(ids.map((id) => doc(id)));
      },
    ],
  ];
  const call = async (p, name, args) => {
    const res = await p.rpc.request("tools/call", { name, arguments: args });
    return res.result?.content?.[0]?.text ?? res;
  };
  for (const [writer, reader] of [
    ["node", "rust"],
    ["rust", "node"],
  ]) {
    const label = `vectors.db written by ${writer} is read by ${reader}`;
    if (h.only && !label.includes(h.only)) continue;
    const dir = mkdtempSync(join(tmpdir(), "parity-vectors-"));
    try {
      const expandedEnv = Object.fromEntries(
        Object.entries({ ...env, PAPERLESS_MCP_DATA: dir }).map(([k, v]) => [
          k,
          String(v).replace("${MOCK}", h.mock.url),
        ]),
      );
      const queries = ["rent for the flat", "tax", "Steuererklärung"];
      const run = async (impl, sync) => {
        h.mock.reset(routes);
        const p = await new Process(
          impl,
          { PAPERLESS_URL: h.mock.url, ...expandedEnv },
          "stdio",
          "admin",
        ).start();
        const out = { status: await call(p, "embedding_status", {}) };
        if (sync) out.sync = await call(p, "sync_embeddings", {});
        out.search = [];
        for (const query of queries) out.search.push(await call(p, "semantic_search", { query }));
        await p.stop();
        return out;
      };
      const written = await run(writer, true);
      const reread = await run(reader, false);
      const own = await run(writer, false);
      const a = h.normalize({ status: own.status, search: own.search });
      const b = h.normalize({ status: reread.status, search: reread.search });
      if (existsSync(join(dir, "vectors.db")) && h.same(a, b) && written.sync)
        h.record(module, label, "pass");
      else h.record(module, label, "fail", h.diff(a, b));
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }
}
