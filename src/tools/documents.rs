use crate::paperless::fsutil;
use crate::pdf;
use crate::prelude::*;
use std::path::Path;

fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if is_js_space(c) {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            space = false;
            out.push(c);
        }
    }
    out.to_lowercase()
}

async fn fetch_pdf(ctx: &Ctx, a: &Args) -> Result<Vec<u8>> {
    let qs = Qs::new().add("original", a.bool("original")).build();
    let res = ctx
        .client
        .download(
            &format!("/api/documents/{}/download/{qs}", a.num_str("id")),
            Init::new(),
        )
        .await?;
    if !res.ok() {
        return Err(Error::new(format!(
            "{} {}",
            res.status(),
            res.status_text()
        )));
    }
    let ct = res.header("content-type").unwrap_or_default();
    if !ct.contains("pdf") {
        return Err(Error::new(format!(
            "document is not a PDF (content-type: {ct})"
        )));
    }
    res.bytes().await
}

pub fn register(r: &mut Registry) {
    r.tool(
        "get_document_history",
        r#"Get a document's audit trail: who changed which field, and when"#,
        object(vec![("id", number().describe(r#"Document ID"#))]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/documents/{}/history/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "get_document_thumbnail",
        r#"Get a document's thumbnail (a preview of its first page) as an image, for vision-capable models"#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
        ]),
        |ctx, a| async move {
            let res = ctx
                .client
                .download(&format!("/api/documents/{}/thumb/", a.num_str("id")), Init::new())
                .await?;
            if !res.ok() {
                return Err(Error::new(format!("{} {}", res.status(), res.status_text())));
            }
            let ct = res.header("content-type").unwrap_or_default();
            let ct = ct.split(';').next().unwrap_or("").trim();
            let ct = if ct.is_empty() { "image/webp" } else { ct };
            Ok(image(&res.bytes().await?, ct))
        },
    );

    r.tool(
        "get_document_ai_suggestions",
        r#"Get LLM-generated suggestions for a document (title, tags, correspondent, dates). Requires Paperless-ngx 3.0+ with an AI backend configured."#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.get(&format!("/api/documents/{}/ai_suggestions/", a.num_str("id"))).await?)) },
    );

    r.tool(
        "get_document_root",
        r#"Get the root document ID for a document version. Requires Paperless-ngx 3.0+."#,
        object(vec![("id", number().describe(r#"Document ID"#))]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/documents/{}/root/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "upload_document_version",
        r#"Upload a new file version of an existing document, keeping its metadata and history. Requires Paperless-ngx 3.0+."#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
            ("file_path", string().describe(r#"Absolute path to the replacement file on disk"#)),
            ("version_label", string().optional().describe(r#"Human-readable label for this version"#)),
        ]),
        |ctx, a| async move {
            let path = a.req("file_path");
            let mut form = Form::new().file("document", path, &fsutil::file_name(path, "document"));
            if let Some(label) = a.str("version_label") {
                form = form.text("version_label", label);
            }
            let res = ctx
                .client
                .upload(&format!("/api/documents/{}/update_version/", a.num_str("id")), form, "POST")
                .await?;
            if !res.ok() {
                return Err(Error::new(format!("{}: {}", res.status(), res.text().await?)));
            }
            Ok(ok(res.json().await.unwrap_or_else(|_| json!({"status": "accepted"}))))
        },
    );

    r.tool(
        "set_document_version_label",
        r#"Rename one version of a document. Requires Paperless-ngx 3.0+."#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
            ("version_id", number().describe(r#"Version ID"#)),
            (
                "version_label",
                string().describe(r#"New label; pass an empty string to clear it"#),
            ),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .patch(
                    &format!(
                        "/api/documents/{}/versions/{}/",
                        a.num_str("id"),
                        a.num_str("version_id")
                    ),
                    &json!({"version_label": a.get("version_label")}),
                )
                .await?))
        },
    );

    r.tool(
        "delete_document_version",
        r#"Delete one version of a document. The root version cannot be deleted. Requires Paperless-ngx 3.0+."#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
            ("version_id", number().describe(r#"Version ID"#)),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .delete(&format!("/api/documents/{}/versions/{}/", a.num_str("id"), a.num_str("version_id")))
                .await?))
        },
    );

    r.tool(
        "get_selection_data",
        r#"Get tag, correspondent and document type counts across a set of documents. Useful for deciding a bulk edit before running it."#,
        object(vec![
            ("documents", array(number()).describe(r#"Document IDs"#)),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .post("/api/documents/selection_data/", &json!({"documents": a.get("documents")}))
                .await?))
        },
    );

    r.tool(
        "bulk_download_documents",
        r#"Download several documents as a single zip archive written to disk"#,
        object(vec![
            ("documents", array(number()).describe(r#"Document IDs"#)),
            (
                "output_path",
                string().describe(r#"Absolute path to write the .zip file to"#),
            ),
            (
                "content",
                string_enum(&["archive", "originals", "both"])
                    .optional()
                    .describe(r#"Which file versions to include"#),
            ),
            (
                "compression",
                string_enum(&["none", "deflated", "bzip2", "lzma"]).optional(),
            ),
            (
                "follow_formatting",
                boolean()
                    .optional()
                    .describe(r#"Lay the zip out using the storage path filename format"#),
            ),
        ]),
        |ctx, a| async move {
            let mut body = Map::new();
            for key in ["documents", "content", "compression", "follow_formatting"] {
                if let Some(v) = a.get(key) {
                    body.insert(key.to_string(), v.clone());
                }
            }
            let res = ctx
                .client
                .download(
                    "/api/documents/bulk_download/",
                    Init::new().method("POST").json(&Value::Object(body)),
                )
                .await?;
            if !res.ok() {
                return Err(Error::new(format!(
                    "{} {}: {}",
                    res.status(),
                    res.status_text(),
                    res.text().await?
                )));
            }
            let output = a.req("output_path");
            let bytes = res.save_to(Path::new(output)).await?;
            Ok(ok(json!({
                "path": output,
                "bytes": bytes,
                "documents": a.array("documents").map_or(0, Vec::len),
            })))
        },
    );

    r.tool(
        "extract_document_pages",
        r#"Extract pages from a document's PDF into a new PDF written to disk. Processes the file locally; the document in Paperless is not modified."#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
            ("pages", array(number()).min(1.0).describe(r#"1-based page numbers, kept in the given order"#)),
            ("output_path", string().describe(r#"Absolute path to write the extracted .pdf to"#)),
            ("original", boolean().optional().describe(r#"Use the original file instead of the archived version"#)),
        ]),
        |ctx, a| async move {
            let src = fetch_pdf(&ctx, &a).await?;
            let total = pdf::page_count(&src)?;
            let pages: Vec<f64> = a.array("pages").into_iter().flatten().filter_map(Value::as_f64).collect();
            let out_of_range: Vec<String> = pages
                .iter()
                .filter(|p| **p < 1.0 || **p > total as f64)
                .map(|p| js::number_to_string(*p))
                .collect();
            if !out_of_range.is_empty() {
                return Err(Error::new(format!(
                    "pages out of range: {} (document has {total} pages)",
                    out_of_range.join(", ")
                )));
            }
            if pages.iter().any(|p| p.fract() != 0.0) {
                return Err(Error::named("TypeError", "Cannot read properties of undefined (reading 'node')"));
            }
            let indices: Vec<usize> = pages.iter().map(|p| *p as usize - 1).collect();
            let bytes = pdf::copy_pages(&src, &indices)?;
            let output = a.req("output_path");
            fsutil::write_file(output, &bytes).await?;
            Ok(ok(json!({
                "path": output,
                "pages": a.get("pages"),
                "total_pages": total,
                "bytes": bytes.len(),
            })))
        },
    );

    r.tool(
        "find_document_pages",
        r#"Find which pages of a document's PDF contain a text snippet. Searches the PDF text layer locally (scanned documents need an OCR'd archive version). Pair with extract_document_pages to pull out the matching pages."#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
            ("query", string().describe(r#"Text to search for (case-insensitive)"#)),
            ("original", boolean().optional().describe(r#"Search the original file instead of the archived version"#)),
        ]),
        |ctx, a| async move {
            let src = fetch_pdf(&ctx, &a).await?;
            let texts = pdf::page_texts(&src)?;
            let query = a.req("query");
            let needle = normalize(query);
            let needle_len = js::utf16_len(&needle);
            let matches: Vec<Value> = texts
                .iter()
                .enumerate()
                .filter_map(|(i, text)| {
                    let hay = normalize(text);
                    let at = js::utf16_len(&hay[..hay.find(&needle)?]);
                    let snippet = js::utf16_slice(&hay, at.saturating_sub(80), at + needle_len + 80);
                    Some(json!({"page": i + 1, "snippet": snippet.trim_matches(' ')}))
                })
                .collect();
            Ok(ok(json!({"query": query, "total_pages": texts.len(), "matches": matches})))
        },
    );

    r.tool(
        "test_storage_path",
        r#"Preview the filename a storage path template produces for a document, without saving anything"#,
        object(vec![
            ("path", string().describe(r#"Storage path template, e.g. {created_year}/{correspondent}/{title}"#)),
            ("document", number().describe(r#"Document ID to render the template against"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/storage_paths/test/", &a.to_value()).await?)) },
    );

    r.tool(
        "rotate_documents",
        r#"Rotate documents by a multiple of 90 degrees. Requires Paperless-ngx 3.0+ (use bulk_edit_documents on older servers). On Paperless-ngx 3.5+ the request is queued and the response contains a task_id (check it with list_tasks); a finished task only means any resulting consumption or reprocessing was scheduled."#,
        object(vec![
            ("documents", array(number()).optional().describe(r#"Explicit document IDs"#)),
            ("all", boolean().optional().describe(r#"Apply to every document matching `filters` instead of a list"#)),
            ("filters", record().optional().describe(r#"Filter object used when `all` is true, e.g. { tags__id__all: [3] }"#)),
            ("excluded_documents", array(number()).optional().describe(r#"Document IDs to leave out when `all` is true. Paperless-ngx 3.2+"#)),
            ("degrees", number().describe(r#"Rotation in degrees; must be a multiple of 90"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/documents/rotate/", &a.to_value()).await?)) },
    );

    r.tool(
        "merge_documents",
        r#"Merge several documents into one new document. Requires Paperless-ngx 3.0+ (use bulk_edit_documents on older servers). On Paperless-ngx 3.5+ the request is queued and the response contains a task_id (check it with list_tasks); a finished task only means any resulting consumption or reprocessing was scheduled."#,
        object(vec![
            ("documents", array(number()).describe(r#"Document IDs, merged in this order"#)),
            ("metadata_document_id", number().optional().describe(r#"Copy metadata from this document onto the merged result"#)),
            ("delete_originals", boolean().optional()),
            ("archive_fallback", boolean().optional().describe(r#"Use the archived version when an original is not a PDF"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/documents/merge/", &a.to_value()).await?)) },
    );

    r.tool(
        "merge_documents_as_versions",
        r#"Merge existing documents into one as file versions of a chosen root document. The other documents stop being separate documents: they become versions of the root, which keeps its metadata, and they give up their archive serial number (the root takes one if it has none). Only top-level documents can be merged, and documents that have versions of their own cannot be merged into another. You must own the documents and have permission to delete documents. Requires Paperless-ngx 3.1+. On 3.5+ the request is queued and the response contains a task_id (check it with list_tasks)."#,
        object(vec![
            ("documents", array(number()).min(2.0).describe(r#"Document IDs to merge, including the root"#)),
            ("root_document_id", number().describe(r#"The document that keeps its identity; one of `documents`"#)),
            ("version_label", string().optional().describe(r#"Label for the new version (max 64 characters); only allowed when merging a single other document, i.e. `documents` has two entries"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/documents/merge_as_versions/", &a.to_value()).await?)) },
    );

    r.tool(
        "edit_pdf_document",
        r#"Reorder, rotate, split or delete pages of a document. Requires Paperless-ngx 3.0+. On Paperless-ngx 3.5+ the request is queued and the response contains a task_id (check it with list_tasks); a finished task only means any resulting consumption or reprocessing was scheduled."#,
        object(vec![
            ("documents", array(number()).describe(r#"Document IDs (normally exactly one)"#)),
            ("operations", array(record()).describe(r#"Page operations. Each object: { page: number (1-based source page), rotate?: 0|90|180|270, doc?: number (output document index for splitting) }. Omit a page to delete it."#)),
            ("delete_original", boolean().optional()),
            ("update_document", boolean().optional().describe(r#"Update the existing document in place instead of creating a new one"#)),
            ("include_metadata", boolean().optional()),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/documents/edit_pdf/", &a.to_value()).await?)) },
    );

    r.tool(
        "remove_document_password",
        r#"Strip password protection from encrypted PDFs. Requires Paperless-ngx 3.0+. On Paperless-ngx 3.5+ the request is queued and the response contains a task_id (check it with list_tasks); a finished task only means any resulting consumption or reprocessing was scheduled."#,
        object(vec![
            ("documents", array(number()).describe(r#"Document IDs"#)),
            ("password", string().describe(r#"Password that unlocks the PDFs"#)),
            ("update_document", boolean().optional()),
            ("delete_original", boolean().optional()),
            ("include_metadata", boolean().optional()),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/documents/remove_password/", &a.to_value()).await?)) },
    );

    r.tool(
        "reprocess_documents",
        r#"Re-run OCR and archive generation for documents. Requires Paperless-ngx 3.0+ (use bulk_edit_documents on older servers). On Paperless-ngx 3.5+ the request is queued and the response contains a task_id (check it with list_tasks); a finished task only means any resulting consumption or reprocessing was scheduled."#,
        object(vec![
            ("documents", array(number()).optional().describe(r#"Explicit document IDs"#)),
            ("all", boolean().optional().describe(r#"Apply to every document matching `filters` instead of a list"#)),
            ("filters", record().optional().describe(r#"Filter object used when `all` is true, e.g. { tags__id__all: [3] }"#)),
            ("excluded_documents", array(number()).optional().describe(r#"Document IDs to leave out when `all` is true. Paperless-ngx 3.2+"#)),
            ("remote_ocr", boolean().optional().describe(r#"Send the documents to the configured remote OCR engine instead of OCRing locally (default false). Paperless-ngx 3.1+"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/documents/reprocess/", &a.to_value()).await?)) },
    );
}
