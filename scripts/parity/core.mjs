import { J, NOT_FOUND, doc, page, tempFile, tool } from "./cases.mjs";

const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAQ3TZDQAAAABJRU5ErkJggg==",
  "base64",
);
const PDF = Buffer.from("%PDF-1.4\n1 0 obj<<>>endobj\ntrailer<<>>\n%%EOF\n");

function crud(singular, plural, create, update) {
  const base = `/api/${plural}/`;
  const item = { id: 3, name: "Example", ...create };
  return [
    tool(`list_${plural}`, {}, { [`GET ${base}`]: page([item]) }),
    tool(
      `list_${plural}`,
      { page: 2, page_size: 5, name__icontains: "a b&c", ordering: "-name" },
      {
        [`GET ${base}?page=2&page_size=5&name__icontains=a+b%26c&ordering=-name`]: page([item]),
      },
      { label: "filters" },
    ),
    tool(`get_${singular}`, { id: 3 }, { [`GET ${base}3/`]: J(item) }),
    tool(`get_${singular}`, { id: 99 }, { [`GET ${base}99/`]: NOT_FOUND }, { label: "not found" }),
    tool(`create_${singular}`, create, { [`POST ${base}`]: J(item, { status: 201 }) }),
    tool(
      `create_${singular}`,
      create,
      {
        [`POST ${base}`]: {
          status: 400,
          statusText: "Bad Request",
          json: { name: ["This field is required."] },
        },
      },
      { label: "upstream 400" },
    ),
    tool(
      `update_${singular}`,
      { id: 3, ...update },
      { [`PATCH ${base}3/`]: J({ ...item, ...update }) },
    ),
    tool(
      `update_${singular}`,
      {
        id: 3,
        ...update,
        owner: null,
        set_permissions: { view: { users: [1], groups: [] }, change: { users: [2] } },
      },
      { [`PATCH ${base}3/`]: J(item) },
      { label: "owner and permissions" },
    ),
    tool(
      `update_${singular}`,
      { set_permissions: { change: { groups: [4] } }, owner: 5, id: 3 },
      { [`PATCH ${base}3/`]: J(item) },
      { label: "argument order is normalized" },
    ),
    ...(singular === "custom_field" || singular === "saved_view"
      ? []
      : [
          tool(`delete_${singular}`, { id: 3 }, { [`DELETE ${base}3/`]: { status: 204 } }),
          tool(
            `delete_${singular}`,
            { id: 4 },
            { [`DELETE ${base}4/`]: NOT_FOUND },
            { label: "not found" },
          ),
        ]),
  ];
}

const taxonomyArgs = { name: "Acme", match: "acme", matching_algorithm: 1, is_insensitive: true };

export const cases = [
  tool(
    "get_status",
    {},
    { "GET /api/status/": J({ pngx_version: "3.0.0", database: { status: "OK" } }) },
  ),
  tool(
    "get_statistics",
    {},
    { "GET /api/statistics/": J({ documents_total: 3, documents_inbox: 1 }) },
  ),
  tool(
    "get_statistics",
    {},
    { "GET /api/statistics/": { status: 500, statusText: "Internal Server Error", text: "boom" } },
    { label: "server error" },
  ),
  tool(
    "get_statistics",
    {},
    { "GET /api/statistics/": { destroy: true } },
    { label: "connection reset" },
  ),
  tool("get_next_asn", {}, { "GET /api/documents/next_asn/": J(17) }),
  tool(
    "list_tasks",
    {},
    { "GET /api/tasks/": J([{ task_id: "a", status: "SUCCESS" }]) },
    { label: "v9 default" },
  ),
  tool(
    "list_tasks",
    {
      task_id: "abc",
      task_type: "sanity_check",
      trigger_source: "folder_consume",
      status: "SUCCESS",
      acknowledged: false,
      page: 2,
      page_size: 10,
    },
    {
      "GET /api/tasks/?task_id=abc&acknowledged=false&status=SUCCESS&task_name=check_sanity&type=auto_task":
        J([]),
    },
    { label: "v9 translated filters" },
  ),
  tool(
    "list_tasks",
    { task_type: "llm_index", trigger_source: "scheduled" },
    { "GET /api/tasks/?task_name=llmindex_update&type=scheduled_task": J([]) },
    { label: "v9 llm_index" },
  ),
  tool(
    "list_tasks",
    { task_type: "consume_file", trigger_source: "web_ui" },
    { "GET /api/tasks/?task_name=consume_file&type=manual_task": J([]) },
    { label: "v9 manual" },
  ),
  tool(
    "list_tasks",
    {
      task_id: "abc",
      task_type: "sanity_check",
      trigger_source: "folder_consume",
      status: "SUCCESS",
      acknowledged: true,
      page: 2,
      page_size: 10,
    },
    {
      "GET /api/tasks/?task_id=abc&acknowledged=true&status=success&task_type=sanity_check&trigger_source=folder_consume&page=2&page_size=10":
        page([]),
    },
    { label: "v10", env: { PAPERLESS_API_VERSION: "10" } },
  ),
  tool(
    "list_tasks",
    { status: "FAILURE" },
    { "GET /api/tasks/?status=failure": page([]) },
    { label: "v10 lowercases status", env: { PAPERLESS_API_VERSION: "10" } },
  ),
  tool(
    "list_tasks",
    { status: "FAILURE" },
    {
      "GET /api/profile/": { json: {}, headers: { "x-api-version": "10" } },
      "GET /api/tasks/?status=failure": page([]),
    },
    { label: "version none probes profile", env: { PAPERLESS_API_VERSION: "none" }, fresh: true },
  ),
  tool(
    "list_tasks",
    { status: "FAILURE" },
    {
      "GET /api/profile/": J({}),
      "GET /api/tasks/?status=FAILURE": J([]),
    },
    {
      label: "version none without header means 9",
      env: { PAPERLESS_API_VERSION: "none" },
      fresh: true,
    },
  ),

  tool(
    "search_documents",
    { query: "invoice" },
    {
      "GET /api/search/?query=invoice": J({
        total: 1,
        documents: [doc(1)],
        saved_views: [],
        correspondents: [],
      }),
    },
  ),
  tool(
    "search_documents",
    { query: "a b", db_only: true },
    { "GET /api/search/?query=a+b&db_only=true": J({ documents: [doc(2), doc(3)] }) },
    { label: "db_only, content stripped" },
  ),
  tool(
    "search_autocomplete",
    { term: "inv" },
    { "GET /api/search/autocomplete/?term=inv": J(["invoice", "invest"]) },
  ),
  tool(
    "search_autocomplete",
    { term: "inv", limit: 3 },
    { "GET /api/search/autocomplete/?term=inv&limit=3": J(["invoice"]) },
    { label: "limit" },
  ),

  tool(
    "list_documents",
    {},
    { "GET /api/documents/": page([doc(1), doc(2)]) },
    { label: "content stripped" },
  ),
  tool(
    "list_documents",
    {
      page: 2,
      page_size: 10,
      query: 'title:"x y"',
      title__icontains: "inv",
      correspondent__id: 4,
      correspondent__id__in: [1, 2],
      document_type__id: 5,
      document_type__id__in: [7],
      storage_path__id: 6,
      tags__id__all: [1, 2, 3],
      tags__id__in: [8, 9],
      is_in_inbox: false,
      has_duplicates: true,
      created__date__gt: "2025-01-01",
      created__date__gte: "2025-01-02",
      created__date__lt: "2025-12-31",
      created__date__lte: "2025-12-30",
      added__date__gt: "2025-02-01",
      added__date__gte: "2025-02-02",
      added__date__lt: "2025-02-28",
      added__date__lte: "2025-02-27",
      custom_field_query: '["Betrag","gt",100]',
      ordering: "-created",
    },
    [
      [
        /^GET \/api\/documents\/\?page=2&page_size=10&query=title%3A%22x\+y%22&title__icontains=inv&correspondent__id=4&correspondent__id__in=1%2C2&document_type__id=5&document_type__id__in=7&storage_path__id=6&tags__id__all=1%2C2%2C3&tags__id__in=8%2C9&is_in_inbox=false&has_duplicates=true&created__date__gt=2025-01-01&created__date__gte=2025-01-02&created__date__lt=2025-12-31&created__date__lte=2025-12-30&added__date__gt=2025-02-01&added__date__gte=2025-02-02&added__date__lt=2025-02-28&added__date__lte=2025-02-27&custom_field_query=%5B%22Betrag%22%2C%22gt%22%2C100%5D&ordering=-created$/,
        page([doc(5)]),
      ],
    ],
    { label: "all filters" },
  ),
  tool(
    "list_documents",
    { tags__id__in: [] },
    { "GET /api/documents/": page([]) },
    { label: "empty array dropped" },
  ),
  tool(
    "get_document",
    { id: 7 },
    { "GET /api/documents/7/": J(doc(7, { duplicate_documents: [] })) },
  ),
  tool(
    "get_document",
    { id: 7.5 },
    { "GET /api/documents/7.5/": J(doc(7)) },
    { label: "fractional id" },
  ),
  tool("get_document", { id: 1e21 }, {}, { label: "huge id formats like JS" }),
  tool(
    "get_document",
    { id: 8 },
    {
      "GET /api/documents/8/": {
        status: 403,
        statusText: "Forbidden",
        json: { detail: "You do not have permission to perform this action." },
      },
    },
    { label: "forbidden" },
  ),
  tool(
    "get_document",
    { id: 8 },
    { "GET /api/documents/8/": { text: "not json" } },
    { label: "invalid JSON body" },
  ),
  tool(
    "get_document",
    { id: 8 },
    { "GET /api/documents/8/": { text: '{"a":' } },
    { label: "truncated JSON body" },
  ),
  tool(
    "get_document",
    { id: 8 },
    { "GET /api/documents/8/": { status: 200, text: "" } },
    { label: "empty body" },
  ),
  tool(
    "update_document",
    {
      id: 7,
      title: "New",
      correspondent: null,
      document_type: 2,
      storage_path: null,
      tags: [1, 2],
      archive_serial_number: null,
      created: "2025-01-01",
      custom_fields: [{ field: 1, value: "x" }, { field: 2 }, { field: 3, value: null }],
    },
    {
      "PATCH /api/documents/7/": J(doc(7, { title: "New" })),
    },
  ),
  tool(
    "update_document",
    { custom_fields: [{ value: { a: 1, 2: "x", 1: "y" }, field: 4 }], id: 7 },
    { "PATCH /api/documents/7/": J(doc(7)) },
    { label: "key order and integer keys" },
  ),
  tool("delete_document", { id: 7 }, { "DELETE /api/documents/7/": { status: 204 } }),
  tool(
    "delete_document",
    { id: 7 },
    { "DELETE /api/documents/7/": NOT_FOUND },
    { label: "not found" },
  ),

  tool(
    "download_document",
    { id: 5 },
    {
      "GET /api/documents/5/download/": {
        text: "hello world",
        headers: { "content-type": "text/plain; charset=utf-8" },
      },
    },
    { label: "text" },
  ),
  tool(
    "download_document",
    { id: 5, original: true },
    { "GET /api/documents/5/download/?original=true": { json: { a: 1 } } },
    { label: "json original" },
  ),
  tool(
    "download_document",
    { id: 5 },
    {
      "GET /api/documents/5/download/": {
        body: "<a/>",
        headers: { "content-type": "application/xml" },
      },
    },
    { label: "xml" },
  ),
  tool(
    "download_document",
    { id: 5, original: true },
    {
      "GET /api/documents/5/download/?original=true": {
        body: PNG,
        headers: { "content-type": "image/png" },
      },
    },
    { label: "image" },
  ),
  tool(
    "download_document",
    { id: 5 },
    {
      "GET /api/documents/5/download/": {
        body: PNG,
        headers: { "content-type": "IMAGE/PNG; x=y" },
      },
    },
    { label: "image mime normalised" },
  ),
  tool(
    "download_document",
    { id: 5 },
    {
      "GET /api/documents/5/download/": {
        body: Buffer.alloc(5 * 1024 * 1024 + 10),
        headers: { "content-type": "image/jpeg" },
      },
    },
    { label: "image too large" },
  ),
  tool(
    "download_document",
    { id: 5 },
    {
      "GET /api/documents/5/download/": {
        body: PDF,
        headers: { "content-type": "application/pdf" },
      },
    },
    { label: "pdf summary" },
  ),
  tool(
    "download_document",
    { id: 5, as_file: true },
    {
      "GET /api/documents/5/download/": {
        body: PDF,
        headers: { "content-type": "application/pdf" },
      },
    },
    { label: "pdf as_file" },
  ),
  tool(
    "download_document",
    { id: 5, as_file: true, original: false },
    { "GET /api/documents/5/download/?original=false": { body: PDF } },
    { label: "as_file without content-type" },
  ),
  tool(
    "download_document",
    { id: 5, as_file: true },
    {
      "GET /api/documents/5/download/": {
        body: Buffer.alloc(10 * 1024 * 1024 + 10),
        headers: { "content-type": "application/pdf" },
      },
    },
    { label: "file too large" },
  ),
  tool(
    "download_document",
    { id: 5 },
    { "GET /api/documents/5/download/": NOT_FOUND },
    { label: "not found" },
  ),
  tool(
    "download_document",
    { id: 5 },
    { "GET /api/documents/5/download/": { status: 204 } },
    { label: "no content" },
  ),

  tool(
    "upload_document",
    {
      file_path: tempFile("scan.pdf", PDF),
      title: "Scan",
      correspondent: 1,
      document_type: 2,
      storage_path: 3,
      tags: [4, 5],
      archive_serial_number: 77,
      created: "2025-01-01",
    },
    {
      "POST /api/documents/post_document/": { json: "1d4c1f0c-0000-0000-0000-000000000000" },
    },
    { label: "all fields", transports: ["stdio"] },
  ),
  tool(
    "upload_document",
    { file_path: tempFile("plain.txt", "x") },
    {
      "POST /api/documents/post_document/": {
        text: "not json",
        headers: { location: "/api/tasks/abc/" },
      },
    },
    { label: "non-json reply uses location", transports: ["stdio"] },
  ),
  tool(
    "upload_document",
    { file_path: tempFile("plain2.txt", "x") },
    { "POST /api/documents/post_document/": { text: "plain" } },
    { label: "non-json reply without location", transports: ["stdio"] },
  ),
  tool(
    "upload_document",
    { file_path: tempFile("bad.txt", "x") },
    {
      "POST /api/documents/post_document/": {
        status: 400,
        statusText: "Bad Request",
        text: "nope",
      },
    },
    { label: "upstream 400", transports: ["stdio"] },
  ),
  tool(
    "upload_document",
    { file_path: "/nonexistent/dir/file.pdf" },
    {},
    { label: "missing file", transports: ["stdio"] },
  ),
  tool("upload_document", { file_path: "/tmp" }, {}, { label: "directory", transports: ["stdio"] }),
  tool("upload_document", { file_path: "" }, {}, { label: "empty path", transports: ["stdio"] }),
  {
    name: "upload_document: not registered over http",
    method: "tools/call",
    params: { name: "upload_document", arguments: { file_path: "/tmp/x.pdf" } },
    transports: ["http"],
  },
  tool(
    "get_document_metadata",
    { id: 2 },
    {
      "GET /api/documents/2/metadata/": J({
        original_filename: "a.pdf",
        barcodes: [{ page: 0, value: "x", format: "QR" }],
      }),
    },
  ),
  tool(
    "get_document_suggestions",
    { id: 2 },
    { "GET /api/documents/2/suggestions/": J({ correspondents: [1], tags: [] }) },
  ),
  tool(
    "get_document_notes",
    { id: 2 },
    { "GET /api/documents/2/notes/": J([{ id: 1, note: "hi" }]) },
  ),
  tool(
    "add_document_note",
    { id: 2, note: "remember" },
    { "POST /api/documents/2/notes/": J([{ id: 1, note: "remember" }]) },
  ),
  tool(
    "add_document_note",
    { id: 2, note: "remember", format: "markdown" },
    { "POST /api/documents/2/notes/": J([]) },
    { label: "format" },
  ),
  tool(
    "delete_document_note",
    { id: 2, note_id: 9 },
    { "DELETE /api/documents/2/notes/?id=9": J([]) },
  ),
  tool(
    "bulk_edit_documents",
    { documents: [1, 2], method: "add_tag", parameters: { tag: 3 } },
    { "POST /api/documents/bulk_edit/": J({ result: "OK" }) },
  ),
  tool(
    "bulk_edit_documents",
    { documents: [1], method: "delete" },
    { "POST /api/documents/bulk_edit/": J({ result: "OK" }) },
    { label: "no parameters" },
  ),
  tool(
    "bulk_edit_documents",
    {
      documents: [],
      method: "modify_custom_fields",
      parameters: { add_custom_fields: { 10: "a", 2: "b", x: "c" }, remove_custom_fields: [3] },
    },
    { "POST /api/documents/bulk_edit/": J({}) },
    { label: "integer-like keys reorder" },
  ),
  tool(
    "bulk_edit_documents",
    {
      documents: [1],
      method: "x",
      parameters: { a: null, b: [1, { c: 1.0 }], d: 1e21, e: "é \n" },
    },
    { "POST /api/documents/bulk_edit/": J({}) },
    { label: "json fidelity" },
  ),
  tool(
    "bulk_edit_documents",
    { documents: [1], method: "set_permissions", parameters: {} },
    { "POST /api/documents/bulk_edit/": { status: 400, statusText: "Bad Request", json: ["bad"] } },
    { label: "upstream 400" },
  ),
  tool(
    "bulk_set_object_permissions",
    {
      object_type: "tags",
      objects: [1, 2],
      owner: 3,
      permissions: { view: { users: [1], groups: [2] }, change: { users: [3] } },
      merge: true,
    },
    { "POST /api/bulk_edit_objects/": J({ result: "OK" }) },
  ),
  tool(
    "bulk_set_object_permissions",
    { object_type: "storage_paths", objects: [1], owner: null },
    { "POST /api/bulk_edit_objects/": J({ result: "OK" }) },
    { label: "owner null" },
  ),
  tool(
    "bulk_set_object_permissions",
    { object_type: "correspondents", objects: [] },
    { "POST /api/bulk_edit_objects/": J({ result: "OK" }) },
    { label: "minimal" },
  ),

  ...crud("correspondent", "correspondents", taxonomyArgs, {
    name: "Renamed",
    match: "x",
    is_insensitive: false,
  }),
  ...crud(
    "document_type",
    "document_types",
    { name: "Invoice", match: "inv" },
    { name: "Bill", matching_algorithm: 6 },
  ),
  ...crud(
    "tag",
    "tags",
    {
      name: "Tax",
      color: "#ff0000",
      is_inbox_tag: false,
      match: "tax",
      matching_algorithm: 2,
      is_insensitive: true,
    },
    { color: "#00ff00", is_inbox_tag: true },
  ),
  ...crud(
    "storage_path",
    "storage_paths",
    { name: "Path", path: "{{ correspondent }}/{{ title }}", match: "", matching_algorithm: 3 },
    { path: "{{ title }}" },
  ),
  ...crud(
    "custom_field",
    "custom_fields",
    {
      name: "Betrag",
      data_type: "monetary",
      extra_data: { default_currency: "CHF", nested: { 1: 1 } },
    },
    { name: "Summe", extra_data: { select_options: [{ label: "A" }] } },
  ),
  tool(
    "list_tags",
    { is_inbox_tag: true },
    { "GET /api/tags/?is_inbox_tag=true": page([]) },
    { label: "inbox filter" },
  ),
  tool(
    "list_saved_views",
    { page: 1, page_size: 2 },
    { "GET /api/saved_views/?page=1&page_size=2": page([{ id: 1, name: "v" }]) },
  ),
  tool("get_saved_view", { id: 1 }, { "GET /api/saved_views/1/": J({ id: 1 }) }),
  tool(
    "create_saved_view",
    {
      name: "Inbox",
      filter_rules: [{ rule_type: 6, value: "3" }],
      icon: "inbox",
      show_on_dashboard: true,
      show_in_sidebar: false,
      sort_field: "created",
      sort_reverse: true,
      page_size: 10,
    },
    {
      "POST /api/saved_views/": J({ id: 5 }, { status: 201 }),
    },
    { label: "sends v9 accept header", env: { PAPERLESS_API_VERSION: "10" } },
  ),
  tool(
    "create_saved_view",
    { name: "Inbox", filter_rules: [], show_on_dashboard: true, show_in_sidebar: true },
    { "POST /api/saved_views/": J({ id: 5 }) },
    { label: "minimal" },
  ),
  tool(
    "create_saved_view",
    { name: "Inbox", filter_rules: [], show_on_dashboard: true, show_in_sidebar: true },
    { "POST /api/saved_views/": J({ id: 5 }) },
    { label: "accept none", env: { PAPERLESS_API_VERSION: "none" } },
  ),
  tool(
    "create_saved_view",
    {
      name: "x",
      filter_rules: [{ rule_type: 1 }],
      show_on_dashboard: true,
      show_in_sidebar: true,
      icon: "nope",
    },
    {},
    { label: "validation: nested errors" },
  ),
  tool(
    "update_saved_view",
    {
      id: 5,
      name: "Renamed",
      icon: "tag",
      show_on_dashboard: false,
      owner: null,
      set_permissions: { view: { users: [1] } },
    },
    { "PATCH /api/saved_views/5/": J({ id: 5 }) },
    { env: { PAPERLESS_API_VERSION: "10" } },
  ),
  tool(
    "update_custom_field",
    { id: 2, extra_data: {} },
    { "PATCH /api/custom_fields/2/": J({}) },
    { label: "empty record" },
  ),
];
