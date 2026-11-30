import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { z } from "zod";
import { readFile } from "node:fs/promises";
import { buildQS, ok, err, image, file, summarizeDocs } from "../paperless/format.js";
import type { PaperlessClient } from "../paperless/client.js";

const MAX_IMAGE_BYTES = 5 * 1024 * 1024;
const MAX_FILE_BYTES = 10 * 1024 * 1024;
const IMAGE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];

function imageTooLarge(size: number) {
  return new Error(
    `image is ${size} bytes, over the ${MAX_IMAGE_BYTES} byte limit; use get_document_thumbnail for a smaller preview`,
  );
}

function fileTooLarge(size: number) {
  return new Error(
    `file is ${size} bytes, over the ${MAX_FILE_BYTES} byte limit for as_file; use get_document for the OCR text or find_document_pages to locate text`,
  );
}

const permissionGrant = z.object({
  users: z.array(z.number()).optional().describe("User IDs"),
  groups: z.array(z.number()).optional().describe("Group IDs"),
});
const permissionMap = z.object({
  view: permissionGrant.optional(),
  change: permissionGrant.optional(),
});
const ownerField = z
  .number()
  .nullable()
  .optional()
  .describe("Owner user ID, or null to make it unowned (visible to everyone)");
const setPermissionsField = permissionMap
  .optional()
  .describe("Grant view (read) and change (edit) access to users and groups");
const triggerSourceField = z.enum([
  "scheduled",
  "web_ui",
  "api_upload",
  "folder_consume",
  "email_consume",
  "system",
  "manual",
]);
const V9_TASK_NAMES: Record<string, string> = {
  sanity_check: "check_sanity",
  llm_index: "llmindex_update",
};
const V9_TRIGGER_TYPES: Record<z.infer<typeof triggerSourceField>, string> = {
  scheduled: "scheduled_task",
  system: "auto_task",
  folder_consume: "auto_task",
  email_consume: "auto_task",
  web_ui: "manual_task",
  api_upload: "manual_task",
  manual: "manual_task",
};

const V9_ACCEPT = { Accept: "application/json; version=9" };

const savedViewIcon = z
  .enum([
    "archive",
    "bank",
    "basket",
    "bell",
    "bookmark",
    "boxes",
    "briefcase",
    "building",
    "calculator",
    "calendar",
    "camera",
    "card-checklist",
    "cash",
    "chat-left-text",
    "check-circle",
    "clipboard",
    "clock-history",
    "credit-card",
    "download",
    "envelope",
    "exclamation-triangle",
    "file-earmark",
    "file-earmark-check",
    "file-earmark-lock",
    "file-earmark-medical",
    "file-earmark-person",
    "file-earmark-spreadsheet",
    "file-text",
    "files",
    "folder",
    "funnel",
    "gear",
    "globe2",
    "hash",
    "heart",
    "house",
    "inbox",
    "journals",
    "list-task",
    "newspaper",
    "paperclip",
    "people",
    "person",
    "printer",
    "receipt",
    "safe",
    "search",
    "send",
    "shop",
    "stack",
    "stars",
    "tag",
    "tags",
    "telephone",
    "truck",
    "upc-scan",
    "wallet2",
  ])
  .optional()
  .describe("Icon shown for the view (server default funnel). Paperless-ngx 3.1+");

export function registerCoreTools(server: McpServer, client: PaperlessClient) {
  // --- System ---

  server.tool("get_status", "Get Paperless-ngx server status", {}, async () => {
    try {
      return ok(await client.fetch("/api/status/"));
    } catch (e) {
      return err(e);
    }
  });

  server.tool(
    "get_statistics",
    "Get document statistics (total count, inbox count, etc.)",
    {},
    async () => {
      try {
        return ok(await client.fetch("/api/statistics/"));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "list_tasks",
    "List background tasks (consumption, etc.). The response is passed through in the shape of the negotiated API version: v9 returns a plain array with task_name, type and uppercase status; v10 (Paperless-ngx 3.0+) returns a paginated { count, next, previous, results } with task_type, trigger_source and lowercase status. Filters use v10 names and are translated for v9.",
    {
      task_id: z
        .string()
        .optional()
        .describe(
          "Celery task UUID, e.g. as returned by upload or, on Paperless-ngx 3.5+, by bulk edits",
        ),
      task_type: z
        .string()
        .optional()
        .describe(
          "e.g. consume_file, train_classifier, sanity_check, index_optimize, llm_index, bulk_update or bulk_delete (bulk edits on Paperless-ngx 3.5+)",
        ),
      trigger_source: triggerSourceField
        .optional()
        .describe("What started the task (v9 only distinguishes scheduled/auto/manual)"),
      status: z
        .string()
        .optional()
        .describe(
          "pending, started, success, failure or revoked. Lowercased under v10; under v9 sent as given, which must be lowercase on Paperless-ngx 3.x and uppercase (e.g. SUCCESS) on 2.x",
        ),
      acknowledged: z.boolean().optional(),
      page: z.number().optional().describe("v10 only; v9 is unpaginated"),
      page_size: z.number().optional().describe("v10 only; v9 is unpaginated"),
    },
    async ({ task_type, trigger_source, status, page, page_size, ...params }) => {
      try {
        const v10 = (await client.resolveApiVersion()) >= 10;
        const query = v10
          ? { ...params, status: status?.toLowerCase(), task_type, trigger_source, page, page_size }
          : {
              ...params,
              status,
              task_name: task_type && (V9_TASK_NAMES[task_type] ?? task_type),
              type: trigger_source && V9_TRIGGER_TYPES[trigger_source],
            };
        return ok(await client.fetch(`/api/tasks/${buildQS(query)}`));
      } catch (e) {
        return err(e);
      }
    },
  );

  // --- Search ---

  server.tool(
    "search_documents",
    "Full-text search across all documents. Returns metadata only (no OCR content) — use get_document or get_documents for full text. This is Paperless's global search and returns at most 3 documents; on 3.x it does simple text matching without field syntax. Use list_documents with query for field searches such as barcodes:.",
    {
      query: z.string().describe("Search query"),
      db_only: z.boolean().optional().describe("Search database only, skip full-text index"),
    },
    async ({ query, db_only }) => {
      try {
        return ok(summarizeDocs(await client.fetch(`/api/search/${buildQS({ query, db_only })}`)));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "search_autocomplete",
    "Get autocomplete suggestions for a search term",
    {
      term: z.string().describe("Partial search term"),
      limit: z.number().optional(),
    },
    async ({ term, limit }) => {
      try {
        return ok(await client.fetch(`/api/search/autocomplete/${buildQS({ term, limit })}`));
      } catch (e) {
        return err(e);
      }
    },
  );

  // --- Documents ---

  server.tool(
    "list_documents",
    "List documents with optional filtering, searching and pagination. Returns metadata only (no OCR content) — use get_document or get_documents for full text.",
    {
      page: z.number().optional(),
      page_size: z.number().optional(),
      query: z
        .string()
        .optional()
        .describe(
          'Full-text search query. Advanced syntax: AND/OR/NOT in capitals, "exact phrase", field:value such as title:invoice, tag:bills, correspondent:"acme corp", notes.note:text, custom_fields.value:text. With Paperless-ngx 3.3+ and barcode storage enabled (update_config barcode_store_values), barcodes:<value> (same as barcodes.value:) and barcodes.format:<type> (e.g. barcodes.format:qrcode) search stored barcode contents; the barcodes themselves are listed by get_document_metadata',
        ),
      title__icontains: z.string().optional(),
      correspondent__id: z.number().optional(),
      correspondent__id__in: z
        .array(z.number())
        .optional()
        .describe("Must have one of these correspondents"),
      document_type__id: z.number().optional(),
      document_type__id__in: z
        .array(z.number())
        .optional()
        .describe("Must have one of these document types"),
      storage_path__id: z.number().optional(),
      tags__id__all: z.array(z.number()).optional().describe("Must have ALL these tags"),
      tags__id__in: z.array(z.number()).optional().describe("Must have at least one of these tags"),
      is_in_inbox: z.boolean().optional(),
      has_duplicates: z
        .boolean()
        .optional()
        .describe(
          "true: only documents that share their content (same original or archive checksum) with another document you can view, trashed ones included; false: only those that do not. Paperless-ngx 3.2+; get_document lists a document's duplicate_documents",
        ),
      created__date__gt: z.string().optional().describe("Created after (YYYY-MM-DD), exclusive"),
      created__date__gte: z
        .string()
        .optional()
        .describe("Created on or after (YYYY-MM-DD), inclusive"),
      created__date__lt: z.string().optional().describe("Created before (YYYY-MM-DD), exclusive"),
      created__date__lte: z
        .string()
        .optional()
        .describe("Created on or before (YYYY-MM-DD), inclusive"),
      added__date__gt: z.string().optional().describe("Added after (YYYY-MM-DD), exclusive"),
      added__date__gte: z.string().optional().describe("Added on or after (YYYY-MM-DD), inclusive"),
      added__date__lt: z.string().optional().describe("Added before (YYYY-MM-DD), exclusive"),
      added__date__lte: z
        .string()
        .optional()
        .describe("Added on or before (YYYY-MM-DD), inclusive"),
      custom_field_query: z
        .string()
        .optional()
        .describe(
          'JSON custom field query expression, e.g. ["Betrag", "gt", 100] or ["AND", [["Steuerjahr", "exact", "2025"], ["Betrag", "exists", true]]]. Date fields also accept relative expressions that are resolved when the query runs (Paperless-ngx 3.4+), e.g. ["Ablauf", "range", ["today", "in 30 days"]] or ["Ablauf", "lt", "1 month ago"]',
        ),
      ordering: z.string().optional().describe("Field to order by, prefix with - for descending"),
    },
    async (params) => {
      try {
        return ok(summarizeDocs(await client.fetch(`/api/documents/${buildQS(params)}`)));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "get_document",
    "Get a single document by ID, including its full OCR text content and, on Paperless-ngx 3.x, duplicate_documents (other visible documents with the same content; only filled in here, not in list results)",
    { id: z.number().describe("Document ID") },
    async ({ id }) => {
      try {
        return ok(await client.fetch(`/api/documents/${id}/`));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "download_document",
    "Download a document's content. Text files are returned as text and PNG/JPEG/GIF/WebP images (up to 5 MB) as image content; image documents are usually archived as PDF, so pass original: true to get the image; other binary files such as PDFs return only their size, or with as_file: true the file itself (up to 10 MB) as an embedded resource. For PDFs use get_document_thumbnail to see the first page, find_document_pages to locate text, or get_document for the OCR text.",
    {
      id: z.number().describe("Document ID"),
      original: z.boolean().optional().describe("Download original instead of archived version"),
      as_file: z
        .boolean()
        .optional()
        .describe(
          "Return binary files such as PDFs as an embedded resource (base64 blob) instead of the size summary. Needs a client that can handle embedded binary resources",
        ),
    },
    async ({ id, original, as_file }) => {
      try {
        const res = await client.download(`/api/documents/${id}/download/${buildQS({ original })}`);
        if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
        const ct = res.headers.get("content-type") || "";
        if (ct.includes("text") || ct.includes("json") || ct.includes("xml")) {
          return ok({ content_type: ct, content: await res.text() });
        }
        const mime = ct.split(";")[0].trim().toLowerCase();
        if (IMAGE_TYPES.includes(mime)) {
          const declared = Number(res.headers.get("content-length") || 0);
          if (declared > MAX_IMAGE_BYTES) {
            await res.body?.cancel();
            throw imageTooLarge(declared);
          }
          const buf = await res.arrayBuffer();
          if (buf.byteLength > MAX_IMAGE_BYTES) throw imageTooLarge(buf.byteLength);
          return image(buf, mime);
        }
        if (as_file) {
          const declared = Number(res.headers.get("content-length") || 0);
          if (declared > MAX_FILE_BYTES) {
            await res.body?.cancel();
            throw fileTooLarge(declared);
          }
          const buf = await res.arrayBuffer();
          if (buf.byteLength > MAX_FILE_BYTES) throw fileTooLarge(buf.byteLength);
          return file(
            buf,
            mime || "application/octet-stream",
            `paperless://documents/${id}/download${buildQS({ original })}`,
          );
        }
        const buf = await res.arrayBuffer();
        return ok({
          content_type: ct,
          size: buf.byteLength,
          note: "Binary file, content not shown. Use the Paperless web UI to view this document.",
        });
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "update_document",
    "Update a document's metadata",
    {
      id: z.number().describe("Document ID"),
      title: z.string().optional(),
      correspondent: z.number().nullable().optional().describe("Correspondent ID or null to clear"),
      document_type: z.number().nullable().optional().describe("Document type ID or null to clear"),
      storage_path: z.number().nullable().optional().describe("Storage path ID or null to clear"),
      tags: z.array(z.number()).optional().describe("Replace all tags with these IDs"),
      archive_serial_number: z.number().nullable().optional(),
      created: z.string().optional().describe("Created date (YYYY-MM-DD)"),
      custom_fields: z
        .array(z.object({ field: z.number(), value: z.unknown().optional() }))
        .optional(),
    },
    async ({ id, ...body }) => {
      try {
        return ok(
          summarizeDocs(
            await client.fetch(`/api/documents/${id}/`, {
              method: "PATCH",
              body: JSON.stringify(body),
            }),
          ),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "delete_document",
    "Delete a document",
    { id: z.number().describe("Document ID") },
    async ({ id }) => {
      try {
        return ok(await client.fetch(`/api/documents/${id}/`, { method: "DELETE" }));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "upload_document",
    "Upload a document from a local file path",
    {
      file_path: z.string().describe("Absolute path to the file on disk"),
      title: z.string().optional(),
      correspondent: z.number().optional(),
      document_type: z.number().optional(),
      storage_path: z.number().optional(),
      tags: z.array(z.number()).optional(),
      archive_serial_number: z.number().optional(),
      created: z.string().optional().describe("Created date (YYYY-MM-DD)"),
    },
    async ({
      file_path,
      title,
      correspondent,
      document_type,
      storage_path,
      tags,
      archive_serial_number,
      created,
    }) => {
      try {
        const fileData = await readFile(file_path);
        const filename = file_path.split("/").pop() || "document";
        const form = new FormData();
        form.append("document", new Blob([fileData]), filename);
        if (title !== undefined) form.append("title", title);
        if (correspondent !== undefined) form.append("correspondent", String(correspondent));
        if (document_type !== undefined) form.append("document_type", String(document_type));
        if (storage_path !== undefined) form.append("storage_path", String(storage_path));
        if (archive_serial_number !== undefined)
          form.append("archive_serial_number", String(archive_serial_number));
        if (created !== undefined) form.append("created", created);
        if (tags) tags.forEach((t) => form.append("tags", String(t)));

        const res = await client.upload("/api/documents/post_document/", form);
        if (!res.ok) throw new Error(`${res.status}: ${await res.text()}`);
        return ok(
          await res.json().catch(() => ({ status: "accepted", task: res.headers.get("location") })),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "get_document_metadata",
    "Get metadata (original filename, checksum, dates, etc.) for a document. On Paperless-ngx 3.3+ with barcode storage enabled (update_config barcode_store_values), also lists the document's barcodes as { page, value, format }",
    { id: z.number().describe("Document ID") },
    async ({ id }) => {
      try {
        return ok(await client.fetch(`/api/documents/${id}/metadata/`));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "get_document_suggestions",
    "Get AI-generated suggestions for correspondent, type, tags, and dates",
    { id: z.number().describe("Document ID") },
    async ({ id }) => {
      try {
        return ok(await client.fetch(`/api/documents/${id}/suggestions/`));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "get_document_notes",
    "Get notes/comments on a document",
    { id: z.number().describe("Document ID") },
    async ({ id }) => {
      try {
        return ok(await client.fetch(`/api/documents/${id}/notes/`));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "add_document_note",
    "Add a note/comment to a document",
    {
      id: z.number().describe("Document ID"),
      note: z.string().describe("Note text"),
      format: z
        .enum(["plain", "markdown"])
        .optional()
        .describe("How the note is rendered (server default plain). Paperless-ngx 3.5+"),
    },
    async ({ id, note, format }) => {
      try {
        return ok(
          await client.fetch(`/api/documents/${id}/notes/`, {
            method: "POST",
            body: JSON.stringify(format === undefined ? { note } : { note, format }),
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "delete_document_note",
    "Delete a note from a document",
    {
      id: z.number().describe("Document ID"),
      note_id: z.number().describe("Note ID to delete"),
    },
    async ({ id, note_id }) => {
      try {
        return ok(
          await client.fetch(`/api/documents/${id}/notes/${buildQS({ id: note_id })}`, {
            method: "DELETE",
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  // --- Bulk Operations ---

  server.tool(
    "bulk_edit_documents",
    "Perform bulk operations on multiple documents by ID. Methods and parameters: set_correspondent { correspondent: id | null }; set_document_type { document_type: id | null }; set_storage_path { storage_path: id | null }; add_tag / remove_tag { tag: id }; modify_tags { add_tags: id[], remove_tags: id[] } (both required); modify_custom_fields { add_custom_fields: id[] | { id: value }, remove_custom_fields: id[] } (both required); set_permissions { set_permissions: { view, change } | null, owner?: id | null, merge?: boolean }; delete (moves to the trash); reprocess { remote_ocr?: boolean (3.1+) }; run_workflow { workflow: id, filter_documents?: boolean } (3.5+, see run_workflow); rotate { degrees }, merge, split { pages: '1-2,5' }, delete_pages { pages: number[] }, edit_pdf { operations } and remove_password { password } (3.0+ only), for which the dedicated tools are preferred on 3.0+. On Paperless-ngx 3.5+ every method is queued: the response is { result: \"OK\", task_id } and the change is applied in the background, so documents may not reflect it yet. Check the task with list_tasks (task_id) before relying on the result. Older servers apply the change before responding.",
    {
      documents: z.array(z.number()).describe("Array of document IDs"),
      method: z
        .string()
        .describe(
          "Operation: set_correspondent, set_document_type, set_storage_path, add_tag, remove_tag, modify_tags, modify_custom_fields, set_permissions, delete, reprocess, run_workflow, rotate, merge, split, delete_pages, edit_pdf, remove_password",
        ),
      parameters: z
        .record(z.string(), z.unknown())
        .optional()
        .describe("Operation-specific parameters"),
    },
    async ({ documents, method, parameters }) => {
      try {
        return ok(
          await client.fetch("/api/documents/bulk_edit/", {
            method: "POST",
            body: JSON.stringify({ documents, method, parameters: parameters || {} }),
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "bulk_set_object_permissions",
    "Set owner and/or view/change permissions on many tags, correspondents, document types or storage paths at once (e.g. share a whole taxonomy with a household group). Saved views and custom fields are not supported here — update those individually with set_permissions.",
    {
      object_type: z.enum(["tags", "correspondents", "document_types", "storage_paths"]),
      objects: z.array(z.number()).describe("IDs of the objects to update"),
      owner: ownerField,
      permissions: setPermissionsField,
      merge: z
        .boolean()
        .optional()
        .describe("Merge with existing permissions instead of replacing them (default false)"),
    },
    async ({ object_type, objects, owner, permissions, merge }) => {
      try {
        const body: Record<string, unknown> = {
          objects,
          object_type,
          operation: "set_permissions",
        };
        if (owner !== undefined) body.owner = owner;
        if (permissions !== undefined) body.permissions = permissions;
        if (merge !== undefined) body.merge = merge;
        return ok(
          await client.fetch("/api/bulk_edit_objects/", {
            method: "POST",
            body: JSON.stringify(body),
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool("get_next_asn", "Get the next available archive serial number", {}, async () => {
    try {
      return ok(await client.fetch("/api/documents/next_asn/"));
    } catch (e) {
      return err(e);
    }
  });

  // --- Correspondents ---

  server.tool(
    "list_correspondents",
    "List all correspondents (senders/recipients)",
    {
      page: z.number().optional(),
      page_size: z.number().optional(),
      name__icontains: z.string().optional(),
      ordering: z.string().optional(),
    },
    async (params) => {
      try {
        return ok(await client.fetch(`/api/correspondents/${buildQS(params)}`));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "get_correspondent",
    "Get a single correspondent by ID",
    { id: z.number() },
    async ({ id }) => {
      try {
        return ok(await client.fetch(`/api/correspondents/${id}/`));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "create_correspondent",
    "Create a new correspondent",
    {
      name: z.string(),
      match: z.string().optional().describe("Auto-matching pattern"),
      matching_algorithm: z
        .number()
        .optional()
        .describe("1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"),
      is_insensitive: z.boolean().optional(),
    },
    async (body) => {
      try {
        return ok(
          await client.fetch("/api/correspondents/", {
            method: "POST",
            body: JSON.stringify(body),
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "update_correspondent",
    "Update an existing correspondent (partial update)",
    {
      id: z.number(),
      name: z.string().optional(),
      match: z.string().optional().describe("Auto-matching pattern"),
      matching_algorithm: z
        .number()
        .optional()
        .describe("1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"),
      is_insensitive: z.boolean().optional(),
      owner: ownerField,
      set_permissions: setPermissionsField,
    },
    async ({ id, ...body }) => {
      try {
        return ok(
          await client.fetch(`/api/correspondents/${id}/`, {
            method: "PATCH",
            body: JSON.stringify(body),
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "delete_correspondent",
    "Delete a correspondent",
    { id: z.number() },
    async ({ id }) => {
      try {
        return ok(await client.fetch(`/api/correspondents/${id}/`, { method: "DELETE" }));
      } catch (e) {
        return err(e);
      }
    },
  );

  // --- Document Types ---

  server.tool(
    "list_document_types",
    "List all document types",
    {
      page: z.number().optional(),
      page_size: z.number().optional(),
      name__icontains: z.string().optional(),
      ordering: z.string().optional(),
    },
    async (params) => {
      try {
        return ok(await client.fetch(`/api/document_types/${buildQS(params)}`));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "get_document_type",
    "Get a single document type by ID",
    { id: z.number() },
    async ({ id }) => {
      try {
        return ok(await client.fetch(`/api/document_types/${id}/`));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "create_document_type",
    "Create a new document type",
    {
      name: z.string(),
      match: z.string().optional(),
      matching_algorithm: z
        .number()
        .optional()
        .describe("1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"),
      is_insensitive: z.boolean().optional(),
    },
    async (body) => {
      try {
        return ok(
          await client.fetch("/api/document_types/", {
            method: "POST",
            body: JSON.stringify(body),
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "update_document_type",
    "Update an existing document type (partial update)",
    {
      id: z.number(),
      name: z.string().optional(),
      match: z.string().optional(),
      matching_algorithm: z
        .number()
        .optional()
        .describe("1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"),
      is_insensitive: z.boolean().optional(),
      owner: ownerField,
      set_permissions: setPermissionsField,
    },
    async ({ id, ...body }) => {
      try {
        return ok(
          await client.fetch(`/api/document_types/${id}/`, {
            method: "PATCH",
            body: JSON.stringify(body),
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "delete_document_type",
    "Delete a document type",
    { id: z.number() },
    async ({ id }) => {
      try {
        return ok(await client.fetch(`/api/document_types/${id}/`, { method: "DELETE" }));
      } catch (e) {
        return err(e);
      }
    },
  );

  // --- Tags ---

  server.tool(
    "list_tags",
    "List all tags",
    {
      page: z.number().optional(),
      page_size: z.number().optional(),
      name__icontains: z.string().optional(),
      is_inbox_tag: z.boolean().optional(),
      ordering: z.string().optional(),
    },
    async (params) => {
      try {
        return ok(await client.fetch(`/api/tags/${buildQS(params)}`));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool("get_tag", "Get a single tag by ID", { id: z.number() }, async ({ id }) => {
    try {
      return ok(await client.fetch(`/api/tags/${id}/`));
    } catch (e) {
      return err(e);
    }
  });

  server.tool(
    "create_tag",
    "Create a new tag",
    {
      name: z.string(),
      color: z.string().optional().describe("Hex color like #ff0000"),
      is_inbox_tag: z.boolean().optional(),
      match: z.string().optional(),
      matching_algorithm: z
        .number()
        .optional()
        .describe("1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"),
      is_insensitive: z.boolean().optional(),
    },
    async (body) => {
      try {
        return ok(
          await client.fetch("/api/tags/", {
            method: "POST",
            body: JSON.stringify(body),
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "update_tag",
    "Update an existing tag (partial update)",
    {
      id: z.number(),
      name: z.string().optional(),
      color: z.string().optional().describe("Hex color like #ff0000"),
      is_inbox_tag: z.boolean().optional(),
      match: z.string().optional(),
      matching_algorithm: z
        .number()
        .optional()
        .describe("1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"),
      is_insensitive: z.boolean().optional(),
      owner: ownerField,
      set_permissions: setPermissionsField,
    },
    async ({ id, ...body }) => {
      try {
        return ok(
          await client.fetch(`/api/tags/${id}/`, {
            method: "PATCH",
            body: JSON.stringify(body),
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool("delete_tag", "Delete a tag", { id: z.number() }, async ({ id }) => {
    try {
      return ok(await client.fetch(`/api/tags/${id}/`, { method: "DELETE" }));
    } catch (e) {
      return err(e);
    }
  });

  // --- Saved Views ---

  server.tool(
    "list_saved_views",
    "List all saved views",
    {
      page: z.number().optional(),
      page_size: z.number().optional(),
    },
    async (params) => {
      try {
        return ok(await client.fetch(`/api/saved_views/${buildQS(params)}`));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "get_saved_view",
    "Get a single saved view by ID",
    { id: z.number() },
    async ({ id }) => {
      try {
        return ok(await client.fetch(`/api/saved_views/${id}/`));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "create_saved_view",
    "Create a new saved view. Always sent as API v9, even when another version is configured: Paperless-ngx 3.0+ dropped show_on_dashboard/show_in_sidebar from saved views in v10 and keeps them in the user's UI settings, which its v9 compatibility layer updates server-side and reports back.",
    {
      name: z.string(),
      filter_rules: z
        .array(z.object({ rule_type: z.number(), value: z.string() }))
        .describe(
          "Filter rules: rule_type is a Paperless filter code (e.g. 0=title contains, 3=correspondent id, 6=has tag, 19=ASN, 50=has duplicates on Paperless-ngx 3.2+); value is the matched value as a string.",
        ),
      icon: savedViewIcon,
      show_on_dashboard: z.boolean(),
      show_in_sidebar: z.boolean(),
      sort_field: z.string().optional().describe("Field to sort by, e.g. 'created'"),
      sort_reverse: z.boolean().optional(),
      page_size: z.number().optional(),
    },
    async (body) => {
      try {
        return ok(
          await client.fetch("/api/saved_views/", {
            method: "POST",
            body: JSON.stringify(body),
            headers: V9_ACCEPT,
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "update_saved_view",
    "Update an existing saved view (partial update). Always sent as API v9, even when another version is configured: Paperless-ngx 3.0+ dropped show_on_dashboard/show_in_sidebar from saved views in v10 and keeps them in the user's UI settings, which its v9 compatibility layer updates server-side and reports back.",
    {
      id: z.number(),
      name: z.string().optional(),
      filter_rules: z.array(z.object({ rule_type: z.number(), value: z.string() })).optional(),
      icon: savedViewIcon,
      show_on_dashboard: z.boolean().optional(),
      show_in_sidebar: z.boolean().optional(),
      sort_field: z.string().optional(),
      sort_reverse: z.boolean().optional(),
      page_size: z.number().optional(),
      owner: ownerField,
      set_permissions: setPermissionsField,
    },
    async ({ id, ...body }) => {
      try {
        return ok(
          await client.fetch(`/api/saved_views/${id}/`, {
            method: "PATCH",
            body: JSON.stringify(body),
            headers: V9_ACCEPT,
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  // --- Storage Paths ---

  server.tool(
    "list_storage_paths",
    "List all storage paths",
    {
      page: z.number().optional(),
      page_size: z.number().optional(),
      name__icontains: z.string().optional(),
    },
    async (params) => {
      try {
        return ok(await client.fetch(`/api/storage_paths/${buildQS(params)}`));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "get_storage_path",
    "Get a single storage path by ID",
    { id: z.number() },
    async ({ id }) => {
      try {
        return ok(await client.fetch(`/api/storage_paths/${id}/`));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "create_storage_path",
    "Create a new storage path",
    {
      name: z.string(),
      path: z
        .string()
        .describe(
          "Path template, e.g. '{{ owner_username }}/{{ correspondent }}/{{ created_year }}/{{ title }}'",
        ),
      match: z.string().optional(),
      matching_algorithm: z
        .number()
        .optional()
        .describe("1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"),
      is_insensitive: z.boolean().optional(),
    },
    async (body) => {
      try {
        return ok(
          await client.fetch("/api/storage_paths/", {
            method: "POST",
            body: JSON.stringify(body),
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "update_storage_path",
    "Update an existing storage path (partial update)",
    {
      id: z.number(),
      name: z.string().optional(),
      path: z.string().optional(),
      match: z.string().optional(),
      matching_algorithm: z
        .number()
        .optional()
        .describe("1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"),
      is_insensitive: z.boolean().optional(),
      owner: ownerField,
      set_permissions: setPermissionsField,
    },
    async ({ id, ...body }) => {
      try {
        return ok(
          await client.fetch(`/api/storage_paths/${id}/`, {
            method: "PATCH",
            body: JSON.stringify(body),
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "delete_storage_path",
    "Delete a storage path. Documents using it keep their files but lose the storage path assignment.",
    { id: z.number() },
    async ({ id }) => {
      try {
        return ok(await client.fetch(`/api/storage_paths/${id}/`, { method: "DELETE" }));
      } catch (e) {
        return err(e);
      }
    },
  );

  // --- Custom Fields ---

  server.tool(
    "list_custom_fields",
    "List all custom fields",
    {
      page: z.number().optional(),
      page_size: z.number().optional(),
    },
    async (params) => {
      try {
        return ok(await client.fetch(`/api/custom_fields/${buildQS(params)}`));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "get_custom_field",
    "Get a single custom field by ID",
    { id: z.number() },
    async ({ id }) => {
      try {
        return ok(await client.fetch(`/api/custom_fields/${id}/`));
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "create_custom_field",
    "Create a new custom field",
    {
      name: z.string(),
      data_type: z
        .enum([
          "string",
          "url",
          "date",
          "boolean",
          "integer",
          "float",
          "monetary",
          "documentlink",
          "select",
        ])
        .describe("Field data type"),
      extra_data: z
        .record(z.string(), z.unknown())
        .optional()
        .describe(
          "For 'select': { select_options: [{ label }] }. For 'monetary': { default_currency }",
        ),
    },
    async (body) => {
      try {
        return ok(
          await client.fetch("/api/custom_fields/", {
            method: "POST",
            body: JSON.stringify(body),
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );

  server.tool(
    "update_custom_field",
    "Update an existing custom field (partial update)",
    {
      id: z.number(),
      name: z.string().optional(),
      extra_data: z.record(z.string(), z.unknown()).optional(),
      owner: ownerField,
      set_permissions: setPermissionsField,
    },
    async ({ id, ...body }) => {
      try {
        return ok(
          await client.fetch(`/api/custom_fields/${id}/`, {
            method: "PATCH",
            body: JSON.stringify(body),
          }),
        );
      } catch (e) {
        return err(e);
      }
    },
  );
}
