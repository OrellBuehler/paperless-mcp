import { createRequire } from "node:module";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { J, NOT_FOUND, tool } from "./cases.mjs";
import { nodeRoot } from "./root.mjs";

const require = createRequire(join(nodeRoot(), "package.json"));
const { PDFDocument, StandardFonts, degrees } = require("pdf-lib");

const scratch = mkdtempSync(join(tmpdir(), "parity-documents-"));
const out = (name) => join(scratch, name);
const input = (name, contents) => {
  const path = out(name);
  writeFileSync(path, contents);
  return path;
};

async function makePdf(texts, { size = [300, 300], lines, useObjectStreams } = {}) {
  const doc = await PDFDocument.create();
  const font = await doc.embedFont(StandardFonts.Helvetica);
  for (const text of texts) {
    const page = doc.addPage(size);
    if (lines) {
      let y = 250;
      for (const line of text.split("|")) {
        page.drawText(line, { x: 20, y, size: 12, font });
        y -= 20;
      }
    } else page.drawText(text, { x: 20, y: 150, size: 12, font });
  }
  return Buffer.from(await doc.save({ useObjectStreams }));
}

async function mixedPdf() {
  const doc = await PDFDocument.create();
  const font = await doc.embedFont(StandardFonts.Helvetica);
  const a = doc.addPage([200, 400]);
  a.drawText("tall page", { x: 20, y: 200, size: 12, font });
  const b = doc.addPage([500, 300]);
  b.setRotation(degrees(90));
  b.drawText("rotated page", { x: 20, y: 150, size: 12, font });
  const c = doc.addPage([300, 300]);
  c.drawText("square page", { x: 20, y: 150, size: 12, font });
  return Buffer.from(await doc.save());
}

function rawPdf(objs) {
  let body = "%PDF-1.4\n";
  const offsets = [];
  for (const [n, text] of objs) {
    offsets.push(body.length);
    body += `${n} 0 obj\n${text}\nendobj\n`;
  }
  const xref = body.length;
  body += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n`;
  for (const o of offsets) body += `${String(o).padStart(10, "0")} 00000 n \n`;
  body += `trailer\n<< /Size ${objs.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  return Buffer.from(body, "latin1");
}

const stream = (text) => {
  const content = `BT /F1 18 Tf 72 300 Td (${text}) Tj ET`;
  return `<< /Length ${content.length} >>\nstream\n${content}\nendstream`;
};

const inheritedPdf = rawPdf([
  [1, "<< /Type /Catalog /Pages 2 0 R >>"],
  [
    2,
    "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 595 842] /Resources << /Font << /F1 5 0 R >> >> /Rotate 90 >>",
  ],
  [3, "<< /Type /Page /Parent 2 0 R /Contents 6 0 R >>"],
  [4, "<< /Type /Page /Parent 2 0 R /Contents 7 0 R /Rotate 0 >>"],
  [5, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"],
  [6, stream("inherited one")],
  [7, stream("inherited two")],
]);

const nestedPdf = rawPdf([
  [1, "<< /Type /Catalog /Pages 2 0 R >>"],
  [2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 3 /MediaBox [0 0 400 400] >>"],
  [
    3,
    "<< /Type /Pages /Parent 2 0 R /Kids [5 0 R 6 0 R] /Count 2 /Resources << /Font << /F1 7 0 R >> >> >>",
  ],
  [4, "<< /Type /Page /Parent 2 0 R /Contents 10 0 R /Resources << /Font << /F1 7 0 R >> >> >>"],
  [5, "<< /Type /Page /Parent 3 0 R /Contents 8 0 R >>"],
  [6, "<< /Type /Page /Parent 3 0 R /Contents 9 0 R >>"],
  [7, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"],
  [8, stream("nested one")],
  [9, stream("nested two")],
  [10, stream("nested three")],
]);

const three = await makePdf(["page one", "page two", "page three"]);
const invoice = await makePdf([
  "Invoice from ACME Corp",
  "Total amount 42.50 CHF",
  "Terms and conditions apply",
]);
const PDF_HEADERS = { "content-type": "application/pdf" };
const pdf = (body, extra = {}) => ({ body, headers: PDF_HEADERS, ...extra });
const download = (id, body, qs = "") => ({ [`GET /api/documents/${id}/download/${qs}`]: body });

const WEBP = Buffer.from([0x52, 0x49, 0x46, 0x46, 0x01, 0x02, 0x03]);
const plain = (route, value) => ({ [route]: value });

const docTools = [
  ["get_document_history", "history", { id: 5 }],
  ["get_document_ai_suggestions", "ai_suggestions", { id: 5 }],
  ["get_document_root", "root", { id: 5 }],
];

const queued = { result: "OK", task_id: "11111111-2222-3333-4444-555555555555" };
const postTool = (name, route, args, label, reply = J(queued)) =>
  tool(name, args, { [`POST ${route}`]: reply }, { label });

const postCases = (name, route, variants) => [
  ...variants.map(([label, args]) => postTool(name, route, args, label)),
  postTool(name, route, variants[0][1], "forbidden", {
    status: 403,
    json: { detail: "You do not have permission to perform this action." },
  }),
  postTool(name, route, variants[0][1], "validation error from upstream", {
    status: 400,
    json: { documents: ["Invalid pk"] },
  }),
  postTool(name, route, variants[0][1], "no content", { status: 204 }),
  postTool(name, route, variants[0][1], "plain text reply", { text: "queued" }),
  postTool(name, route, variants[0][1], "server error", { status: 500, text: "boom" }),
];

const noRetries = { PAPERLESS_MAX_RETRIES: "0" };

export const cases = [
  ...docTools.flatMap(([name, route, args]) => [
    tool(name, args, plain(`GET /api/documents/5/${route}/`, J({ detail: "x", n: [1, 2] }))),
    tool(name, args, plain(`GET /api/documents/5/${route}/`, NOT_FOUND), { label: "not found" }),
    tool(name, args, plain(`GET /api/documents/5/${route}/`, { status: 204 }), {
      label: "no content",
    }),
    tool(name, args, plain(`GET /api/documents/5/${route}/`, { text: "not json" }), {
      label: "not json",
    }),
    tool(name, args, plain(`GET /api/documents/5/${route}/`, { status: 403, text: "" }), {
      label: "forbidden, empty body",
    }),
    tool(name, { id: 5.5 }, {}, { label: "fractional id" }),
    tool(
      name,
      args,
      plain(`GET /api/documents/5/${route}/`, [
        { status: 503, text: "later" },
        J({ retried: true }),
      ]),
      { label: "retried after 503" },
    ),
    tool(name, args, plain(`GET /api/documents/5/${route}/`, { status: 503, text: "later" }), {
      label: "503 without retries",
      env: noRetries,
    }),
  ]),

  tool(
    "get_document_thumbnail",
    { id: 7 },
    plain("GET /api/documents/7/thumb/", {
      body: WEBP,
      headers: { "content-type": "image/webp" },
    }),
  ),
  tool(
    "get_document_thumbnail",
    { id: 7 },
    plain("GET /api/documents/7/thumb/", {
      body: WEBP,
      headers: { "content-type": "image/png; charset=binary" },
    }),
    { label: "png with parameters" },
  ),
  tool(
    "get_document_thumbnail",
    { id: 7 },
    plain("GET /api/documents/7/thumb/", {
      body: WEBP,
      headers: { "content-type": "IMAGE/JPEG" },
    }),
    { label: "uppercase content type is kept" },
  ),
  tool(
    "get_document_thumbnail",
    { id: 7 },
    plain("GET /api/documents/7/thumb/", {
      body: WEBP,
      headers: { "content-type": " ; charset=x" },
    }),
    { label: "blank content type falls back" },
  ),
  tool("get_document_thumbnail", { id: 7 }, plain("GET /api/documents/7/thumb/", { body: WEBP }), {
    label: "no content type",
  }),
  tool(
    "get_document_thumbnail",
    { id: 7 },
    plain("GET /api/documents/7/thumb/", {
      body: Buffer.alloc(0),
      headers: { "content-type": "image/webp" },
    }),
    { label: "empty body" },
  ),
  tool("get_document_thumbnail", { id: 7 }, plain("GET /api/documents/7/thumb/", NOT_FOUND), {
    label: "not found",
  }),
  tool(
    "get_document_thumbnail",
    { id: 7 },
    plain("GET /api/documents/7/thumb/", { status: 500, text: "boom" }),
    { label: "server error" },
  ),
  tool(
    "get_document_thumbnail",
    { id: 7 },
    plain("GET /api/documents/7/thumb/", [
      { status: 502, text: "x" },
      { body: WEBP, headers: { "content-type": "image/webp" } },
    ]),
    { label: "retried after 502" },
  ),

  tool(
    "upload_document_version",
    { id: 5, file_path: input("version.pdf", "version bytes"), version_label: "signed" },
    { "POST /api/documents/5/update_version/": J({ status: "ok", task_id: "t-1" }) },
    { transports: ["stdio"] },
  ),
  tool(
    "upload_document_version",
    { id: 5, file_path: input("plain.txt", "no label") },
    { "POST /api/documents/5/update_version/": J({ task: 1 }) },
    { label: "without label", transports: ["stdio"] },
  ),
  tool(
    "upload_document_version",
    { id: 5, file_path: input("empty.bin", ""), version_label: "" },
    { "POST /api/documents/5/update_version/": J("task-id") },
    { label: "empty label and empty file", transports: ["stdio"] },
  ),
  tool(
    "upload_document_version",
    { id: 5, file_path: input("unicode-ä.pdf", "x") },
    { "POST /api/documents/5/update_version/": { status: 202, text: "accepted" } },
    { label: "non-json reply", transports: ["stdio"] },
  ),
  tool(
    "upload_document_version",
    { id: 5, file_path: input("nobody.pdf", "x") },
    { "POST /api/documents/5/update_version/": { status: 202 } },
    { label: "empty reply", transports: ["stdio"] },
  ),
  tool(
    "upload_document_version",
    { id: 5, file_path: input("bad.pdf", "x") },
    { "POST /api/documents/5/update_version/": { status: 400, json: { detail: "no" } } },
    { label: "upstream error", transports: ["stdio"] },
  ),
  tool(
    "upload_document_version",
    { id: 5, file_path: input("gone.pdf", "x") },
    { "POST /api/documents/5/update_version/": { status: 503, text: "unavailable" } },
    { label: "503 is not retried", transports: ["stdio"] },
  ),
  tool(
    "upload_document_version",
    { id: 5, file_path: out("missing.pdf") },
    {},
    { label: "missing file", transports: ["stdio"] },
  ),
  tool(
    "upload_document_version",
    { id: 5, file_path: scratch },
    {},
    { label: "directory", transports: ["stdio"] },
  ),
  tool(
    "upload_document_version",
    { id: 5, file_path: "" },
    {},
    { label: "empty path", transports: ["stdio"] },
  ),

  tool(
    "set_document_version_label",
    { id: 5, version_id: 2, version_label: "signed" },
    { "PATCH /api/documents/5/versions/2/": J({ id: 2, version_label: "signed" }) },
  ),
  tool(
    "set_document_version_label",
    { id: 5, version_id: 2, version_label: "" },
    { "PATCH /api/documents/5/versions/2/": J({ id: 2, version_label: "" }) },
    { label: "clear label" },
  ),
  tool(
    "set_document_version_label",
    { id: 5, version_id: 2, version_label: 'ä\n"q"' },
    { "PATCH /api/documents/5/versions/2/": J({ id: 2 }) },
    { label: "unusual characters" },
  ),
  tool(
    "set_document_version_label",
    { id: 5, version_id: 9, version_label: "x" },
    { "PATCH /api/documents/5/versions/9/": NOT_FOUND },
    { label: "not found" },
  ),
  tool(
    "set_document_version_label",
    { id: 5, version_id: 2, version_label: "x" },
    {
      "PATCH /api/documents/5/versions/2/": { status: 400, json: { version_label: ["too long"] } },
    },
    { label: "validation error" },
  ),
  tool(
    "delete_document_version",
    { id: 5, version_id: 2 },
    { "DELETE /api/documents/5/versions/2/": J({ result: "OK", current_version_id: 5 }) },
  ),
  tool(
    "delete_document_version",
    { id: 5, version_id: 2 },
    { "DELETE /api/documents/5/versions/2/": { status: 204 } },
    { label: "no content" },
  ),
  tool(
    "delete_document_version",
    { id: 5, version_id: 1 },
    {
      "DELETE /api/documents/5/versions/1/": {
        status: 400,
        json: "Cannot delete the root version.",
      },
    },
    { label: "root version" },
  ),
  tool(
    "delete_document_version",
    { id: 5, version_id: 1 },
    { "DELETE /api/documents/5/versions/1/": { status: 503, text: "x" } },
    { label: "503 is not retried" },
  ),

  tool(
    "get_selection_data",
    { documents: [1, 2, 3] },
    {
      "POST /api/documents/selection_data/": J({
        selected_correspondents: [{ id: 1, document_count: 2 }],
        selected_tags: [],
      }),
    },
  ),
  tool(
    "get_selection_data",
    { documents: [] },
    { "POST /api/documents/selection_data/": J({ selected_tags: [] }) },
    { label: "no documents" },
  ),
  tool(
    "get_selection_data",
    { documents: [1] },
    { "POST /api/documents/selection_data/": { status: 400, json: { documents: ["bad"] } } },
    { label: "upstream error" },
  ),
  tool(
    "get_selection_data",
    { documents: [1] },
    { "POST /api/documents/selection_data/": { status: 204 } },
    { label: "no content" },
  ),

  tool(
    "bulk_download_documents",
    {
      documents: [1, 2],
      output_path: out("all.zip"),
      content: "both",
      compression: "lzma",
      follow_formatting: true,
    },
    {
      "POST /api/documents/bulk_download/": {
        body: Buffer.from("PK\u0003\u0004zipbytes"),
        headers: { "content-type": "application/zip" },
      },
    },
    { transports: ["stdio"] },
  ),
  tool(
    "bulk_download_documents",
    { documents: [3], output_path: out("min.zip") },
    { "POST /api/documents/bulk_download/": { body: Buffer.from("zip") } },
    { label: "only required arguments", transports: ["stdio"] },
  ),
  tool(
    "bulk_download_documents",
    {
      documents: [3],
      output_path: out("falsey.zip"),
      follow_formatting: false,
      content: "archive",
      compression: "none",
    },
    { "POST /api/documents/bulk_download/": { body: Buffer.from("zip") } },
    { label: "falsey and enum values", transports: ["stdio"] },
  ),
  tool(
    "bulk_download_documents",
    { documents: [], output_path: out("none.zip") },
    { "POST /api/documents/bulk_download/": { body: Buffer.alloc(0) } },
    { label: "no documents, empty body", transports: ["stdio"] },
  ),
  tool(
    "bulk_download_documents",
    { documents: [4], output_path: out("big.zip") },
    { "POST /api/documents/bulk_download/": { body: Buffer.alloc(3 * 1024 * 1024, 7) } },
    { label: "multi-megabyte body", transports: ["stdio"] },
  ),
  tool(
    "bulk_download_documents",
    { documents: [3], output_path: out("err.zip") },
    { "POST /api/documents/bulk_download/": { status: 400, text: "Invalid documents" } },
    { label: "upstream error", transports: ["stdio"] },
  ),
  tool(
    "bulk_download_documents",
    { documents: [3], output_path: out("err-json.zip") },
    { "POST /api/documents/bulk_download/": { status: 403, json: { detail: "denied" } } },
    { label: "upstream json error", transports: ["stdio"] },
  ),
  tool(
    "bulk_download_documents",
    { documents: [3], output_path: out("retry.zip") },
    { "POST /api/documents/bulk_download/": { status: 503, text: "later" } },
    { label: "503 is not retried", transports: ["stdio"] },
  ),
  tool(
    "bulk_download_documents",
    { documents: [3], output_path: join(scratch, "no-such-dir", "x.zip") },
    { "POST /api/documents/bulk_download/": { body: Buffer.from("zip") } },
    { label: "missing directory", transports: ["stdio"] },
  ),
  tool(
    "bulk_download_documents",
    { documents: [3], output_path: scratch },
    { "POST /api/documents/bulk_download/": { body: Buffer.from("zip") } },
    { label: "output is a directory", transports: ["stdio"] },
  ),
  tool(
    "bulk_download_documents",
    { documents: [3], output_path: "" },
    { "POST /api/documents/bulk_download/": { body: Buffer.from("zip") } },
    { label: "empty output path", transports: ["stdio"] },
  ),

  tool(
    "extract_document_pages",
    { id: 5, pages: [1], output_path: out("e1.pdf") },
    download(5, { status: 404, json: { detail: "x" } }),
    {
      label: "not found",
      transports: ["stdio"],
    },
  ),
  tool(
    "extract_document_pages",
    { id: 5, pages: [1], output_path: out("e2.pdf") },
    download(5, { status: 502, text: "bad gateway" }),
    { label: "502 retried to exhaustion", transports: ["stdio"] },
  ),
  tool(
    "extract_document_pages",
    { id: 5, pages: [1], output_path: out("e3.pdf") },
    download(5, { text: "hello" }),
    { label: "not a pdf", transports: ["stdio"] },
  ),
  tool(
    "extract_document_pages",
    { id: 5, pages: [1], output_path: out("e4.pdf") },
    download(5, { body: Buffer.from("x") }),
    { label: "no content type", transports: ["stdio"] },
  ),
  tool(
    "extract_document_pages",
    { id: 5, pages: [1], output_path: out("e5.pdf") },
    download(5, pdf(Buffer.from("this is not a pdf at all"))),
    { label: "garbage with pdf content type", transports: ["stdio"] },
  ),
  tool(
    "extract_document_pages",
    { id: 5, pages: [1], output_path: out("e6.pdf") },
    download(5, pdf(Buffer.alloc(0))),
    { label: "empty body", transports: ["stdio"] },
  ),
  tool(
    "extract_document_pages",
    { id: 5, pages: [1, 4, 0, -2, 99], output_path: out("e7.pdf") },
    download(5, pdf(three)),
    { label: "several pages out of range", transports: ["stdio"] },
  ),
  tool(
    "extract_document_pages",
    { id: 5, pages: [1e21, 2.5e-7], output_path: out("e8.pdf") },
    download(5, pdf(three)),
    { label: "extreme page numbers", transports: ["stdio"] },
  ),
  tool(
    "extract_document_pages",
    { id: 5, pages: [1.5], output_path: out("e9.pdf") },
    download(5, pdf(three)),
    { label: "fractional page", transports: ["stdio"] },
  ),
  tool(
    "extract_document_pages",
    { id: 5, pages: [2, 2.25, 4], output_path: out("e10.pdf") },
    download(5, pdf(three)),
    { label: "fractional page together with out of range", transports: ["stdio"] },
  ),
  tool(
    "extract_document_pages",
    { id: 5, pages: [1], output_path: join(scratch, "no-such-dir", "x.pdf") },
    download(5, pdf(three)),
    { label: "missing output directory", transports: ["stdio"] },
  ),
  tool(
    "extract_document_pages",
    { id: 5, pages: [1], output_path: scratch },
    download(5, pdf(three)),
    { label: "output is a directory", transports: ["stdio"] },
  ),
  tool(
    "extract_document_pages",
    { id: 5, pages: [1], output_path: out("e11.pdf"), original: true },
    download(5, { status: 404, json: { detail: "x" } }, "?original=true"),
    { label: "original flag in the query", transports: ["stdio"] },
  ),
  tool(
    "extract_document_pages",
    { id: 5, pages: [1], output_path: out("e12.pdf"), original: false },
    download(5, { status: 404, json: { detail: "x" } }, "?original=false"),
    { label: "original false in the query", transports: ["stdio"] },
  ),
  tool(
    "extract_document_pages",
    { id: 5, pages: [2], output_path: out("e13.pdf") },
    download(5, pdf(await makePdf([]))),
    { label: "document without pages has one blank page", transports: ["stdio"] },
  ),

  tool("find_document_pages", { id: 7, query: "Total Amount" }, download(7, pdf(invoice))),
  tool(
    "find_document_pages",
    { id: 7, query: "  total   AMOUNT  42.50 " },
    download(7, pdf(invoice)),
    { label: "whitespace and case are normalised" },
  ),
  tool("find_document_pages", { id: 7, query: "nonexistent" }, download(7, pdf(invoice)), {
    label: "no match",
  }),
  tool("find_document_pages", { id: 7, query: "" }, download(7, pdf(invoice)), {
    label: "empty query matches every page",
  }),
  tool("find_document_pages", { id: 7, query: " " }, download(7, pdf(invoice)), {
    label: "blank query",
  }),
  tool("find_document_pages", { id: 7, query: "a" }, download(7, pdf(invoice)), {
    label: "matches on several pages",
  }),
  tool(
    "find_document_pages",
    { id: 7, query: "needle" },
    download(
      7,
      pdf(
        await makePdf(
          [
            `${"lorem ipsum dolor sit amet ".repeat(8)}NEEDLE ${"consectetur adipiscing elit ".repeat(8)}`,
            "needle at the start of the page and nothing much after it",
            "nothing here",
          ],
          { size: [3500, 300] },
        ),
      ),
    ),
    { label: "snippet is cut 80 characters around the match" },
  ),
  tool(
    "find_document_pages",
    { id: 7, query: "grüsse" },
    download(7, pdf(await makePdf(["Freundliche Grüsse aus Zürich", "Café Crème"]))),
    { label: "accented text" },
  ),
  tool(
    "find_document_pages",
    { id: 7, query: "crème" },
    download(7, pdf(await makePdf(["Freundliche Grüsse aus Zürich", "Café Crème"]))),
    { label: "accented query, upper case in the document" },
  ),
  tool(
    "find_document_pages",
    { id: 7, query: "second line" },
    download(7, pdf(await makePdf(["first line|second line|third line"], { lines: true }))),
    { label: "text on several lines" },
  ),
  tool(
    "find_document_pages",
    { id: 7, query: "line second" },
    download(7, pdf(await makePdf(["first line|second line|third line"], { lines: true }))),
    { label: "lines are not reordered" },
  ),
  tool(
    "find_document_pages",
    { id: 7, query: "anything" },
    download(7, pdf(await makePdf(["", ""]))),
    { label: "pages without text" },
  ),
  tool("find_document_pages", { id: 7, query: "anything" }, download(7, pdf(await makePdf([]))), {
    label: "document without pages",
  }),
  tool("find_document_pages", { id: 7, query: "inherited" }, download(7, pdf(inheritedPdf)), {
    label: "inherited resources",
  }),
  tool("find_document_pages", { id: 7, query: "nested" }, download(7, pdf(nestedPdf)), {
    label: "nested page tree",
  }),
  tool(
    "find_document_pages",
    { id: 7, query: "page", original: true },
    download(7, pdf(three), "?original=true"),
    { label: "original flag" },
  ),
  tool(
    "find_document_pages",
    { id: 7, query: "page", original: false },
    download(7, pdf(three), "?original=false"),
    { label: "original false" },
  ),
  tool(
    "find_document_pages",
    { id: 7, query: "x" },
    download(7, { status: 404, json: { detail: "x" } }),
    {
      label: "not found",
    },
  ),
  tool("find_document_pages", { id: 7, query: "x" }, download(7, { text: "hello" }), {
    label: "not a pdf",
  }),
  tool(
    "find_document_pages",
    { id: 7, query: "x" },
    download(7, { body: Buffer.from("x"), headers: { "content-type": "application/x-pdf" } }),
    { label: "pdf anywhere in the content type" },
  ),
  tool("find_document_pages", { id: 7, query: "x" }, download(7, pdf(Buffer.alloc(0))), {
    label: "empty body",
  }),
  tool(
    "find_document_pages",
    { id: 7, query: "x" },
    download(7, pdf(Buffer.from("garbage that is no pdf"))),
    { label: "garbage with pdf content type" },
  ),
  tool(
    "find_document_pages",
    { id: 7, query: "page" },
    download(7, [{ status: 503, text: "later" }, pdf(three)]),
    { label: "retried after 503" },
  ),

  tool(
    "test_storage_path",
    { path: "{created_year}/{correspondent}/{title}", document: 4 },
    { "POST /api/storage_paths/test/": J("2025/Acme/Invoice") },
  ),
  tool(
    "test_storage_path",
    { path: "{title}", document: 4 },
    { "POST /api/storage_paths/test/": { status: 400, json: { path: ["Invalid path"] } } },
    { label: "invalid template" },
  ),
  tool(
    "test_storage_path",
    { path: "{title}", document: 4 },
    { "POST /api/storage_paths/test/": { status: 204 } },
    { label: "no content" },
  ),

  ...postCases("rotate_documents", "/api/documents/rotate/", [
    ["explicit documents", { documents: [1, 2], degrees: 90 }],
    ["negative degrees", { documents: [1], degrees: -270 }],
    [
      "select all with filters",
      { all: true, filters: { tags__id__all: [3] }, excluded_documents: [8, 9], degrees: 180 },
    ],
    ["all false", { all: false, documents: [], degrees: 0 }],
    [
      "nested filters",
      { all: true, filters: { a: { b: [1, { c: null }] }, d: "x" }, degrees: 90.5 },
    ],
  ]),
  ...postCases("merge_documents", "/api/documents/merge/", [
    ["two documents", { documents: [1, 2] }],
    [
      "all options",
      {
        documents: [3, 1, 2],
        metadata_document_id: 1,
        delete_originals: true,
        archive_fallback: false,
      },
    ],
    ["empty list", { documents: [], delete_originals: false }],
  ]),
  ...postCases("merge_documents_as_versions", "/api/documents/merge_as_versions/", [
    ["with label", { documents: [10, 11], root_document_id: 10, version_label: "signed" }],
    ["without label", { documents: [10, 11, 12], root_document_id: 11 }],
    ["empty label", { documents: [10, 11], root_document_id: 10, version_label: "" }],
  ]),
  ...postCases("edit_pdf_document", "/api/documents/edit_pdf/", [
    [
      "operations",
      {
        documents: [3],
        operations: [{ page: 2, rotate: 90 }, { page: 1, doc: 1 }, {}],
        delete_original: true,
        update_document: false,
        include_metadata: true,
      },
    ],
    ["minimal", { documents: [3], operations: [] }],
    [
      "odd operation values",
      { documents: [3], operations: [{ page: null, x: [1, "a", { b: 1 }] }] },
    ],
  ]),
  ...postCases("remove_document_password", "/api/documents/remove_password/", [
    [
      "all options",
      {
        documents: [3, 4],
        password: "s3cret",
        update_document: true,
        delete_original: false,
        include_metadata: true,
      },
    ],
    ["password only", { documents: [3], password: "" }],
    ["unicode password", { documents: [3], password: 'pässwörd "q" \\ 😀' }],
  ]),
  ...postCases("reprocess_documents", "/api/documents/reprocess/", [
    ["explicit documents", { documents: [1, 2] }],
    ["remote ocr", { documents: [1, 2], remote_ocr: true }],
    [
      "select all",
      { all: true, filters: { tags__id__all: [3] }, excluded_documents: [8], remote_ocr: false },
    ],
    ["no selection", {}],
  ]),

  tool(
    "get_document_history",
    { id: 5 },
    plain("GET /api/documents/5/history/", J([{ id: 1, action: "update" }])),
    { label: "read-only mode", env: { PAPERLESS_READ_ONLY: "true" } },
  ),
  tool("find_document_pages", { id: 7, query: "total" }, download(7, pdf(invoice)), {
    label: "read-only mode",
    env: { PAPERLESS_READ_ONLY: "true" },
    transports: ["stdio"],
  }),
  tool(
    "get_selection_data",
    { documents: [1] },
    { "POST /api/documents/selection_data/": J({ ok: true }) },
    { label: "read-only mode", env: { PAPERLESS_READ_ONLY: "true" } },
  ),
  tool(
    "test_storage_path",
    { path: "{title}", document: 4 },
    { "POST /api/storage_paths/test/": J("x") },
    { label: "read-only mode", env: { PAPERLESS_READ_ONLY: "true" } },
  ),
  tool(
    "get_document_thumbnail",
    { id: 7 },
    plain("GET /api/documents/7/thumb/", { body: WEBP, headers: { "content-type": "image/webp" } }),
    { label: "read-only mode", env: { PAPERLESS_READ_ONLY: "true" } },
  ),
  tool("get_document_history", { id: 5 }, plain("GET /api/documents/5/history/", J([])), {
    label: "only the documents toolset",
    env: { PAPERLESS_TOOLSETS: "documents" },
  }),
  tool(
    "rotate_documents",
    { documents: [1], degrees: 90 },
    { "POST /api/documents/rotate/": J(queued) },
    {
      label: "disabled tools do not hide the others",
      env: { PAPERLESS_DISABLED_TOOLS: "merge_documents" },
    },
  ),
];

const latin = (buffer) => buffer.toString("latin1");
const fromLatin = (text) => Buffer.from(text, "latin1");
const damaged = {
  truncated: three.subarray(0, Math.floor(three.length * 0.6)),
  "header only": Buffer.from("%PDF-1.4\n%%EOF\n"),
  "wrong startxref": fromLatin(latin(three).replace(/startxref\n\d+/, "startxref\n12")),
  "no trailer root": fromLatin(latin(three).replace("/Root", "/Rxot")),
  "leading junk": Buffer.concat([Buffer.from("junk before the header\n"), three]),
};
const flat = await makePdf(["page one", "page two", "page three"], { useObjectStreams: false });
const classic = fromLatin(
  rawPdf([
    [1, "<< /Type /Catalog /Pages 2 0 R >>"],
    [
      2,
      "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 /MediaBox [0 0 400 400] /Resources << /Font << /F1 6 0 R >> >> >>",
    ],
    [3, "<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>"],
    [4, "<< /Type /Page /Parent 2 0 R /Contents 8 0 R >>"],
    [5, "<< /Type /Page /Parent 2 0 R /Contents 9 0 R >>"],
    [6, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"],
    [7, stream("page one")],
    [8, stream("page two")],
    [9, stream("page three")],
  ]).toString("latin1"),
);
const edit = (body, ...steps) =>
  fromLatin(steps.reduce((text, [from, to]) => text.replace(from, to), latin(body)));
const recoverable = {
  "no trailer root (classic)": edit(classic, ["/Root", "/Rxot"]),
  "no trailer root (flat)": edit(flat, ["/Root", "/Rxot"]),
  "trailer root points nowhere": edit(three, [/\/Root \d+ 0 R/, "/Root 99 0 R"]),
  "trailer root points to the page tree": edit(classic, ["/Root 1 0 R", "/Root 2 0 R"]),
  "trailer root points to a page": edit(classic, ["/Root 1 0 R", "/Root 3 0 R"]),
  "no trailer at all": edit(classic, [/trailer[\s\S]*$/, ""]),
  "no xref and no trailer": edit(classic, [/xref\n0 [\s\S]*$/, ""]),
  "no startxref and no eof": edit(classic, [/startxref\n\d+\n%%EOF\n?$/, ""]),
  "no eof marker": edit(flat, [/%%EOF\s*$/, ""]),
  "xref offsets zeroed": edit(classic, [/\d{10} 00000 n/g, "0000000000 00000 n"]),
  "xref offsets shifted": edit(classic, [
    /(\d{10}) 00000 n/g,
    (_, n) => `${String(Number(n) + 7).padStart(10, "0")} 00000 n`,
  ]),
  "startxref beyond the file": edit(classic, [/startxref\n\d+/, "startxref\n99999999"]),
  "xref entry count wrong": edit(classic, [/xref\n0 \d+/, "xref\n0 2"]),
  "binary junk before the header": Buffer.concat([
    Buffer.from([0, 255, 254, 1]),
    Buffer.from("garbage\r\n"),
    classic,
  ]),
  "junk after the last eof": Buffer.concat([classic, Buffer.from("\n\0\0trailing garbage\n")]),
  "crlf line endings": edit(classic, [/\r?\n/g, "\r\n"]),
  "cr line endings": edit(classic, [/\r?\n/g, "\r"]),
  "no endobj": edit(classic, [/endobj/g, ""]),
  "catalog object renumbered": edit(classic, ["\n1 0 obj", "\n11 0 obj"]),
  "stream length too short": edit(classic, [/\/Length \d+/g, "/Length 5"]),
  "stream length too short (flat)": edit(flat, [/\/Length \d+/g, "/Length 5"]),
  "no page count": edit(classic, [/\/Count \d+/g, ""]),
  "page count too big": edit(classic, [/\/Count \d+/g, "/Count 99"]),
  "page count too small": edit(classic, [/\/Count 3/g, "/Count 1"]),
  "dangling page reference": edit(classic, ["/Kids [3 0 R", "/Kids [33 0 R 3 0 R"]),
  "missing page object": edit(classic, ["4 0 obj", "44 0 obj"]),
  "missing content stream": edit(classic, ["9 0 obj", "99 0 obj"]),
  "missing font object": edit(classic, ["6 0 obj", "66 0 obj"]),
  "duplicate page reference": edit(classic, [
    "/Kids [3 0 R 4 0 R 5 0 R]",
    "/Kids [3 0 R 3 0 R 4 0 R 5 0 R]",
  ]),
  "object redefined after the xref": fromLatin(
    `${latin(classic)}2 0 obj\n<< /Type /Pages /Kids [5 0 R 3 0 R] /Count 2 /MediaBox [0 0 400 400] /Resources << /Font << /F1 6 0 R >> >> >>\nendobj\n`,
  ),
  "comment between objects": edit(classic, ["1 0 obj\n", "% a comment line\n1 0 obj\n"]),
  "binary comment after the header": edit(classic, ["%PDF-1.4\n", "%PDF-1.4\n%\xe2\xe3\xcf\xd3\n"]),
  "truncated without the last page": flat.subarray(
    0,
    latin(flat).lastIndexOf(
      "endobj",
      latin(flat).indexOf("/Type /Page", latin(flat).lastIndexOf("/Type /Page")),
    ),
  ),
};
const refused = {
  "header only": damaged["header only"],
  "catalog without a type": edit(classic, ["/Type /Catalog ", ""]),
  "page tree without a type": edit(classic, ["/Type /Pages ", ""]),
  "pages without a type": edit(classic, [/\/Type \/Page /g, ""]),
  "catalog without pages": edit(classic, ["/Pages 2 0 R", ""]),
  "pages entry is a number": edit(classic, ["/Pages 2 0 R", "/Pages 5"]),
  "pages entry is an array": edit(classic, ["/Pages 2 0 R", "/Pages [2 0 R]"]),
  "page tree without kids": edit(classic, ["/Kids [3 0 R 4 0 R 5 0 R]", ""]),
  "kids is a dictionary": edit(classic, ["/Kids [3 0 R 4 0 R 5 0 R]", "/Kids << >>"]),
  "page tree contains itself": edit(classic, ["/Kids [", "/Kids [2 0 R "]),
  "empty kids": edit(classic, ["/Kids [3 0 R 4 0 R 5 0 R]", "/Kids []"]),
};
const lenient = {
  truncated: [
    damaged.truncated,
    "pdf-lib reports its own parser position in the error text (line, column, offset); the Rust helper reports lopdf's error",
  ],
  "truncated in an object stream": [
    edit(three, [/endstream/g, ""]),
    "pdf-lib finds no catalog because the object stream is unreadable and says so with a TypeError; the Rust helper reports lopdf's parse error",
  ],
  "truncated classic file": [
    classic.subarray(0, Math.floor(classic.length * 0.6)),
    "pdf-lib refuses a file cut inside an object with its own parser position in the text; the Rust helper recovers the complete pages instead",
  ],
  "truncated inside the trailer": [
    flat.subarray(0, latin(flat).indexOf("trailer") + 10),
    "pdf-lib refuses a trailer cut in half; the Rust helper recovers all pages instead",
  ],
  "cut at the startxref keyword": [
    flat.subarray(0, latin(flat).indexOf("startxref") + 9),
    "pdf-lib fails to parse the missing startxref offset; the Rust helper recovers all pages instead",
  ],
  "cut in half": [
    flat.subarray(0, Math.floor(flat.length / 2)),
    "pdf-lib refuses a file cut inside an object with its own parser position in the text; the Rust helper recovers the complete pages instead",
  ],
  "header without a version": [
    edit(classic, ["%PDF-1.4", "%PDF-"]),
    "pdf-lib fails to parse the version number; the Rust helper does not need it",
  ],
};
for (const [label, body] of Object.entries(damaged)) {
  cases.push(
    tool("find_document_pages", { id: 7, query: "page" }, download(7, pdf(body)), {
      label: `damaged pdf: ${label}`,
    }),
  );
}
for (const [label, body] of Object.entries(refused)) {
  cases.push(
    tool(
      "extract_document_pages",
      { id: 5, pages: [1], output_path: out(`refused-${label.replace(/\W+/g, "-")}.pdf`) },
      download(5, pdf(body)),
      { label: `damaged pdf refused like pdf-lib: ${label}`, transports: ["stdio"] },
    ),
  );
}
for (const [label, [body, known]] of Object.entries(lenient)) {
  cases.push(
    tool(
      "extract_document_pages",
      { id: 5, pages: [1], output_path: out(`lenient-${label.replace(/\W+/g, "-")}.pdf`) },
      download(5, pdf(body)),
      { label: `damaged pdf: ${label}`, transports: ["stdio"], known },
    ),
  );
}

cases.push(
  tool(
    "find_document_pages",
    { id: 7, query: "visible" },
    download(
      7,
      pdf(await makePdf(["visible text and a very long tail of words that run off the page edge"])),
    ),
    {
      label: "text running past the page edge",
      known:
        "pdf.js drops glyphs outside the page box, pdf-inspector keeps the whole text run; shared text backend",
    },
  ),
  tool(
    "find_document_pages",
    { id: 7, query: "off the page edge" },
    download(
      7,
      pdf(await makePdf(["visible text and a very long tail of words that run off the page edge"])),
    ),
    {
      label: "match inside the part past the page edge",
      known:
        "pdf.js drops glyphs outside the page box, pdf-inspector keeps the whole text run; shared text backend",
    },
  ),
);

const fixtureDir = join(import.meta.dirname, "..", "..", "tests", "fixtures", "pdf");
for (const file of readdirSync(fixtureDir).filter((f) => f.endsWith(".pdf"))) {
  const body = readFileSync(join(fixtureDir, file));
  const label = file.replace(/\.pdf$/, "");
  cases.push(
    tool("find_document_pages", { id: 7, query: "beta" }, download(7, pdf(body)), {
      label: `fixture ${label}`,
    }),
  );
  if (label !== "plain")
    cases.push(
      tool(
        "extract_document_pages",
        { id: 5, pages: [1], output_path: out(`fixture-${label}.pdf`) },
        download(5, pdf(body)),
        { label: `fixture ${label}`, transports: ["stdio"] },
      ),
    );
}

const hidden = (name, args, label, env, extra = {}) => ({
  name: `${name}: ${label}`,
  method: "tools/call",
  params: { name, arguments: args },
  routes: {},
  env,
  ...extra,
});

for (const name of [
  "rotate_documents",
  "merge_documents",
  "merge_documents_as_versions",
  "edit_pdf_document",
  "remove_document_password",
  "reprocess_documents",
  "set_document_version_label",
  "delete_document_version",
]) {
  cases.push(
    hidden(name, { documents: [1] }, "hidden in read-only mode", { PAPERLESS_READ_ONLY: "true" }),
  );
}
for (const name of [
  "upload_document_version",
  "bulk_download_documents",
  "extract_document_pages",
]) {
  cases.push(
    hidden(
      name,
      { id: 1 },
      "hidden in read-only mode",
      { PAPERLESS_READ_ONLY: "true" },
      { transports: ["stdio"] },
    ),
  );
}
cases.push(
  hidden(
    "extract_document_pages",
    { id: 5, pages: [1], output_path: out("http.pdf") },
    "not registered over http",
    {},
    { transports: ["http"] },
  ),
  hidden(
    "bulk_download_documents",
    { documents: [1], output_path: out("http.zip") },
    "not registered over http",
    {},
    { transports: ["http"] },
  ),
  hidden(
    "upload_document_version",
    { id: 1, file_path: out("http.bin") },
    "not registered over http",
    {},
    { transports: ["http"] },
  ),
  hidden("get_document_history", { id: 1 }, "hidden by another toolset", {
    PAPERLESS_TOOLSETS: "core",
  }),
  hidden("find_document_pages", { id: 1, query: "x" }, "hidden by another toolset", {
    PAPERLESS_TOOLSETS: "core",
  }),
  hidden("rotate_documents", { documents: [1], degrees: 90 }, "disabled", {
    PAPERLESS_DISABLED_TOOLS: "rotate_documents",
  }),
);

async function analyse(bytes, unpdf) {
  const doc = await PDFDocument.load(bytes);
  const pages = doc.getPages().map((p) => ({
    size: p.getSize(),
    rotation: p.getRotation().angle,
  }));
  const { text } = await unpdf.extractText(new Uint8Array(bytes));
  return { pages, text: text.map((t) => t.replace(/\s+/g, " ").trim()) };
}

export async function suite(h, module) {
  const unpdf = await import(
    pathToFileURL(join(nodeRoot(), "node_modules", "unpdf", "dist", "index.mjs"))
  );
  const mixed = await mixedPdf();
  const scenarios = [
    ["pages in the given order", { pages: [3, 1] }, three],
    ["every page", { pages: [1, 2, 3] }, three],
    ["duplicated pages", { pages: [2, 2, 1, 2] }, three],
    ["single page of one", { pages: [1] }, await makePdf(["only page"])],
    ["mixed sizes and rotation", { pages: [3, 2, 1] }, mixed],
    ["document without pages", { pages: [1] }, await makePdf([])],
    ["damaged: wrong startxref", { pages: [3, 1] }, damaged["wrong startxref"]],
    ["damaged: leading junk", { pages: [2] }, damaged["leading junk"]],
    ["damaged: no trailer root", { pages: [3, 1] }, damaged["no trailer root"]],
    ...Object.entries(recoverable).map(([label, body]) => [
      `recovered: ${label}`,
      { pages: [1, 2] },
      body,
    ]),
    ["plain fixture", { pages: [2, 3] }, readFileSync(join(fixtureDir, "plain.pdf"))],
    ["original flag", { pages: [1], original: true }, three, "?original=true"],
    ["original false", { pages: [2], original: false }, three, "?original=false"],
    ["inherited page attributes", { pages: [2, 1] }, inheritedPdf],
    ["nested page tree", { pages: [3, 1, 2] }, nestedPdf],
    ["integral float page numbers", { pages: [2.0, 1.0] }, three],
    [
      "many pages",
      { pages: [1, 2, 3, 4, 5, 6, 7, 8] },
      await makePdf([1, 2, 3, 4, 5, 6, 7, 8].map((n) => `page number ${n}`)),
    ],
  ];
  for (const [label, extra, body, qs = ""] of scenarios) {
    const name = `extract_document_pages writes the same pages: ${label}`;
    if (h.only && !name.includes(h.only)) continue;
    const target = out(`suite-${label.replace(/\W+/g, "-")}.pdf`);
    const args = { id: 5, output_path: target, ...extra };
    const pair = await h.getPair({}, "stdio");
    const seen = {};
    try {
      for (const impl of ["node", "rust"]) {
        rmSync(target, { force: true });
        h.mock.reset([...Object.entries(download(5, pdf(body), qs)), ...h.DEFAULT_ROUTES]);
        const res = await h.perform(pair[impl].rpc, { tool: "extract_document_pages", args });
        const log = h.mock.takeLog();
        const text = res.result?.content?.[0]?.text;
        const payload = res.result && !res.result.isError ? JSON.parse(text) : res;
        const bytes = payload.bytes;
        delete payload.bytes;
        seen[impl] = {
          payload,
          log,
          bytesIsPositive: typeof bytes === "number" && bytes > 0,
          written: existsSync(target) ? await analyse(readFileSync(target), unpdf) : null,
          writtenSize: existsSync(target) ? readFileSync(target).length : -1,
          isError: res.result?.isError,
        };
        if (seen[impl].written && seen[impl].writtenSize !== bytes)
          seen[impl].payload.bytesMismatch = [seen[impl].writtenSize, bytes];
        delete seen[impl].writtenSize;
      }
    } catch (e) {
      h.record(module, name, "fail", String(e.stack ?? e));
      continue;
    }
    if (h.same(seen.node, seen.rust) && seen.node.written && !seen.node.isError)
      h.record(module, name, "pass");
    else
      h.record(
        module,
        name,
        "fail",
        `${h.diff(seen.node, seen.rust)}\nnode wrote: ${JSON.stringify(seen.node.written)}`,
      );
  }

  const zip = Buffer.from(Array.from({ length: 70000 }, (_, i) => (i * 31) % 256));
  const name = "bulk_download_documents writes the body byte for byte";
  if (!h.only || name.includes(h.only)) {
    const target = out("suite.zip");
    const written = {};
    try {
      const pair = await h.getPair({}, "stdio");
      for (const impl of ["node", "rust"]) {
        rmSync(target, { force: true });
        h.mock.reset([
          [
            "POST /api/documents/bulk_download/",
            { body: zip, headers: { "content-type": "application/zip" } },
          ],
          ...h.DEFAULT_ROUTES,
        ]);
        await h.perform(pair[impl].rpc, {
          tool: "bulk_download_documents",
          args: { documents: [1], output_path: target },
        });
        written[impl] = readFileSync(target);
      }
      if (written.node.equals(zip) && written.rust.equals(zip)) h.record(module, name, "pass");
      else h.record(module, name, "fail", "written files differ from the served body");
    } catch (e) {
      h.record(module, name, "fail", String(e.stack ?? e));
    }
  }

  mkdirSync(scratch, { recursive: true });
  rmSync(scratch, { recursive: true, force: true });
}
