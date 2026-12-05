import { J, MALFORMED_LISTS, NOT_FOUND, doc, page, tool } from "./cases.mjs";

const PDF = Buffer.from("%PDF-1.4\n1 0 obj<<>>endobj\ntrailer<<>>\n%%EOF\n");
const long = "αβγ😀".repeat(30);
const upload = { "POST /api/documents/post_document/": J("task-uuid") };

export const cases = [
  tool("get_document_content", { id: 5 }, { "GET /api/documents/5/": J(doc(5)) }),
  tool(
    "get_document_content",
    { id: 5, max_length: 10 },
    { "GET /api/documents/5/": J(doc(5, { content: long })) },
    { label: "truncated (utf-16 units)" },
  ),
  tool(
    "get_document_content",
    { id: 5, max_length: 0 },
    { "GET /api/documents/5/": J(doc(5)) },
    { label: "max_length 0 means no limit" },
  ),
  tool(
    "get_document_content",
    { id: 5, max_length: -3 },
    { "GET /api/documents/5/": J(doc(5)) },
    { label: "negative max_length slices from the end" },
  ),
  tool(
    "get_document_content",
    { id: 5, max_length: 2.5 },
    { "GET /api/documents/5/": J(doc(5)) },
    { label: "fractional max_length" },
  ),
  tool(
    "get_document_content",
    { id: 5 },
    { "GET /api/documents/5/": J(doc(5, { content: "" })) },
    { label: "empty content refetches" },
  ),
  tool(
    "get_document_content",
    { id: 5 },
    { "GET /api/documents/5/": [J(doc(5, { content: "" })), J(doc(5, { content: "second" }))] },
    { label: "empty content, then filled" },
  ),
  tool(
    "get_document_content",
    { id: 5 },
    { "GET /api/documents/5/": NOT_FOUND },
    { label: "not found" },
  ),
  tool(
    "get_documents",
    { ids: [1, 2, 3] },
    {
      "GET /api/documents/1/": J(doc(1)),
      "GET /api/documents/2/": J(doc(2, { content: "x".repeat(50) })),
      "GET /api/documents/3/": J(doc(3, { content: null })),
    },
    { unordered: true },
  ),
  tool(
    "get_documents",
    { ids: [1, 2], max_content_length: 5 },
    {
      "GET /api/documents/1/": J(doc(1, { content: "short" })),
      "GET /api/documents/2/": J(doc(2, { content: "long content here", extra: { a: 1 } })),
    },
    { unordered: true, label: "truncation" },
  ),
  tool("get_documents", { ids: [] }, {}, { label: "no ids" }),
  tool(
    "get_documents",
    { ids: [1, 2] },
    { "GET /api/documents/1/": J(doc(1)), "GET /api/documents/2/": NOT_FOUND },
    { unordered: true, label: "one fails" },
  ),
  tool(
    "get_documents_by_correspondent",
    { name: "Acme" },
    {
      "GET /api/correspondents/?name__icontains=Acme": page([
        { id: 4, name: "Acme AG", document_count: 2, last_correspondence: "x" },
        { id: 5, name: "Acme GmbH", document_count: 1 },
      ]),
      "GET /api/documents/?correspondent__id=4&page=1&page_size=25&ordering=-created": page([
        doc(1),
        doc(2),
      ]),
    },
    { label: "with other matches" },
  ),
  tool(
    "get_documents_by_correspondent",
    { name: "Solo", page: 2, page_size: 5 },
    {
      "GET /api/correspondents/?name__icontains=Solo": page([
        { id: 4, name: "Solo", document_count: 7 },
      ]),
      "GET /api/documents/?correspondent__id=4&page=2&page_size=5&ordering=-created": page([]),
    },
    { label: "page and size" },
  ),
  tool(
    "get_documents_by_correspondent",
    { name: "Solo", page: 0, page_size: 0 },
    {
      "GET /api/correspondents/?name__icontains=Solo": page([{ id: 4, name: "Solo" }]),
      "GET /api/documents/?correspondent__id=4&page=1&page_size=25&ordering=-created": page([]),
    },
    { label: "zero falls back to defaults" },
  ),
  tool(
    "get_documents_by_correspondent",
    { name: "Nobody" },
    { "GET /api/correspondents/?name__icontains=Nobody": page([]) },
    { label: "no match" },
  ),
  tool(
    "get_documents_by_correspondent",
    { name: "Weird" },
    { "GET /api/correspondents/?name__icontains=Weird": J({ detail: "x" }) },
    { label: "unexpected shape" },
  ),
  tool(
    "get_documents_by_correspondent",
    { name: "Acme" },
    { "GET /api/correspondents/?name__icontains=Acme": { status: 500, text: "boom" } },
    { label: "upstream error" },
  ),
  tool(
    "monthly_summary",
    { year: 2025, month: 3 },
    {
      "GET /api/documents/?added__date__gte=2025-03-01&added__date__lt=2025-04-01&ordering=-added&page=1&page_size=100":
        page([
          doc(1, { document_type: 3, correspondent: 4 }),
          doc(2, { document_type: 10, correspondent: 4 }),
          doc(3, { document_type: 2 }),
          doc(4),
        ]),
    },
    { label: "integer keys sort first" },
  ),
  tool(
    "monthly_summary",
    { year: 2025, month: 12 },
    {
      "GET /api/documents/?added__date__gte=2025-12-01&added__date__lt=2026-01-01&ordering=-added&page=1&page_size=100":
        page([]),
    },
    { label: "december wraps" },
  ),
  tool(
    "monthly_summary",
    { year: 2025, month: 11 },
    {
      "GET /api/documents/?added__date__gte=2025-11-01&added__date__lt=2025-12-01&ordering=-added&page=1&page_size=100":
        J({
          results: [doc(1, { correspondent: 0, document_type: "x" })],
          next: "http://x/?page=2",
        }),
      "GET /api/documents/?added__date__gte=2025-11-01&added__date__lt=2025-12-01&ordering=-added&page=2&page_size=100":
        page([doc(2, { correspondent: 7 })]),
    },
    { label: "two pages" },
  ),
  tool("monthly_summary", { year: 2024, month: 1.5 }, {}, { label: "fractional month" }),
  tool("monthly_summary", { year: 2025, month: 13 }, {}, { label: "month 13" }),
  tool(
    "monthly_summary",
    { year: 2025, month: 3 },
    {
      "GET /api/documents/?added__date__gte=2025-03-01&added__date__lt=2025-04-01&ordering=-added&page=1&page_size=100":
        { status: 500, text: "x" },
    },
    { label: "upstream error" },
  ),
  ...MALFORMED_LISTS.map(([label, reply]) =>
    tool(
      "monthly_summary",
      { year: 2025, month: 3 },
      {
        "GET /api/documents/?added__date__gte=2025-03-01&added__date__lt=2025-04-01&ordering=-added&page=1&page_size=100":
          reply,
      },
      { label: `malformed list: ${label}` },
    ),
  ),
  ...MALFORMED_LISTS.flatMap(([label, reply]) =>
    [
      [
        "2025 documents",
        "GET /api/documents/?created__date__gte=2025-01-01&created__date__lt=2026-01-01&page=1&page_size=100",
      ],
      [
        "2024 documents",
        "GET /api/documents/?created__date__gte=2024-01-01&created__date__lt=2025-01-01&page=1&page_size=100",
      ],
      ["correspondents", "GET /api/correspondents/?page=1&page_size=100"],
      ["document types", "GET /api/document_types/?page=1&page_size=100"],
    ].map(([what, route]) =>
      tool(
        "yearly_document_check",
        { year: 2025 },
        { ...yearly(), [route]: reply },
        { unordered: true, label: `malformed list: ${label} (${what})` },
      ),
    ),
  ),
  tool("yearly_document_check", { year: 2025 }, yearly(), { unordered: true }),
  tool(
    "yearly_document_check",
    { year: 2025, tags__id__all: [1, 2] },
    yearly("&tags__id__all=1%2C2".replace("&", "&")),
    { unordered: true, label: "with tags" },
  ),
  tool(
    "yearly_document_check",
    { year: 2025 },
    { ...yearly(), "GET /api/document_types/?page=1&page_size=100": { status: 500, text: "x" } },
    { unordered: true, label: "one request fails" },
  ),
  tool(
    "upload_from_url",
    { url: "https://example.invalid/not-reachable.pdf" },
    {},
    {
      label: "unreachable host",
      known:
        "reqwest does not expose the resolver error text; the message is mapped for the private-address resolver only (plain transport differs: Node says getaddrinfo ENOTFOUND host)",
    },
  ),
  tool("upload_from_url", { url: "ftp://example.com/x.pdf" }, {}, { label: "unsupported scheme" }),
  tool("upload_from_url", { url: "not a url" }, {}, { label: "invalid url" }),
  tool("upload_from_url", { url: "file:///etc/passwd" }, {}, { label: "file scheme" }),
  tool(
    "upload_from_url",
    { url: "http://[::1]:1/x" },
    {},
    {
      label: "connection refused",
      known:
        "Node prints connect ECONNREFUSED <address>:<port>; reqwest does not expose the address",
    },
  ),
];

function yearly(tagQs = "") {
  const fy = (y, items) => [
    `GET /api/documents/?created__date__gte=${y}-01-01&created__date__lt=${y + 1}-01-01${tagQs}&page=1&page_size=100`,
    page(items),
  ];
  return Object.fromEntries([
    fy(2025, [
      doc(1, { correspondent: 1, document_type: 1, title: "A" }),
      doc(2, { correspondent: 2, document_type: null, title: "B" }),
    ]),
    fy(2024, [
      doc(10, { correspondent: 1, document_type: 1, title: "A24" }),
      doc(11, { correspondent: 3, document_type: 2, title: "C1" }),
      doc(12, { correspondent: 3, document_type: 2, title: "C2" }),
      doc(13, { correspondent: 3, document_type: 2, title: "C3" }),
      doc(14, { correspondent: 3, document_type: 2, title: "C4" }),
      doc(15, { correspondent: 99, document_type: null, title: "D" }),
      doc(16, { correspondent: null, document_type: 2, title: undefined }),
    ]),
    [
      "GET /api/correspondents/?page=1&page_size=100",
      page([
        { id: 1, name: "One" },
        { id: 2, name: "Two" },
        { id: 3, name: "Three" },
      ]),
    ],
    [
      "GET /api/document_types/?page=1&page_size=100",
      page([
        { id: 1, name: "Invoice" },
        { id: 2, name: "Letter" },
      ]),
    ],
  ]);
}

export const uploadCases = [];
