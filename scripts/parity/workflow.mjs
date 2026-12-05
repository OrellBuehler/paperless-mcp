import { J, MALFORMED_LISTS, NOT_FOUND, doc, page, tool } from "./cases.mjs";

const suggestions = {
  correspondents: [3, 4],
  document_types: [2],
  tags: [5, 6, 1],
  storage_paths: [9],
  dates: ["2025-01-02"],
};
const none = { correspondents: [], document_types: [], tags: [], storage_paths: [], dates: [] };
const base = "/api/documents/7";
const classify = (args, sug, extra = {}, patch = J({ id: 7, title: "Patched", content: "text" })) =>
  tool(
    "auto_classify_document",
    args,
    {
      [`GET ${base}/suggestions/`]: sug,
      [`GET ${base}/`]: J(doc(7, { tags: [1, 2] })),
      [`PATCH ${base}/`]: patch,
    },
    { unordered: true, ...extra },
  );

const inbox = (limit) => `GET /api/documents/?is_in_inbox=true&page_size=${limit}`;
const inboxDocs = [
  doc(1, { correspondent: 4, document_type: 2, tags: [1], storage_path: 8 }),
  doc(2),
  doc(3, { tags: [7, 8] }),
];

const search = (q, p) => `GET /api/documents/?query=${q}&fields=id%2Ctitle&page=${p}&page_size=100`;
const found = (...ids) => ids.map((id) => ({ id, title: `Doc ${id}` }));
const bulk = "POST /api/documents/bulk_edit/";

export const cases = [
  classify({ id: 7 }, J(suggestions), { label: "applies everything" }),
  classify({ id: 7, apply_correspondent: false, apply_document_type: false }, J(suggestions), {
    label: "tags and storage path only",
  }),
  classify({ id: 7, apply_tags: false, apply_storage_path: false }, J(suggestions), {
    label: "correspondent and type only",
  }),
  classify(
    {
      id: 7,
      apply_correspondent: true,
      apply_document_type: true,
      apply_tags: true,
      apply_storage_path: true,
    },
    J(suggestions),
    { label: "explicit trues" },
  ),
  classify(
    {
      id: 7,
      apply_correspondent: false,
      apply_document_type: false,
      apply_tags: false,
      apply_storage_path: false,
    },
    J(suggestions),
    { label: "everything switched off" },
  ),
  classify({ id: 7 }, J(none), { label: "no suggestions" }),
  classify({ id: 7 }, J({}), { label: "empty suggestion object" }),
  classify({ id: 7 }, J({ correspondents: [3], dates: [] }), { label: "partial suggestions" }),
  classify({ id: 7 }, J({ tags: [1, 2, 2, 3] }), { label: "tags are merged without duplicates" }),
  classify({ id: 7 }, J({ tags: [2.0, 1.5] }), { label: "numeric tags compare by value" }),
  ...[
    ["string", "ab"],
    ["number", 5],
    ["object", { a: 1 }],
    ["boolean", true],
    ["null", null],
    ["empty string", ""],
  ].map(([label, tags]) =>
    tool(
      "auto_classify_document",
      { id: 7 },
      {
        [`GET ${base}/suggestions/`]: J({ tags: [9] }),
        [`GET ${base}/`]: J(doc(7, { tags })),
        [`PATCH ${base}/`]: J({ id: 7 }),
      },
      { unordered: true, label: `document tags are a ${label}` },
    ),
  ),
  ...[
    ["string", "ab"],
    ["object with a length", { length: 1 }],
    ["object", { a: 1 }],
    ["boolean", true],
    ["number", 3],
  ].map(([label, tags]) =>
    tool(
      "auto_classify_document",
      { id: 7 },
      {
        [`GET ${base}/suggestions/`]: J({ tags }),
        [`GET ${base}/`]: J(doc(7, { tags: [1] })),
        [`PATCH ${base}/`]: J({ id: 7 }),
      },
      { unordered: true, label: `suggested tags are a ${label}` },
    ),
  ),
  classify({ id: 7 }, J({ correspondents: "abc", tags: 5 }), { label: "odd suggestion types" }),
  classify({ id: 7 }, J({ correspondents: null, tags: null }), { label: "null suggestion lists" }),
  classify({ id: 7 }, J(null), { label: "null suggestions" }),
  classify({ id: 7 }, J("text"), { label: "string suggestions" }),
  classify(
    { id: 7 },
    J(suggestions),
    { label: "update rejected" },
    {
      status: 400,
      statusText: "Bad Request",
      json: { tags: ["Invalid pk"] },
    },
  ),
  classify({ id: 7 }, J(suggestions), { label: "update returns text" }, J("done")),
  tool(
    "auto_classify_document",
    { id: 7 },
    { [`GET ${base}/suggestions/`]: NOT_FOUND, [`GET ${base}/`]: J(doc(7)) },
    { unordered: true, label: "suggestions not found" },
  ),
  tool(
    "auto_classify_document",
    { id: 7 },
    {
      [`GET ${base}/suggestions/`]: J(suggestions),
      [`GET ${base}/`]: { status: 500, statusText: "Internal Server Error", text: "boom" },
    },
    { unordered: true, label: "document fetch fails" },
  ),
  tool(
    "auto_classify_document",
    { id: 7 },
    {
      [`GET ${base}/suggestions/`]: J(suggestions),
      [`GET ${base}/`]: J(doc(7, { tags: undefined })),
    },
    { unordered: true, label: "document without tags" },
  ),
  tool(
    "auto_classify_document",
    { id: 7 },
    { [`GET ${base}/suggestions/`]: J(suggestions), [`GET ${base}/`]: J(null) },
    { unordered: true, label: "null document" },
  ),
  tool(
    "auto_classify_document",
    { id: 7, apply_tags: false },
    {
      [`GET ${base}/suggestions/`]: J(suggestions),
      [`GET ${base}/`]: J(null),
      [`PATCH ${base}/`]: J({ id: 7 }),
    },
    { unordered: true, label: "null document is not read without tags" },
  ),
  tool(
    "auto_classify_document",
    { id: 7 },
    {
      [`GET ${base}/suggestions/`]: { destroy: true },
      [`GET ${base}/`]: J(doc(7)),
    },
    { unordered: true, label: "connection reset" },
  ),
  tool(
    "auto_classify_document",
    { id: 7.5 },
    {
      "GET /api/documents/7.5/suggestions/": J(suggestions),
      "GET /api/documents/7.5/": J(doc(7, { tags: [] })),
      "PATCH /api/documents/7.5/": J({ id: 7 }),
    },
    { unordered: true, label: "fractional id" },
  ),

  tool(
    "process_inbox",
    {},
    {
      [inbox(20)]: page(inboxDocs, { count: 12 }),
      "GET /api/documents/1/suggestions/": J(suggestions),
      "GET /api/documents/2/suggestions/": J(none),
      "GET /api/documents/3/suggestions/": J({ tags: [4] }),
    },
    { label: "default limit" },
  ),
  tool(
    "process_inbox",
    { limit: 3 },
    {
      [inbox(3)]: page(inboxDocs),
      "GET /api/documents/1/suggestions/": J(suggestions),
      "GET /api/documents/2/suggestions/": J({}),
      "GET /api/documents/3/suggestions/": J(suggestions),
    },
    { label: "explicit limit" },
  ),
  tool("process_inbox", { limit: 0 }, { [inbox(20)]: page([]) }, { label: "limit 0 means 20" }),
  tool("process_inbox", { limit: 2.5 }, { [inbox(2.5)]: page([]) }, { label: "fractional limit" }),
  tool("process_inbox", { limit: -4 }, { [inbox(-4)]: page([]) }, { label: "negative limit" }),
  tool("process_inbox", { limit: 1e21 }, { [inbox("1e%2B21")]: page([]) }, { label: "huge limit" }),
  tool("process_inbox", {}, { [inbox(20)]: page([]) }, { label: "empty inbox" }),
  tool(
    "process_inbox",
    {},
    {
      [inbox(20)]: page(inboxDocs),
      "GET /api/documents/1/suggestions/": NOT_FOUND,
      "GET /api/documents/2/suggestions/": J(suggestions),
      "GET /api/documents/3/suggestions/": {
        status: 500,
        statusText: "Internal Server Error",
        text: "boom",
      },
    },
    { label: "suggestion errors are reported per document" },
  ),
  tool(
    "process_inbox",
    {},
    {
      [inbox(20)]: page([doc(1), doc(2)]),
      "GET /api/documents/1/suggestions/": J(null),
      "GET /api/documents/2/suggestions/": J("text"),
    },
    { label: "null and string suggestions" },
  ),
  tool(
    "process_inbox",
    {},
    {
      [inbox(20)]: page([doc(1)]),
      "GET /api/documents/1/suggestions/": J({
        correspondents: null,
        tags: null,
        storage_paths: {},
      }),
    },
    { label: "null and odd suggestion lists" },
  ),
  tool(
    "process_inbox",
    {},
    {
      [inbox(20)]: page([{ id: 4 }, { id: 5, title: "Only title" }]),
      "GET /api/documents/4/suggestions/": J(suggestions),
      "GET /api/documents/5/suggestions/": { destroy: true },
    },
    { label: "documents with missing fields" },
  ),
  tool(
    "process_inbox",
    {},
    { [inbox(20)]: J({ results: [] }) },
    { label: "no count in the reply" },
  ),
  tool("process_inbox", {}, { [inbox(20)]: J({ count: 1 }) }, { label: "no results in the reply" }),
  ...MALFORMED_LISTS.map(([label, reply]) =>
    tool("process_inbox", {}, { [inbox(20)]: reply }, { label: `malformed list: ${label}` }),
  ),
  tool(
    "process_inbox",
    {},
    {
      [inbox(20)]: J({ count: 2, results: "ab" }),
      "GET /api/documents/undefined/suggestions/": J(suggestions),
    },
    { label: "results is a string" },
  ),
  ...[
    ["null", null],
    ["number", 5],
    ["string", "s"],
    ["boolean", true],
    ["array", [1]],
  ].map(([label, element]) =>
    tool(
      "process_inbox",
      {},
      {
        [inbox(20)]: J({ count: 2, results: [doc(1), element] }),
        "GET /api/documents/1/suggestions/": J(suggestions),
        "GET /api/documents/undefined/suggestions/": J(suggestions),
      },
      { label: `result element is ${label}` },
    ),
  ),

  tool("process_inbox", {}, { [inbox(20)]: J([]) }, { label: "array reply" }),
  tool("process_inbox", {}, { [inbox(20)]: J(null) }, { label: "null reply" }),
  tool(
    "process_inbox",
    {},
    { [inbox(20)]: { status: 403, statusText: "Forbidden", json: { detail: "no" } } },
    { label: "listing fails" },
  ),

  tool(
    "bulk_tag_by_content",
    { query: "invoice", tag_id: 9 },
    {
      [search("invoice", 1)]: page(found(1), { next: "p2" }),
      [search("invoice", 2)]: page(found(2, 3)),
      [bulk]: J({ result: "OK" }),
    },
    { label: "tags matches across pages" },
  ),
  tool(
    "bulk_tag_by_content",
    { query: "invoice", tag_id: 9, dry_run: false },
    { [search("invoice", 1)]: page(found(7)), [bulk]: J({ result: "OK", task_id: "t-3" }) },
    { label: "queued task" },
  ),
  tool(
    "bulk_tag_by_content",
    { query: "invoice", tag_id: 9, dry_run: true },
    {
      [search("invoice", 1)]: page([{ id: 1, title: "A", content: "x", extra: 1 }], { next: "p2" }),
      [search("invoice", 2)]: page(found(2)),
    },
    { label: "dry run" },
  ),
  tool(
    "bulk_tag_by_content",
    { query: "none", tag_id: 9, dry_run: true },
    { [search("none", 1)]: page([]) },
    { label: "dry run without matches" },
  ),
  tool(
    "bulk_tag_by_content",
    { query: "none", tag_id: 9 },
    { [search("none", 1)]: page([]) },
    { label: "no matches" },
  ),
  tool(
    "bulk_tag_by_content",
    { query: "a b&c=d/é €", tag_id: 1.5 },
    {
      [search("a+b%26c%3Dd%2F%C3%A9+%E2%82%AC", 1)]: page(found(4)),
      [bulk]: J({ result: "OK" }),
    },
    { label: "query encoding and fractional tag" },
  ),
  tool(
    "bulk_tag_by_content",
    { query: "", tag_id: 2 },
    {
      "GET /api/documents/?query=&fields=id%2Ctitle&page=1&page_size=100": page(found(4)),
      [bulk]: J({}),
    },
    { label: "empty query" },
  ),
  tool(
    "bulk_tag_by_content",
    { query: "x", tag_id: 2 },
    { [search("x", 1)]: page([{ title: "no id" }, { id: 8 }]), [bulk]: J({ result: "OK" }) },
    { label: "results without ids" },
  ),
  tool(
    "bulk_tag_by_content",
    { query: "x", tag_id: 2 },
    { [search("x", 1)]: J({ count: 1 }) },
    { label: "reply without results" },
  ),
  ...MALFORMED_LISTS.map(([label, reply]) =>
    tool(
      "bulk_tag_by_content",
      { query: "x", tag_id: 2 },
      { [search("x", 1)]: reply, [bulk]: J({ result: "OK" }) },
      { label: `malformed list: ${label}` },
    ),
  ),
  tool(
    "bulk_tag_by_content",
    { query: "x", tag_id: 2 },
    {
      [search("x", 1)]: page(found(1), { next: "p2" }),
      [search("x", 2)]: { status: 500, statusText: "Internal Server Error", text: "boom" },
    },
    { label: "second page fails" },
  ),
  tool(
    "bulk_tag_by_content",
    { query: "x", tag_id: 2 },
    { [search("x", 1)]: NOT_FOUND },
    { label: "search fails" },
  ),
  tool(
    "bulk_tag_by_content",
    { query: "x", tag_id: 2 },
    {
      [search("x", 1)]: page(found(1)),
      [bulk]: { status: 400, statusText: "Bad Request", json: { parameters: ["bad tag"] } },
    },
    { label: "bulk edit fails" },
  ),
  tool(
    "bulk_tag_by_content",
    { query: "x", tag_id: 2 },
    { [search("x", 1)]: page(found(1)), [bulk]: { status: 204 } },
    { label: "bulk edit without body" },
  ),
  {
    name: "process_inbox disabled",
    method: "tools/call",
    params: { name: "process_inbox", arguments: {} },
    env: { PAPERLESS_DISABLED_TOOLS: "process_inbox" },
  },
  {
    name: "bulk_tag_by_content hidden in read-only mode",
    method: "tools/call",
    params: { name: "bulk_tag_by_content", arguments: { query: "x", tag_id: 1 } },
    env: { PAPERLESS_READ_ONLY: "true" },
  },
];

const MODES = [
  ["workflow toolset only", { PAPERLESS_TOOLSETS: "workflow" }],
  [
    "workflow toolset read-only",
    { PAPERLESS_TOOLSETS: "workflow,helpers", PAPERLESS_READ_ONLY: "true" },
  ],
  [
    "workflow tools disabled",
    { PAPERLESS_TOOLSETS: "workflow", PAPERLESS_DISABLED_TOOLS: "process_inbox,nope" },
  ],
  ["all but workflow", { PAPERLESS_TOOLSETS: "core,automation" }],
  ["default", {}],
];

const OWNED = ["auto_classify_document", "process_inbox", "bulk_tag_by_content"];

export async function suite(h, module) {
  for (const [label, env] of MODES) {
    for (const transport of h.transports) {
      const pair = await h.getPair(env, transport);
      const lists = {};
      for (const impl of ["node", "rust"]) {
        const res = await h.perform(pair[impl].rpc, { method: "tools/list", params: {} });
        lists[impl] = res.result?.tools
          ?.filter((t) => OWNED.includes(t.name))
          .map(h.stripExecution);
      }
      const tag = `${label} [${transport}]`;
      if (!lists.node || !lists.rust) h.record(module, tag, "fail", "tools/list failed");
      else if (h.same(lists.node, lists.rust)) h.record(module, tag, "pass");
      else h.record(module, tag, "fail", h.diff(lists.node, lists.rust));
    }
  }
}
