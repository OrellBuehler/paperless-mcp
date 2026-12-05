use crate::prelude::*;

const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
const MAX_FILE_BYTES: usize = 10 * 1024 * 1024;
const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];
const V9_ACCEPT: &str = "application/json; version=9";

fn image_too_large(size: String) -> Error {
    Error::new(format!(
        "image is {size} bytes, over the {MAX_IMAGE_BYTES} byte limit; use get_document_thumbnail for a smaller preview"
    ))
}

fn file_too_large(size: String) -> Error {
    Error::new(format!(
        "file is {size} bytes, over the {MAX_FILE_BYTES} byte limit for as_file; use get_document for the OCR text or find_document_pages to locate text"
    ))
}

pub fn register(r: &mut Registry) {
    r.tool(
        "get_status",
        r#"Get Paperless-ngx server status"#,
        object(vec![]),
        |ctx, _a| async move { Ok(ok(ctx.client.get("/api/status/").await?)) },
    );

    r.tool(
        "get_statistics",
        r#"Get document statistics (total count, inbox count, etc.)"#,
        object(vec![]),
        |ctx, _a| async move { Ok(ok(ctx.client.get("/api/statistics/").await?)) },
    );

    r.tool(
        "list_tasks",
        r#"List background tasks (consumption, etc.). The response is passed through in the shape of the negotiated API version: v9 returns a plain array with task_name, type and uppercase status; v10 (Paperless-ngx 3.0+) returns a paginated { count, next, previous, results } with task_type, trigger_source and lowercase status. Filters use v10 names and are translated for v9."#,
        object(vec![
            ("task_id", string().optional().describe(r#"Celery task UUID, e.g. as returned by upload or, on Paperless-ngx 3.5+, by bulk edits"#)),
            ("task_type", string().optional().describe(r#"e.g. consume_file, train_classifier, sanity_check, index_optimize, llm_index, bulk_update or bulk_delete (bulk edits on Paperless-ngx 3.5+)"#)),
            ("trigger_source", string_enum(&["scheduled", "web_ui", "api_upload", "folder_consume", "email_consume", "system", "manual"]).optional().describe(r#"What started the task (v9 only distinguishes scheduled/auto/manual)"#)),
            ("status", string().optional().describe(r#"pending, started, success, failure or revoked. Lowercased under v10; under v9 sent as given, which must be lowercase on Paperless-ngx 3.x and uppercase (e.g. SUCCESS) on 2.x"#)),
            ("acknowledged", boolean().optional()),
            ("page", number().optional().describe(r#"v10 only; v9 is unpaginated"#)),
            ("page_size", number().optional().describe(r#"v10 only; v9 is unpaginated"#)),
        ]),
        |ctx, a| async move { let c = &ctx.client;
            let v10 = c.resolve_api_version().await? >= 10;
            let mut q = Qs::from_map(&a.rest(&["task_type", "trigger_source", "status", "page", "page_size"]));
            let (status, task_type, trigger) = (a.str("status"), a.str("task_type"), a.str("trigger_source"));
            if v10 {
                q = q
                    .add("status", status.map(str::to_lowercase))
                    .add("task_type", task_type)
                    .add("trigger_source", trigger)
                    .add("page", a.get("page").cloned())
                    .add("page_size", a.get("page_size").cloned());
            } else {
                let name = task_type.map(|t| match t {
                    "sanity_check" => "check_sanity",
                    "llm_index" => "llmindex_update",
                    other => other,
                });
                let kind = trigger.map(|t| match t {
                    "scheduled" => "scheduled_task",
                    "system" | "folder_consume" | "email_consume" => "auto_task",
                    _ => "manual_task",
                });
                q = q.add("status", status).add("task_name", name).add("type", kind);
            }
            Ok(ok(c.get(&format!("/api/tasks/{}", q.build())).await?)) },
    );

    r.tool(
        "search_documents",
        r#"Full-text search across all documents. Returns metadata only (no OCR content) — use get_document or get_documents for full text. This is Paperless's global search and returns at most 3 documents; on 3.x it does simple text matching without field syntax. Use list_documents with query for field searches such as barcodes:."#,
        object(vec![
            ("query", string().describe(r#"Search query"#)),
            ("db_only", boolean().optional().describe(r#"Search database only, skip full-text index"#)),
        ]),
        |ctx, a| async move { let q = Qs::new().add("query", a.str("query")).add("db_only", a.bool("db_only"));
            Ok(ok(summarize_docs(&ctx.client.get(&format!("/api/search/{}", q.build())).await?))) },
    );

    r.tool(
        "search_autocomplete",
        r#"Get autocomplete suggestions for a search term"#,
        object(vec![
            ("term", string().describe(r#"Partial search term"#)),
            ("limit", number().optional()),
        ]),
        |ctx, a| async move {
            let q = Qs::new()
                .add("term", a.str("term"))
                .add("limit", a.get("limit").cloned());
            Ok(ok(ctx
                .client
                .get(&format!("/api/search/autocomplete/{}", q.build()))
                .await?))
        },
    );

    r.tool(
        "list_documents",
        r#"List documents with optional filtering, searching and pagination. Returns metadata only (no OCR content) — use get_document or get_documents for full text."#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
            ("query", string().optional().describe(r#"Full-text search query. Advanced syntax: AND/OR/NOT in capitals, "exact phrase", field:value such as title:invoice, tag:bills, correspondent:"acme corp", notes.note:text, custom_fields.value:text. With Paperless-ngx 3.3+ and barcode storage enabled (update_config barcode_store_values), barcodes:<value> (same as barcodes.value:) and barcodes.format:<type> (e.g. barcodes.format:qrcode) search stored barcode contents; the barcodes themselves are listed by get_document_metadata"#)),
            ("title__icontains", string().optional()),
            ("correspondent__id", number().optional()),
            ("correspondent__id__in", array(number()).optional().describe(r#"Must have one of these correspondents"#)),
            ("document_type__id", number().optional()),
            ("document_type__id__in", array(number()).optional().describe(r#"Must have one of these document types"#)),
            ("storage_path__id", number().optional()),
            ("tags__id__all", array(number()).optional().describe(r#"Must have ALL these tags"#)),
            ("tags__id__in", array(number()).optional().describe(r#"Must have at least one of these tags"#)),
            ("is_in_inbox", boolean().optional()),
            ("has_duplicates", boolean().optional().describe(r#"true: only documents that share their content (same original or archive checksum) with another document you can view, trashed ones included; false: only those that do not. Paperless-ngx 3.2+; get_document lists a document's duplicate_documents"#)),
            ("created__date__gt", string().optional().describe(r#"Created after (YYYY-MM-DD), exclusive"#)),
            ("created__date__gte", string().optional().describe(r#"Created on or after (YYYY-MM-DD), inclusive"#)),
            ("created__date__lt", string().optional().describe(r#"Created before (YYYY-MM-DD), exclusive"#)),
            ("created__date__lte", string().optional().describe(r#"Created on or before (YYYY-MM-DD), inclusive"#)),
            ("added__date__gt", string().optional().describe(r#"Added after (YYYY-MM-DD), exclusive"#)),
            ("added__date__gte", string().optional().describe(r#"Added on or after (YYYY-MM-DD), inclusive"#)),
            ("added__date__lt", string().optional().describe(r#"Added before (YYYY-MM-DD), exclusive"#)),
            ("added__date__lte", string().optional().describe(r#"Added on or before (YYYY-MM-DD), inclusive"#)),
            ("custom_field_query", string().optional().describe(r#"JSON custom field query expression, e.g. ["Betrag", "gt", 100] or ["AND", [["Steuerjahr", "exact", "2025"], ["Betrag", "exists", true]]]. Date fields also accept relative expressions that are resolved when the query runs (Paperless-ngx 3.4+), e.g. ["Ablauf", "range", ["today", "in 30 days"]] or ["Ablauf", "lt", "1 month ago"]"#)),
            ("ordering", string().optional().describe(r#"Field to order by, prefix with - for descending"#)),
        ]),
        |ctx, a| async move { Ok(ok(summarize_docs(&ctx.client.get(&format!("/api/documents/{}", build_qs(a.map()))).await?))) },
    );

    r.tool(
        "get_document",
        r#"Get a single document by ID, including its full OCR text content and, on Paperless-ngx 3.x, duplicate_documents (other visible documents with the same content; only filled in here, not in list results)"#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.get(&format!("/api/documents/{}/", a.num_str("id"))).await?)) },
    );

    r.tool(
        "download_document",
        r#"Download a document's content. Text files are returned as text and PNG/JPEG/GIF/WebP images (up to 5 MB) as image content; image documents are usually archived as PDF, so pass original: true to get the image; other binary files such as PDFs return only their size, or with as_file: true the file itself (up to 10 MB) as an embedded resource. For PDFs use get_document_thumbnail to see the first page, find_document_pages to locate text, or get_document for the OCR text."#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
            ("original", boolean().optional().describe(r#"Download original instead of archived version"#)),
            ("as_file", boolean().optional().describe(r#"Return binary files such as PDFs as an embedded resource (base64 blob) instead of the size summary. Needs a client that can handle embedded binary resources"#)),
        ]),
        |ctx, a| async move { let qs = Qs::new().add("original", a.bool("original")).build();
            let res = ctx
                .client
                .download(&format!("/api/documents/{}/download/{qs}", a.num_str("id")), Init::new())
                .await?;
            if !res.ok() {
                return Err(Error::new(format!("{} {}", res.status(), res.status_text())));
            }
            let ct = res.header("content-type").unwrap_or_default();
            if ct.contains("text") || ct.contains("json") || ct.contains("xml") {
                return Ok(ok(json!({"content_type": ct, "content": res.text().await?})));
            }
            let mime = ct.split(';').next().unwrap_or("").trim().to_lowercase();
            if IMAGE_TYPES.contains(&mime.as_str()) {
                let declared = res.content_length_header();
                if declared > MAX_IMAGE_BYTES as f64 {
                    return Err(image_too_large(js::number_to_string(declared)));
                }
                return match res.read_capped(MAX_IMAGE_BYTES).await? {
                    (_, Some(buf)) => Ok(image(&buf, &mime)),
                    (total, None) => Err(image_too_large(total.to_string())),
                };
            }
            if a.bool("as_file") == Some(true) {
                let declared = res.content_length_header();
                if declared > MAX_FILE_BYTES as f64 {
                    return Err(file_too_large(js::number_to_string(declared)));
                }
                return match res.read_capped(MAX_FILE_BYTES).await? {
                    (_, Some(buf)) => Ok(file(
                        &buf,
                        if mime.is_empty() { "application/octet-stream" } else { &mime },
                        &format!("paperless://documents/{}/download{qs}", a.num_str("id")),
                    )),
                    (total, None) => Err(file_too_large(total.to_string())),
                };
            }
            let (size, _) = res.read_capped(0).await?;
            Ok(ok(json!({
                "content_type": ct,
                "size": size,
                "note": "Binary file, content not shown. Use the Paperless web UI to view this document.",
            }))) },
    );

    r.tool(
        "update_document",
        r#"Update a document's metadata"#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
            ("title", string().optional()),
            (
                "correspondent",
                number()
                    .nullable()
                    .optional()
                    .describe(r#"Correspondent ID or null to clear"#),
            ),
            (
                "document_type",
                number()
                    .nullable()
                    .optional()
                    .describe(r#"Document type ID or null to clear"#),
            ),
            (
                "storage_path",
                number()
                    .nullable()
                    .optional()
                    .describe(r#"Storage path ID or null to clear"#),
            ),
            (
                "tags",
                array(number())
                    .optional()
                    .describe(r#"Replace all tags with these IDs"#),
            ),
            ("archive_serial_number", number().nullable().optional()),
            (
                "created",
                string().optional().describe(r#"Created date (YYYY-MM-DD)"#),
            ),
            (
                "custom_fields",
                array(object(vec![("field", number()), ("value", unknown())])).optional(),
            ),
        ]),
        |ctx, a| async move {
            Ok(ok(summarize_docs(
                &ctx.client
                    .patch(
                        &format!("/api/documents/{}/", a.num_str("id")),
                        &Value::Object(a.rest(&["id"])),
                    )
                    .await?,
            )))
        },
    );

    r.tool(
        "delete_document",
        r#"Delete a document"#,
        object(vec![("id", number().describe(r#"Document ID"#))]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .delete(&format!("/api/documents/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "upload_document",
        r#"Upload a document from a local file path"#,
        object(vec![
            (
                "file_path",
                string().describe(r#"Absolute path to the file on disk"#),
            ),
            ("title", string().optional()),
            ("correspondent", number().optional()),
            ("document_type", number().optional()),
            ("storage_path", number().optional()),
            ("tags", array(number()).optional()),
            ("archive_serial_number", number().optional()),
            (
                "created",
                string().optional().describe(r#"Created date (YYYY-MM-DD)"#),
            ),
        ]),
        |ctx, a| async move {
            let path = a.req("file_path");
            let filename = path
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("document");
            let mut form = Form::new().file("document", path, filename);
            if let Some(v) = a.str("title") {
                form = form.text("title", v);
            }
            for key in [
                "correspondent",
                "document_type",
                "storage_path",
                "archive_serial_number",
            ] {
                if a.has(key) {
                    form = form.text(key, a.num_str(key));
                }
            }
            if let Some(v) = a.str("created") {
                form = form.text("created", v);
            }
            for tag in a.array("tags").into_iter().flatten() {
                form = form.text("tags", js::to_js_string(tag));
            }
            let res = ctx
                .client
                .upload("/api/documents/post_document/", form, "POST")
                .await?;
            if !res.ok() {
                return Err(Error::new(format!(
                    "{}: {}",
                    res.status(),
                    res.text().await?
                )));
            }
            let location = res.header("location");
            Ok(ok(match res.json().await {
                Ok(v) => v,
                Err(_) => json!({"status": "accepted", "task": location}),
            }))
        },
    );

    r.tool(
        "get_document_metadata",
        r#"Get metadata (original filename, checksum, dates, etc.) for a document. On Paperless-ngx 3.3+ with barcode storage enabled (update_config barcode_store_values), also lists the document's barcodes as { page, value, format }"#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.get(&format!("/api/documents/{}/metadata/", a.num_str("id"))).await?)) },
    );

    r.tool(
        "get_document_suggestions",
        r#"Get AI-generated suggestions for correspondent, type, tags, and dates"#,
        object(vec![("id", number().describe(r#"Document ID"#))]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/documents/{}/suggestions/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "get_document_notes",
        r#"Get notes/comments on a document"#,
        object(vec![("id", number().describe(r#"Document ID"#))]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/documents/{}/notes/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "add_document_note",
        r#"Add a note/comment to a document"#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
            ("note", string().describe(r#"Note text"#)),
            (
                "format",
                string_enum(&["plain", "markdown"]).optional().describe(
                    r#"How the note is rendered (server default plain). Paperless-ngx 3.5+"#,
                ),
            ),
        ]),
        |ctx, a| async move {
            let mut body = json!({"note": a.get("note")});
            if let Some(f) = a.get("format") {
                body["format"] = f.clone();
            }
            Ok(ok(ctx
                .client
                .post(&format!("/api/documents/{}/notes/", a.num_str("id")), &body)
                .await?))
        },
    );

    r.tool(
        "delete_document_note",
        r#"Delete a note from a document"#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
            ("note_id", number().describe(r#"Note ID to delete"#)),
        ]),
        |ctx, a| async move {
            let qs = Qs::new().add("id", a.get("note_id").cloned()).build();
            Ok(ok(ctx
                .client
                .delete(&format!("/api/documents/{}/notes/{qs}", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "bulk_edit_documents",
        r#"Perform bulk operations on multiple documents by ID. Methods and parameters: set_correspondent { correspondent: id | null }; set_document_type { document_type: id | null }; set_storage_path { storage_path: id | null }; add_tag / remove_tag { tag: id }; modify_tags { add_tags: id[], remove_tags: id[] } (both required); modify_custom_fields { add_custom_fields: id[] | { id: value }, remove_custom_fields: id[] } (both required); set_permissions { set_permissions: { view, change } | null, owner?: id | null, merge?: boolean }; delete (moves to the trash); reprocess { remote_ocr?: boolean (3.1+) }; run_workflow { workflow: id, filter_documents?: boolean } (3.5+, see run_workflow); rotate { degrees }, merge, split { pages: '1-2,5' }, delete_pages { pages: number[] }, edit_pdf { operations } and remove_password { password } (3.0+ only), for which the dedicated tools are preferred on 3.0+. On Paperless-ngx 3.5+ every method is queued: the response is { result: "OK", task_id } and the change is applied in the background, so documents may not reflect it yet. Check the task with list_tasks (task_id) before relying on the result. Older servers apply the change before responding."#,
        object(vec![
            ("documents", array(number()).describe(r#"Array of document IDs"#)),
            ("method", string().describe(r#"Operation: set_correspondent, set_document_type, set_storage_path, add_tag, remove_tag, modify_tags, modify_custom_fields, set_permissions, delete, reprocess, run_workflow, rotate, merge, split, delete_pages, edit_pdf, remove_password"#)),
            ("parameters", record().optional().describe(r#"Operation-specific parameters"#)),
        ]),
        |ctx, a| async move { let body = json!({
                "documents": a.get("documents"),
                "method": a.get("method"),
                "parameters": a.get("parameters").cloned().unwrap_or_else(|| json!({})),
            });
            Ok(ok(ctx.client.post("/api/documents/bulk_edit/", &body).await?)) },
    );

    r.tool(
        "bulk_set_object_permissions",
        r#"Set owner and/or view/change permissions on many tags, correspondents, document types or storage paths at once (e.g. share a whole taxonomy with a household group). Saved views and custom fields are not supported here — update those individually with set_permissions."#,
        object(vec![
            ("object_type", string_enum(&["tags", "correspondents", "document_types", "storage_paths"])),
            ("objects", array(number()).describe(r#"IDs of the objects to update"#)),
            ("owner", number().nullable().optional().describe(r#"Owner user ID, or null to make it unowned (visible to everyone)"#)),
            ("permissions", object(vec![
                ("view", object(vec![
                    ("users", array(number()).optional().describe(r#"User IDs"#)),
                    ("groups", array(number()).optional().describe(r#"Group IDs"#)),
                ]).optional()),
                ("change", object(vec![
                    ("users", array(number()).optional().describe(r#"User IDs"#)),
                    ("groups", array(number()).optional().describe(r#"Group IDs"#)),
                ]).optional()),
            ]).optional().describe(r#"Grant view (read) and change (edit) access to users and groups"#)),
            ("merge", boolean().optional().describe(r#"Merge with existing permissions instead of replacing them (default false)"#)),
        ]),
        |ctx, a| async move { let mut body = json!({
                "objects": a.get("objects"),
                "object_type": a.get("object_type"),
                "operation": "set_permissions",
            });
            for key in ["owner", "permissions", "merge"] {
                if let Some(v) = a.get(key) {
                    body[key] = v.clone();
                }
            }
            Ok(ok(ctx.client.post("/api/bulk_edit_objects/", &body).await?)) },
    );

    r.tool(
        "get_next_asn",
        r#"Get the next available archive serial number"#,
        object(vec![]),
        |ctx, _a| async move { Ok(ok(ctx.client.get("/api/documents/next_asn/").await?)) },
    );

    r.tool(
        "list_correspondents",
        r#"List all correspondents (senders/recipients)"#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
            ("name__icontains", string().optional()),
            ("ordering", string().optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/correspondents/{}", build_qs(a.map())))
                .await?))
        },
    );

    r.tool(
        "get_correspondent",
        r#"Get a single correspondent by ID"#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/correspondents/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "create_correspondent",
        r#"Create a new correspondent"#,
        object(vec![
            ("name", string()),
            (
                "match",
                string().optional().describe(r#"Auto-matching pattern"#),
            ),
            (
                "matching_algorithm",
                number()
                    .optional()
                    .describe(r#"1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"#),
            ),
            ("is_insensitive", boolean().optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .post("/api/correspondents/", &a.to_value())
                .await?))
        },
    );

    r.tool(
        "update_correspondent",
        r#"Update an existing correspondent (partial update)"#,
        object(vec![
            ("id", number()),
            ("name", string().optional()),
            (
                "match",
                string().optional().describe(r#"Auto-matching pattern"#),
            ),
            (
                "matching_algorithm",
                number()
                    .optional()
                    .describe(r#"1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"#),
            ),
            ("is_insensitive", boolean().optional()),
            (
                "owner",
                number()
                    .nullable()
                    .optional()
                    .describe(r#"Owner user ID, or null to make it unowned (visible to everyone)"#),
            ),
            (
                "set_permissions",
                object(vec![
                    (
                        "view",
                        object(vec![
                            ("users", array(number()).optional().describe(r#"User IDs"#)),
                            (
                                "groups",
                                array(number()).optional().describe(r#"Group IDs"#),
                            ),
                        ])
                        .optional(),
                    ),
                    (
                        "change",
                        object(vec![
                            ("users", array(number()).optional().describe(r#"User IDs"#)),
                            (
                                "groups",
                                array(number()).optional().describe(r#"Group IDs"#),
                            ),
                        ])
                        .optional(),
                    ),
                ])
                .optional()
                .describe(r#"Grant view (read) and change (edit) access to users and groups"#),
            ),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .patch(
                    &format!("/api/correspondents/{}/", a.num_str("id")),
                    &Value::Object(a.rest(&["id"])),
                )
                .await?))
        },
    );

    r.tool(
        "delete_correspondent",
        r#"Delete a correspondent"#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .delete(&format!("/api/correspondents/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "list_document_types",
        r#"List all document types"#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
            ("name__icontains", string().optional()),
            ("ordering", string().optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/document_types/{}", build_qs(a.map())))
                .await?))
        },
    );

    r.tool(
        "get_document_type",
        r#"Get a single document type by ID"#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/document_types/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "create_document_type",
        r#"Create a new document type"#,
        object(vec![
            ("name", string()),
            ("match", string().optional()),
            (
                "matching_algorithm",
                number()
                    .optional()
                    .describe(r#"1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"#),
            ),
            ("is_insensitive", boolean().optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .post("/api/document_types/", &a.to_value())
                .await?))
        },
    );

    r.tool(
        "update_document_type",
        r#"Update an existing document type (partial update)"#,
        object(vec![
            ("id", number()),
            ("name", string().optional()),
            ("match", string().optional()),
            (
                "matching_algorithm",
                number()
                    .optional()
                    .describe(r#"1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"#),
            ),
            ("is_insensitive", boolean().optional()),
            (
                "owner",
                number()
                    .nullable()
                    .optional()
                    .describe(r#"Owner user ID, or null to make it unowned (visible to everyone)"#),
            ),
            (
                "set_permissions",
                object(vec![
                    (
                        "view",
                        object(vec![
                            ("users", array(number()).optional().describe(r#"User IDs"#)),
                            (
                                "groups",
                                array(number()).optional().describe(r#"Group IDs"#),
                            ),
                        ])
                        .optional(),
                    ),
                    (
                        "change",
                        object(vec![
                            ("users", array(number()).optional().describe(r#"User IDs"#)),
                            (
                                "groups",
                                array(number()).optional().describe(r#"Group IDs"#),
                            ),
                        ])
                        .optional(),
                    ),
                ])
                .optional()
                .describe(r#"Grant view (read) and change (edit) access to users and groups"#),
            ),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .patch(
                    &format!("/api/document_types/{}/", a.num_str("id")),
                    &Value::Object(a.rest(&["id"])),
                )
                .await?))
        },
    );

    r.tool(
        "delete_document_type",
        r#"Delete a document type"#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .delete(&format!("/api/document_types/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "list_tags",
        r#"List all tags"#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
            ("name__icontains", string().optional()),
            ("is_inbox_tag", boolean().optional()),
            ("ordering", string().optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/tags/{}", build_qs(a.map())))
                .await?))
        },
    );

    r.tool(
        "get_tag",
        r#"Get a single tag by ID"#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/tags/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "create_tag",
        r#"Create a new tag"#,
        object(vec![
            ("name", string()),
            (
                "color",
                string().optional().describe(r#"Hex color like #ff0000"#),
            ),
            ("is_inbox_tag", boolean().optional()),
            ("match", string().optional()),
            (
                "matching_algorithm",
                number()
                    .optional()
                    .describe(r#"1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"#),
            ),
            ("is_insensitive", boolean().optional()),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/tags/", &a.to_value()).await?)) },
    );

    r.tool(
        "update_tag",
        r#"Update an existing tag (partial update)"#,
        object(vec![
            ("id", number()),
            ("name", string().optional()),
            (
                "color",
                string().optional().describe(r#"Hex color like #ff0000"#),
            ),
            ("is_inbox_tag", boolean().optional()),
            ("match", string().optional()),
            (
                "matching_algorithm",
                number()
                    .optional()
                    .describe(r#"1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"#),
            ),
            ("is_insensitive", boolean().optional()),
            (
                "owner",
                number()
                    .nullable()
                    .optional()
                    .describe(r#"Owner user ID, or null to make it unowned (visible to everyone)"#),
            ),
            (
                "set_permissions",
                object(vec![
                    (
                        "view",
                        object(vec![
                            ("users", array(number()).optional().describe(r#"User IDs"#)),
                            (
                                "groups",
                                array(number()).optional().describe(r#"Group IDs"#),
                            ),
                        ])
                        .optional(),
                    ),
                    (
                        "change",
                        object(vec![
                            ("users", array(number()).optional().describe(r#"User IDs"#)),
                            (
                                "groups",
                                array(number()).optional().describe(r#"Group IDs"#),
                            ),
                        ])
                        .optional(),
                    ),
                ])
                .optional()
                .describe(r#"Grant view (read) and change (edit) access to users and groups"#),
            ),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .patch(
                    &format!("/api/tags/{}/", a.num_str("id")),
                    &Value::Object(a.rest(&["id"])),
                )
                .await?))
        },
    );

    r.tool(
        "delete_tag",
        r#"Delete a tag"#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .delete(&format!("/api/tags/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "list_saved_views",
        r#"List all saved views"#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/saved_views/{}", build_qs(a.map())))
                .await?))
        },
    );

    r.tool(
        "get_saved_view",
        r#"Get a single saved view by ID"#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/saved_views/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "create_saved_view",
        r#"Create a new saved view. Always sent as API v9, even when another version is configured: Paperless-ngx 3.0+ dropped show_on_dashboard/show_in_sidebar from saved views in v10 and keeps them in the user's UI settings, which its v9 compatibility layer updates server-side and reports back."#,
        object(vec![
            ("name", string()),
            ("filter_rules", array(object(vec![
                ("rule_type", number()),
                ("value", string()),
            ])).describe(r#"Filter rules: rule_type is a Paperless filter code (e.g. 0=title contains, 3=correspondent id, 6=has tag, 19=ASN, 50=has duplicates on Paperless-ngx 3.2+); value is the matched value as a string."#)),
            ("icon", string_enum(&["archive", "bank", "basket", "bell", "bookmark", "boxes", "briefcase", "building", "calculator", "calendar", "camera", "card-checklist", "cash", "chat-left-text", "check-circle", "clipboard", "clock-history", "credit-card", "download", "envelope", "exclamation-triangle", "file-earmark", "file-earmark-check", "file-earmark-lock", "file-earmark-medical", "file-earmark-person", "file-earmark-spreadsheet", "file-text", "files", "folder", "funnel", "gear", "globe2", "hash", "heart", "house", "inbox", "journals", "list-task", "newspaper", "paperclip", "people", "person", "printer", "receipt", "safe", "search", "send", "shop", "stack", "stars", "tag", "tags", "telephone", "truck", "upc-scan", "wallet2"]).optional().describe(r#"Icon shown for the view (server default funnel). Paperless-ngx 3.1+"#)),
            ("show_on_dashboard", boolean()),
            ("show_in_sidebar", boolean()),
            ("sort_field", string().optional().describe(r#"Field to sort by, e.g. 'created'"#)),
            ("sort_reverse", boolean().optional()),
            ("page_size", number().optional()),
        ]),
        |ctx, a| async move { let init = Init::new().method("POST").json(&a.to_value()).header("Accept", V9_ACCEPT);
            Ok(ok(ctx.client.fetch("/api/saved_views/", init).await?)) },
    );

    r.tool(
        "update_saved_view",
        r#"Update an existing saved view (partial update). Always sent as API v9, even when another version is configured: Paperless-ngx 3.0+ dropped show_on_dashboard/show_in_sidebar from saved views in v10 and keeps them in the user's UI settings, which its v9 compatibility layer updates server-side and reports back."#,
        object(vec![
            ("id", number()),
            ("name", string().optional()),
            ("filter_rules", array(object(vec![
                ("rule_type", number()),
                ("value", string()),
            ])).optional()),
            ("icon", string_enum(&["archive", "bank", "basket", "bell", "bookmark", "boxes", "briefcase", "building", "calculator", "calendar", "camera", "card-checklist", "cash", "chat-left-text", "check-circle", "clipboard", "clock-history", "credit-card", "download", "envelope", "exclamation-triangle", "file-earmark", "file-earmark-check", "file-earmark-lock", "file-earmark-medical", "file-earmark-person", "file-earmark-spreadsheet", "file-text", "files", "folder", "funnel", "gear", "globe2", "hash", "heart", "house", "inbox", "journals", "list-task", "newspaper", "paperclip", "people", "person", "printer", "receipt", "safe", "search", "send", "shop", "stack", "stars", "tag", "tags", "telephone", "truck", "upc-scan", "wallet2"]).optional().describe(r#"Icon shown for the view (server default funnel). Paperless-ngx 3.1+"#)),
            ("show_on_dashboard", boolean().optional()),
            ("show_in_sidebar", boolean().optional()),
            ("sort_field", string().optional()),
            ("sort_reverse", boolean().optional()),
            ("page_size", number().optional()),
            ("owner", number().nullable().optional().describe(r#"Owner user ID, or null to make it unowned (visible to everyone)"#)),
            ("set_permissions", object(vec![
                ("view", object(vec![
                    ("users", array(number()).optional().describe(r#"User IDs"#)),
                    ("groups", array(number()).optional().describe(r#"Group IDs"#)),
                ]).optional()),
                ("change", object(vec![
                    ("users", array(number()).optional().describe(r#"User IDs"#)),
                    ("groups", array(number()).optional().describe(r#"Group IDs"#)),
                ]).optional()),
            ]).optional().describe(r#"Grant view (read) and change (edit) access to users and groups"#)),
        ]),
        |ctx, a| async move { let init = Init::new()
                .method("PATCH")
                .json(&Value::Object(a.rest(&["id"])))
                .header("Accept", V9_ACCEPT);
            Ok(ok(ctx.client.fetch(&format!("/api/saved_views/{}/", a.num_str("id")), init).await?)) },
    );

    r.tool(
        "list_storage_paths",
        r#"List all storage paths"#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
            ("name__icontains", string().optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/storage_paths/{}", build_qs(a.map())))
                .await?))
        },
    );

    r.tool(
        "get_storage_path",
        r#"Get a single storage path by ID"#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/storage_paths/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "create_storage_path",
        r#"Create a new storage path"#,
        object(vec![
            ("name", string()),
            ("path", string().describe(r#"Path template, e.g. '{{ owner_username }}/{{ correspondent }}/{{ created_year }}/{{ title }}'"#)),
            ("match", string().optional()),
            ("matching_algorithm", number().optional().describe(r#"1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"#)),
            ("is_insensitive", boolean().optional()),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/storage_paths/", &a.to_value()).await?)) },
    );

    r.tool(
        "update_storage_path",
        r#"Update an existing storage path (partial update)"#,
        object(vec![
            ("id", number()),
            ("name", string().optional()),
            ("path", string().optional()),
            ("match", string().optional()),
            (
                "matching_algorithm",
                number()
                    .optional()
                    .describe(r#"1=any, 2=all, 3=literal, 4=regex, 5=fuzzy, 6=auto"#),
            ),
            ("is_insensitive", boolean().optional()),
            (
                "owner",
                number()
                    .nullable()
                    .optional()
                    .describe(r#"Owner user ID, or null to make it unowned (visible to everyone)"#),
            ),
            (
                "set_permissions",
                object(vec![
                    (
                        "view",
                        object(vec![
                            ("users", array(number()).optional().describe(r#"User IDs"#)),
                            (
                                "groups",
                                array(number()).optional().describe(r#"Group IDs"#),
                            ),
                        ])
                        .optional(),
                    ),
                    (
                        "change",
                        object(vec![
                            ("users", array(number()).optional().describe(r#"User IDs"#)),
                            (
                                "groups",
                                array(number()).optional().describe(r#"Group IDs"#),
                            ),
                        ])
                        .optional(),
                    ),
                ])
                .optional()
                .describe(r#"Grant view (read) and change (edit) access to users and groups"#),
            ),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .patch(
                    &format!("/api/storage_paths/{}/", a.num_str("id")),
                    &Value::Object(a.rest(&["id"])),
                )
                .await?))
        },
    );

    r.tool(
        "delete_storage_path",
        r#"Delete a storage path. Documents using it keep their files but lose the storage path assignment."#,
        object(vec![
            ("id", number()),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.delete(&format!("/api/storage_paths/{}/", a.num_str("id"))).await?)) },
    );

    r.tool(
        "list_custom_fields",
        r#"List all custom fields"#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/custom_fields/{}", build_qs(a.map())))
                .await?))
        },
    );

    r.tool(
        "get_custom_field",
        r#"Get a single custom field by ID"#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/custom_fields/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "create_custom_field",
        r#"Create a new custom field"#,
        object(vec![
            ("name", string()),
            ("data_type", string_enum(&["string", "url", "date", "boolean", "integer", "float", "monetary", "documentlink", "select"]).describe(r#"Field data type"#)),
            ("extra_data", record().optional().describe(r#"For 'select': { select_options: [{ label }] }. For 'monetary': { default_currency }"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/custom_fields/", &a.to_value()).await?)) },
    );

    r.tool(
        "update_custom_field",
        r#"Update an existing custom field (partial update)"#,
        object(vec![
            ("id", number()),
            ("name", string().optional()),
            ("extra_data", record().optional()),
            (
                "owner",
                number()
                    .nullable()
                    .optional()
                    .describe(r#"Owner user ID, or null to make it unowned (visible to everyone)"#),
            ),
            (
                "set_permissions",
                object(vec![
                    (
                        "view",
                        object(vec![
                            ("users", array(number()).optional().describe(r#"User IDs"#)),
                            (
                                "groups",
                                array(number()).optional().describe(r#"Group IDs"#),
                            ),
                        ])
                        .optional(),
                    ),
                    (
                        "change",
                        object(vec![
                            ("users", array(number()).optional().describe(r#"User IDs"#)),
                            (
                                "groups",
                                array(number()).optional().describe(r#"Group IDs"#),
                            ),
                        ])
                        .optional(),
                    ),
                ])
                .optional()
                .describe(r#"Grant view (read) and change (edit) access to users and groups"#),
            ),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .patch(
                    &format!("/api/custom_fields/{}/", a.num_str("id")),
                    &Value::Object(a.rest(&["id"])),
                )
                .await?))
        },
    );
}
