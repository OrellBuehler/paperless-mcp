import { J, MALFORMED_LISTS, NOT_FOUND, doc, page, resource } from "./cases.mjs";

const lists = [
  [
    "tags",
    "/api/tags/",
    {
      id: 1,
      name: "T",
      color: "#fff",
      is_inbox_tag: false,
      parent: null,
      document_count: 3,
      slug: "t",
      match: "x",
    },
  ],
  [
    "correspondents",
    "/api/correspondents/",
    { id: 2, name: "C", document_count: 1, last_correspondence: "2025-01-01", slug: "c" },
  ],
  ["document-types", "/api/document_types/", { id: 3, name: "D", document_count: 0, owner: 1 }],
  [
    "storage-paths",
    "/api/storage_paths/",
    { id: 4, name: "S", path: "{{ title }}", document_count: 2, slug: "s" },
  ],
  [
    "custom-fields",
    "/api/custom_fields/",
    {
      id: 5,
      name: "F",
      data_type: "select",
      extra_data: { select_options: [{ label: "a" }] },
      document_count: 1,
    },
  ],
  [
    "saved-views",
    "/api/saved_views/",
    {
      id: 6,
      name: "V",
      filter_rules: [{ rule_type: 0, value: "x" }],
      sort_field: "created",
      sort_reverse: true,
      owner: 1,
    },
  ],
];

export const cases = [
  ...lists.flatMap(([name, path, item]) => [
    resource(`paperless://${name}`, {
      [`GET ${path}?page=1&page_size=100`]: page([item, { id: 9 }]),
    }),
    resource(
      `paperless://${name}`,
      { [`GET ${path}?page=1&page_size=100`]: { status: 500, text: "boom" } },
      { label: "upstream error" },
    ),
    ...MALFORMED_LISTS.map(([label, reply]) =>
      resource(
        `paperless://${name}`,
        { [`GET ${path}?page=1&page_size=100`]: reply },
        { label: `malformed list: ${label}` },
      ),
    ),
  ]),
  resource(
    "paperless://tags",
    {
      "GET /api/tags/?page=1&page_size=100": J({ results: [{ id: 1, name: "a" }], next: "x" }),
      "GET /api/tags/?page=2&page_size=100": page([{ id: 2, name: "b" }]),
    },
    { label: "two pages" },
  ),
  resource("paperless://documents/5", { "GET /api/documents/5/": J(doc(5)) }),
  resource(
    "paperless://documents/5",
    { "GET /api/documents/5/": J(doc(5, { content: "é".repeat(20001) })) },
    { label: "content truncated" },
  ),
  resource(
    "paperless://documents/5",
    { "GET /api/documents/5/": J(doc(5, { content: "x".repeat(20000) })) },
    { label: "content at the limit" },
  ),
  resource(
    "paperless://documents/5",
    { "GET /api/documents/5/": J(doc(5, { content: "😀".repeat(10001) })) },
    { label: "utf-16 length decides" },
  ),
  resource(
    "paperless://documents/5",
    { "GET /api/documents/5/": NOT_FOUND },
    { label: "not found" },
  ),
  resource("paperless://documents/abc", {}, { label: "invalid id" }),
  resource("paperless://documents/12abc", {}, { label: "invalid id with digits" }),
  resource("paperless://documents/", {}, { label: "empty id" }),
  resource("paperless://documents/1/2", {}, { label: "too many segments" }),
  resource(
    "paperless://documents/%35",
    { "GET /api/documents/5/": J(doc(5)) },
    { label: "percent-encoded id" },
  ),
  resource("paperless://nothing", {}, { label: "unknown resource" }),
  resource("http://example.com/x", {}, { label: "foreign scheme" }),
  resource("not a uri", {}, { label: "invalid uri" }),
  resource(
    "PAPERLESS://tags",
    { "GET /api/tags/?page=1&page_size=100": page([]) },
    { label: "scheme case" },
  ),
  { name: "resources/read without uri", method: "resources/read", params: {} },
  { name: "resources/read with a numeric uri", method: "resources/read", params: { uri: 5 } },
  { name: "resources/read without params", method: "resources/read" },

  { name: "resources/list", method: "resources/list", params: {} },
  { name: "resources/templates/list", method: "resources/templates/list", params: {} },
];
