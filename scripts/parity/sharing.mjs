import { J, NOT_FOUND, page, tool } from "./cases.mjs";

const BAD_REQUEST = (json) => ({ status: 400, statusText: "Bad Request", json });
const SERVER_ERROR = { status: 500, statusText: "Internal Server Error", text: "boom" };

const link = {
  id: 4,
  slug: "abc123",
  document: 12,
  created: "2025-03-14T08:00:00Z",
  expiration: null,
  file_version: "archive",
};
const bundle = {
  id: 2,
  slug: "zip456",
  document_ids: [1, 2],
  expiration_days: 7,
  status: "ready",
};
const mailArgs = {
  addresses: "a@example.com, b@example.com",
  subject: "Hi",
  message: "See attached",
};

const TOOLS = [
  "list_share_links",
  "get_share_link",
  "get_document_share_links",
  "create_share_link",
  "list_share_link_bundles",
  "get_share_link_bundle",
  "create_share_link_bundle",
  "rebuild_share_link_bundle",
  "email_document",
  "email_documents",
];

const modes = [
  ["default", {}],
  ["read-only", { PAPERLESS_READ_ONLY: "true" }],
  ["toolset sharing", { PAPERLESS_TOOLSETS: "sharing" }],
  [
    "toolset sharing read-only",
    {
      PAPERLESS_TOOLSETS: "sharing",
      PAPERLESS_READ_ONLY: "true",
    },
  ],
  ["toolset mail hides sharing", { PAPERLESS_TOOLSETS: "mail,core" }],
  [
    "disabled sharing tools",
    {
      PAPERLESS_TOOLSETS: "sharing",
      PAPERLESS_DISABLED_TOOLS: "email_document, create_share_link,nope",
    },
  ],
];

export const cases = [
  tool("list_share_links", {}, { "GET /api/share_links/": page([link]) }),
  tool(
    "list_share_links",
    { page: 2, page_size: 5 },
    { "GET /api/share_links/?page=2&page_size=5": page([link]) },
    { label: "pagination" },
  ),
  tool(
    "list_share_links",
    { page_size: 5, page: 2 },
    { "GET /api/share_links/?page=2&page_size=5": page([]) },
    { label: "argument order is normalized" },
  ),
  tool("list_share_links", {}, { "GET /api/share_links/": page([]) }, { label: "empty" }),
  tool("list_share_links", {}, { "GET /api/share_links/": J([link]) }, { label: "bare array" }),
  tool("list_share_links", {}, { "GET /api/share_links/": SERVER_ERROR }, { label: "500" }),
  tool(
    "list_share_links",
    {},
    { "GET /api/share_links/": { destroy: true } },
    { label: "connection reset" },
  ),
  tool(
    "list_share_links",
    {},
    { "GET /api/share_links/": { text: "<html>" } },
    { label: "non-JSON body" },
  ),

  tool("get_share_link", { id: 4 }, { "GET /api/share_links/4/": J(link) }),
  tool(
    "get_share_link",
    { id: 99 },
    { "GET /api/share_links/99/": NOT_FOUND },
    { label: "not found" },
  ),
  tool(
    "get_share_link",
    { id: 0.5 },
    { "GET /api/share_links/0.5/": NOT_FOUND },
    { label: "fractional id" },
  ),
  tool(
    "get_share_link",
    { id: 4 },
    { "GET /api/share_links/4/": { status: 204 } },
    { label: "204" },
  ),

  tool(
    "get_document_share_links",
    { id: 12 },
    {
      "GET /api/documents/12/share_links/": J([link]),
    },
  ),
  tool(
    "get_document_share_links",
    { id: 12 },
    { "GET /api/documents/12/share_links/": J([]) },
    { label: "none" },
  ),
  tool(
    "get_document_share_links",
    { id: 99 },
    { "GET /api/documents/99/share_links/": NOT_FOUND },
    { label: "not found" },
  ),
  tool(
    "get_document_share_links",
    { id: 12 },
    { "GET /api/documents/12/share_links/": SERVER_ERROR },
    { label: "500" },
  ),

  tool(
    "create_share_link",
    { document: 12 },
    {
      "POST /api/share_links/": J(link, { status: 201 }),
    },
  ),
  tool(
    "create_share_link",
    { document: 12, file_version: "original" },
    { "POST /api/share_links/": J({ ...link, file_version: "original" }, { status: 201 }) },
    { label: "original" },
  ),
  tool(
    "create_share_link",
    { document: 12, file_version: "archive", expiration: "2026-01-01T00:00:00Z" },
    { "POST /api/share_links/": J(link, { status: 201 }) },
    { label: "archive with expiration" },
  ),
  tool(
    "create_share_link",
    { document: 12, expiration: null },
    { "POST /api/share_links/": J(link, { status: 201 }) },
    { label: "null expiration" },
  ),
  tool(
    "create_share_link",
    { file_version: "original", expiration: "x", document: 12 },
    { "POST /api/share_links/": J(link, { status: 201 }) },
    { label: "argument order is normalized" },
  ),
  tool(
    "create_share_link",
    { document: 12, expiration: "" },
    { "POST /api/share_links/": J(link, { status: 201 }) },
    { label: "empty expiration" },
  ),
  tool(
    "create_share_link",
    { document: 12, file_version: "zip" },
    {},
    { label: "validation: file_version enum" },
  ),
  tool(
    "create_share_link",
    { document: 99 },
    {
      "POST /api/share_links/": BAD_REQUEST({
        document: ['Invalid pk "99" - object does not exist.'],
      }),
    },
    { label: "upstream 400" },
  ),
  tool(
    "create_share_link",
    { document: 12 },
    { "POST /api/share_links/": SERVER_ERROR },
    { label: "upstream 500" },
  ),
  tool(
    "create_share_link",
    { document: 12 },
    { "POST /api/share_links/": { destroy: true } },
    { label: "connection reset" },
  ),

  tool("list_share_link_bundles", {}, { "GET /api/share_link_bundles/": page([bundle]) }),
  tool(
    "list_share_link_bundles",
    { page: 1, page_size: 50 },
    { "GET /api/share_link_bundles/?page=1&page_size=50": page([bundle]) },
    { label: "pagination" },
  ),
  tool(
    "list_share_link_bundles",
    {},
    { "GET /api/share_link_bundles/": NOT_FOUND },
    { label: "unsupported on 2.x" },
  ),

  tool("get_share_link_bundle", { id: 2 }, { "GET /api/share_link_bundles/2/": J(bundle) }),
  tool(
    "get_share_link_bundle",
    { id: 99 },
    { "GET /api/share_link_bundles/99/": NOT_FOUND },
    { label: "not found" },
  ),

  tool(
    "create_share_link_bundle",
    { document_ids: [1, 2] },
    {
      "POST /api/share_link_bundles/": J(bundle, { status: 201 }),
    },
  ),
  tool(
    "create_share_link_bundle",
    { document_ids: [1, 2, 3], expiration_days: 30 },
    { "POST /api/share_link_bundles/": J(bundle, { status: 201 }) },
    { label: "with expiration days" },
  ),
  tool(
    "create_share_link_bundle",
    { expiration_days: null, document_ids: [5] },
    { "POST /api/share_link_bundles/": J(bundle, { status: 201 }) },
    { label: "null expiration, argument order is normalized" },
  ),
  tool(
    "create_share_link_bundle",
    { document_ids: [] },
    {
      "POST /api/share_link_bundles/": BAD_REQUEST({
        document_ids: ["This list may not be empty."],
      }),
    },
    { label: "empty list, upstream 400" },
  ),
  tool(
    "create_share_link_bundle",
    { document_ids: [1], expiration_days: 0.5 },
    { "POST /api/share_link_bundles/": J(bundle, { status: 201 }) },
    { label: "fractional days" },
  ),
  tool(
    "create_share_link_bundle",
    { document_ids: [1] },
    { "POST /api/share_link_bundles/": NOT_FOUND },
    { label: "unsupported on 2.x" },
  ),
  tool(
    "create_share_link_bundle",
    { document_ids: [1, "a"] },
    {},
    { label: "validation: id item type" },
  ),

  tool(
    "rebuild_share_link_bundle",
    { id: 2 },
    {
      "POST /api/share_link_bundles/2/rebuild/": J(bundle),
    },
  ),
  tool(
    "rebuild_share_link_bundle",
    { id: 2 },
    { "POST /api/share_link_bundles/2/rebuild/": { status: 204 } },
    { label: "204" },
  ),
  tool(
    "rebuild_share_link_bundle",
    { id: 99 },
    { "POST /api/share_link_bundles/99/rebuild/": NOT_FOUND },
    { label: "not found" },
  ),
  tool(
    "rebuild_share_link_bundle",
    { id: 2 },
    { "POST /api/share_link_bundles/2/rebuild/": SERVER_ERROR },
    { label: "500" },
  ),

  tool(
    "email_document",
    { id: 42, ...mailArgs },
    {
      "POST /api/documents/42/email/": J({ message: "Email sent" }),
    },
  ),
  tool(
    "email_document",
    { id: 42, ...mailArgs, use_archive_version: true },
    { "POST /api/documents/42/email/": J({ message: "Email sent" }) },
    { label: "archive version" },
  ),
  tool(
    "email_document",
    { id: 42, ...mailArgs, use_archive_version: false },
    { "POST /api/documents/42/email/": J({ message: "Email sent" }) },
    { label: "original version" },
  ),
  tool(
    "email_document",
    { use_archive_version: true, message: "m", subject: "s", addresses: "a@b.c", id: 42 },
    { "POST /api/documents/42/email/": J({ message: "Email sent" }) },
    { label: "argument order is normalized" },
  ),
  tool(
    "email_document",
    { id: 42, addresses: "", subject: "", message: "" },
    { "POST /api/documents/42/email/": BAD_REQUEST(["Invalid email address."]) },
    { label: "empty strings, upstream 400" },
  ),
  tool(
    "email_document",
    {
      id: 42,
      addresses: "a@b.c",
      subject: 'Grüsse \u{1F4E7} "q"',
      message: "line1\nline2\t</script>",
    },
    { "POST /api/documents/42/email/": J({ message: "Email sent" }) },
    { label: "unicode and escapes" },
  ),
  tool(
    "email_document",
    { id: 99, ...mailArgs },
    { "POST /api/documents/99/email/": NOT_FOUND },
    { label: "not found" },
  ),
  tool(
    "email_document",
    { id: 42, ...mailArgs },
    { "POST /api/documents/42/email/": SERVER_ERROR },
    { label: "mail server failure" },
  ),
  tool(
    "email_document",
    { id: 42, ...mailArgs },
    { "POST /api/documents/42/email/": { status: 204 } },
    { label: "204" },
  ),
  tool(
    "email_document",
    { id: 42, ...mailArgs },
    { "POST /api/documents/42/email/": { text: "ok" } },
    { label: "non-JSON reply" },
  ),
  tool(
    "email_document",
    { id: 42, ...mailArgs },
    { "POST /api/documents/42/email/": { destroy: true } },
    { label: "connection reset" },
  ),

  tool(
    "email_documents",
    { documents: [1, 2], ...mailArgs },
    {
      "POST /api/documents/email/": J({ message: "Email sent" }),
    },
  ),
  tool(
    "email_documents",
    { documents: [3], ...mailArgs, use_archive_version: true },
    { "POST /api/documents/email/": J({ message: "Email sent" }) },
    { label: "archive version" },
  ),
  tool(
    "email_documents",
    { use_archive_version: false, message: "m", subject: "s", addresses: "a@b.c", documents: [1] },
    { "POST /api/documents/email/": J({ message: "Email sent" }) },
    { label: "argument order is normalized" },
  ),
  tool(
    "email_documents",
    { documents: [], ...mailArgs },
    { "POST /api/documents/email/": BAD_REQUEST({ documents: ["This list may not be empty."] }) },
    { label: "empty list, upstream 400" },
  ),
  tool(
    "email_documents",
    { documents: [1, 2], ...mailArgs },
    { "POST /api/documents/email/": SERVER_ERROR },
    { label: "mail server failure" },
  ),
  tool(
    "email_documents",
    { documents: [1, 2], ...mailArgs },
    { "POST /api/documents/email/": { status: 204 } },
    { label: "204" },
  ),
  tool(
    "email_documents",
    { documents: [1, "x"], ...mailArgs },
    {},
    { label: "validation: document item type" },
  ),

  {
    name: "read-only mode rejects write tools",
    env: { PAPERLESS_TOOLSETS: "sharing", PAPERLESS_READ_ONLY: "true" },
    steps: [
      { method: "tools/call", params: { name: "create_share_link", arguments: { document: 1 } } },
      {
        method: "tools/call",
        params: { name: "email_document", arguments: { id: 1, ...mailArgs } },
      },
      {
        method: "tools/call",
        params: { name: "email_documents", arguments: { documents: [1], ...mailArgs } },
      },
      { method: "tools/call", params: { name: "rebuild_share_link_bundle", arguments: { id: 1 } } },
      { method: "tools/call", params: { name: "get_share_link", arguments: { id: 4 } } },
    ],
    routes: { "GET /api/share_links/4/": J(link) },
  },
  {
    name: "disabled tool is rejected, others work",
    env: { PAPERLESS_TOOLSETS: "sharing", PAPERLESS_DISABLED_TOOLS: "email_documents" },
    steps: [
      {
        method: "tools/call",
        params: { name: "email_documents", arguments: { documents: [1], ...mailArgs } },
      },
      { method: "tools/call", params: { name: "get_share_link", arguments: { id: 4 } } },
    ],
    routes: { "GET /api/share_links/4/": J(link) },
  },
  {
    name: "sharing tools work with a toolset of their own",
    env: { PAPERLESS_TOOLSETS: "sharing" },
    steps: [
      { tool: "list_share_links", args: {} },
      { tool: "email_document", args: { id: 42, ...mailArgs } },
    ],
    routes: {
      "GET /api/share_links/": page([link]),
      "POST /api/documents/42/email/": J({ message: "Email sent" }),
    },
  },
];

export async function suite(h, module) {
  const own = new Set(TOOLS);
  for (const [name, env] of modes) {
    for (const transport of h.transports) {
      const label = `tools/list: ${name} [${transport}]`;
      if (h.only && !label.includes(h.only)) continue;
      let pair;
      try {
        pair = await h.getPair(env, transport);
      } catch (e) {
        h.record(module, label, "fail", `could not start: ${e.message}`);
        continue;
      }
      const lists = {};
      for (const impl of ["node", "rust"]) {
        const res = await pair[impl].rpc.request("tools/list", {});
        lists[impl] = (res.result?.tools ?? [])
          .filter((t) => own.has(t.name))
          .map(h.stripExecution);
      }
      if (h.same(lists.node, lists.rust)) h.record(module, label, "pass");
      else h.record(module, label, "fail", h.diff(lists.node, lists.rust));
    }
  }
}
