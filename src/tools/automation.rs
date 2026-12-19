use crate::prelude::*;

fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 24 || data[..8] != *b"\x89PNG\r\n\x1a\n" || data[12..16] != *b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(data[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(data[20..24].try_into().ok()?);
    Some((width, height))
}

fn jpeg_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 4 || data[..2] != [0xff, 0xd8] {
        return None;
    }
    let mut i = 2;
    while i + 4 <= data.len() {
        if data[i] != 0xff {
            return None;
        }
        let marker = data[i + 1];
        if marker == 0xff {
            i += 1;
            continue;
        }
        if marker == 0x01 || (0xd0..=0xd8).contains(&marker) {
            i += 2;
            continue;
        }
        if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            if i + 9 > data.len() {
                return None;
            }
            let height = u16::from_be_bytes([data[i + 5], data[i + 6]]);
            let width = u16::from_be_bytes([data[i + 7], data[i + 8]]);
            return Some((u32::from(width), u32::from(height)));
        }
        i += 2 + usize::from(u16::from_be_bytes([data[i + 2], data[i + 3]]));
    }
    None
}

fn image_size(data: &[u8]) -> Option<(u32, u32)> {
    png_size(data).or_else(|| jpeg_size(data))
}

fn set_permissions() -> S {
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
    .describe(r#"Grant view (read) and change (edit) access to users and groups"#)
}

fn zone() -> S {
    object(vec![
        ("name", string().describe(r#"Zone name, unique within the template; combine_formats refer to it as {name}"#)),
        ("target", string_enum(&["custom_field", "title", "asn", "created"]).optional().describe(r#"Where the value is written: a custom field, the title, the archive serial number or the created date (server default custom_field)"#)),
        ("custom_field", number().nullable().optional().describe(r#"Custom field ID for target custom_field. Supported types: text, long text, URL, date, integer, number, monetary, boolean"#)),
        ("page", number().nullable().optional().describe(r#"1 = first page (default), -1 = last page"#)),
        ("x", number().describe(r#"Left edge in pixels"#)),
        ("y", number().describe(r#"Top edge in pixels"#)),
        ("width", number().describe(r#"Width in pixels"#)),
        ("height", number().describe(r#"Height in pixels"#)),
        ("ocr_language", string().optional().describe(r#"Tesseract language codes joined by +, e.g. deu+eng (server default eng)"#)),
        ("transform", string_enum(&["none", "strip", "uppercase", "lowercase", "numeric", "strip_punctuation", "date", "qr_code"]).optional().describe(r#"Post-processing of the text (server default strip): date parses a date, numeric keeps digits, qr_code reads a QR code or barcode instead of text"#)),
        ("date_format", string().optional().describe(r#"strptime format for the date transform, e.g. %d.%m.%Y; empty detects it"#)),
        ("order", number().optional()),
        ("zone_source_width", number().nullable().optional().describe(r#"Width of the page image this zone was measured on, when it differs from the template's source_width (mixed page sizes)"#)),
        ("zone_source_height", number().nullable().optional().describe(r#"Height of the page image this zone was measured on, when it differs from the template's source_height"#)),
        ("validation_regex", string().optional().describe(r#"The whole value must match this regular expression, otherwise it is not written"#)),
    ])
}

fn test_zone() -> S {
    object(vec![
        ("x", number().optional().describe(r#"Left edge in pixels (default 0)"#)),
        ("y", number().optional().describe(r#"Top edge in pixels (default 0)"#)),
        ("width", number().describe(r#"Width in pixels, at least 2"#)),
        ("height", number().describe(r#"Height in pixels, at least 2"#)),
        ("page", number().nullable().optional().describe(r#"1 = first page (default), -1 = last page"#)),
        ("ocr_language", string().optional().describe(r#"Tesseract language codes joined by +, e.g. deu+eng (server default eng)"#)),
        ("transform", string_enum(&["none", "strip", "uppercase", "lowercase", "numeric", "strip_punctuation", "date", "qr_code"]).optional().describe(r#"Post-processing of the text (server default strip)"#)),
        ("date_format", string().optional().describe(r#"strptime format for the date transform, e.g. %d.%m.%Y; empty detects it"#)),
        ("validation_regex", string().optional().describe(r#"The whole value must match this regular expression"#)),
        ("zone_source_width", number().nullable().optional().describe(r#"Width of the image the coordinates were measured on: the width of the get_ocr_page_image image"#)),
        ("zone_source_height", number().nullable().optional().describe(r#"Height of the image the coordinates were measured on: the height of the get_ocr_page_image image"#)),
    ])
}

pub fn register(r: &mut Registry) {
    r.tool(
        "list_workflows",
        r#"List all Paperless workflows (document automation; replaces the old consumption templates)"#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
            ("trigger_type", number().optional().describe(r#"Only workflows with a trigger of this type (1=consumption, 2=added, 3=updated, 4=scheduled, 5=manual). Paperless-ngx 3.5+"#)),
            ("enabled", boolean().optional().describe(r#"Filter by enabled state. Paperless-ngx 3.5+"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.get(&format!("/api/workflows/{}", build_qs(a.map()))).await?)) },
    );

    r.tool(
        "get_workflow",
        r#"Get a single workflow by ID, including its triggers and actions"#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/workflows/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "create_workflow",
        r#"Create a new workflow with inline triggers and actions"#,
        object(vec![
            ("name", string()),
            ("order", number().optional()),
            ("enabled", boolean().optional()),
            ("triggers", array(record()).optional().describe(r#"Workflow triggers. Each object: { type: 1=consumption | 2=document added | 3=document updated | 4=scheduled | 5=manual (runs only on demand via run_workflow, Paperless-ngx 3.5+); sources?: number[] (1=consume folder, 2=api upload, 3=mail fetch, 4=web ui); filter_filename?; filter_path?; filter_has_tags?: number[]; filter_has_correspondent?: number; filter_has_document_type?: number; filter_custom_field_query?: string (JSON); matching_algorithm?: number; match?: string; scheduled only: schedule_date_field?: added|created|modified|custom_field, schedule_date_custom_field?: number, schedule_offset_days?: number, schedule_is_recurring?: boolean, schedule_recurring_interval_days?: number }"#)),
            ("actions", array(record()).optional().describe(r#"Workflow actions. Each object: { type: 1=assignment | 2=removal | 3=email | 4=webhook | 5=password removal (passwords: string[], 3.0+) | 6=move to trash (3.0+) | 7=remote OCR (needs a consumption trigger, 3.1+) | 8=apply AI suggestions (needs a trigger other than consumption, 3.1+; ai_suggestion_fields: (title|tags|correspondent|document_type|storage_path|created)[], ai_create_missing?: boolean, ai_overwrite_existing?: boolean); assign_title? (Jinja template, e.g. {{ correspondent }}; {{ custom_fields.Name.value }} needs 3.4+); assign_tags?: number[]; assign_correspondent?: number; assign_document_type?: number; assign_storage_path?: number; assign_owner?: number; remove_tags?: number[]; email?: object; webhook?: object }"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/workflows/", &a.to_value()).await?)) },
    );

    r.tool(
        "update_workflow",
        r#"Update an existing workflow (partial update)"#,
        object(vec![
            ("id", number()),
            ("name", string().optional()),
            ("order", number().optional()),
            ("enabled", boolean().optional()),
            ("triggers", array(record()).optional().describe(r#"Workflow triggers. Each object: { type: 1=consumption | 2=document added | 3=document updated | 4=scheduled | 5=manual (runs only on demand via run_workflow, Paperless-ngx 3.5+); sources?: number[] (1=consume folder, 2=api upload, 3=mail fetch, 4=web ui); filter_filename?; filter_path?; filter_has_tags?: number[]; filter_has_correspondent?: number; filter_has_document_type?: number; filter_custom_field_query?: string (JSON); matching_algorithm?: number; match?: string; scheduled only: schedule_date_field?: added|created|modified|custom_field, schedule_date_custom_field?: number, schedule_offset_days?: number, schedule_is_recurring?: boolean, schedule_recurring_interval_days?: number }"#)),
            ("actions", array(record()).optional().describe(r#"Workflow actions. Each object: { type: 1=assignment | 2=removal | 3=email | 4=webhook | 5=password removal (passwords: string[], 3.0+) | 6=move to trash (3.0+) | 7=remote OCR (needs a consumption trigger, 3.1+) | 8=apply AI suggestions (needs a trigger other than consumption, 3.1+; ai_suggestion_fields: (title|tags|correspondent|document_type|storage_path|created)[], ai_create_missing?: boolean, ai_overwrite_existing?: boolean); assign_title? (Jinja template, e.g. {{ correspondent }}; {{ custom_fields.Name.value }} needs 3.4+); assign_tags?: number[]; assign_correspondent?: number; assign_document_type?: number; assign_storage_path?: number; assign_owner?: number; remove_tags?: number[]; email?: object; webhook?: object }"#)),
        ]),
        |ctx, a| async move {
            let body = Value::Object(a.rest(&["id"]));
            Ok(ok(ctx.client.patch(&format!("/api/workflows/{}/", a.num_str("id")), &body).await?))
        },
    );

    r.tool(
        "run_workflow",
        r#"Manually run a workflow on existing documents. The workflow must be enabled and have a manual trigger (type 5); find candidates with list_workflows (trigger_type 5). Requires Paperless-ngx 3.5+. You need view permission on workflows and must own the documents (or they must be unowned). The workflow runs in the background and the response contains a task_id; check it with list_tasks."#,
        object(vec![
            ("documents", array(number()).min(1.0).describe(r#"Document IDs"#)),
            ("workflow", number().describe(r#"Workflow ID"#)),
            ("filter_documents", boolean().optional().describe(r#"Apply the workflow's trigger filters and skip documents that do not match (server default true). Pass false to run it on every given document regardless of the filters"#)),
        ]),
        |ctx, a| async move {
            let mut parameters = Map::new();
            parameters.insert("workflow".into(), a.get("workflow").cloned().unwrap_or(Value::Null));
            if let Some(v) = a.get("filter_documents") {
                parameters.insert("filter_documents".into(), v.clone());
            }
            let body = json!({"documents": a.get("documents"), "method": "run_workflow", "parameters": parameters});
            Ok(ok(ctx.client.post("/api/documents/bulk_edit/", &body).await?))
        },
    );

    r.tool(
        "list_ocr_templates",
        r#"List OCR templates. A template reads fixed page regions (zones) of documents that share a layout into custom fields, the title, the archive serial number or the created date. It runs on new documents its matching rule selects and on demand with run_zone_ocr. Requires Paperless-ngx 3.6+."#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.get(&format!("/api/ocr_templates/{}", build_qs(a.map()))).await?)) },
    );

    r.tool(
        "get_ocr_template",
        r#"Get a single OCR template by ID, including its zones. Requires Paperless-ngx 3.6+."#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/ocr_templates/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "create_ocr_template",
        r#"Create an OCR template with inline zones. Measure the zones on a page of a sample document: get_ocr_page_image returns the page and its size in pixels (use that size as source_width and source_height), and test_ocr_zone previews what a zone reads. matching_algorithm 0 makes a template that only runs on demand. Requires Paperless-ngx 3.6+."#,
        object(vec![
            ("name", string()),
            ("source_width", number().describe(r#"Width in pixels of the page image the zones were measured on"#)),
            ("source_height", number().describe(r#"Height in pixels of the page image the zones were measured on"#)),
            ("match", string().optional().describe(r#"Text or pattern a document's content must match for the template to run on it automatically"#)),
            ("matching_algorithm", number().optional().describe(r#"0=none (only runs on demand), 1=any word, 2=all words, 3=exact match, 4=regex, 5=fuzzy; server default 1"#)),
            ("is_insensitive", boolean().optional()),
            ("sample_document", number().nullable().optional().describe(r#"Document ID the Paperless web UI shows when editing the zones"#)),
            ("enabled", boolean().optional().describe(r#"Disabled templates never run automatically but can still be run on demand"#)),
            ("combine_formats", record().optional().describe(r#"How several zones that fill the same field are joined, keyed by that field: the custom field ID, or title, asn or created. The value is text with {zone name} tokens, e.g. { "12": "{Start} - {End}" }; without one the values are joined with spaces in zone order"#)),
            ("zones", array(zone()).optional()),
            ("owner", number().nullable().optional().describe(r#"Owner user ID, or null to make it unowned (visible to everyone)"#)),
            ("set_permissions", set_permissions()),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/ocr_templates/", &a.to_value()).await?)) },
    );

    r.tool(
        "update_ocr_template",
        r#"Update an OCR template (partial update). `zones`, when given, replaces all zones of the template, so send the complete list. Requires Paperless-ngx 3.6+."#,
        object(vec![
            ("id", number()),
            ("name", string().optional()),
            ("source_width", number().optional().describe(r#"Width in pixels of the page image the zones were measured on"#)),
            ("source_height", number().optional().describe(r#"Height in pixels of the page image the zones were measured on"#)),
            ("match", string().optional().describe(r#"Text or pattern a document's content must match for the template to run on it automatically"#)),
            ("matching_algorithm", number().optional().describe(r#"0=none (only runs on demand), 1=any word, 2=all words, 3=exact match, 4=regex, 5=fuzzy"#)),
            ("is_insensitive", boolean().optional()),
            ("sample_document", number().nullable().optional().describe(r#"Document ID the Paperless web UI shows when editing the zones"#)),
            ("enabled", boolean().optional().describe(r#"Disabled templates never run automatically but can still be run on demand"#)),
            ("combine_formats", record().optional().describe(r#"How several zones that fill the same field are joined, keyed by that field: the custom field ID, or title, asn or created. The value is text with {zone name} tokens, e.g. { "12": "{Start} - {End}" }"#)),
            ("zones", array(zone()).optional().describe(r#"The complete list of zones; replaces the existing ones"#)),
            ("owner", number().nullable().optional().describe(r#"Owner user ID, or null to make it unowned (visible to everyone)"#)),
            ("set_permissions", set_permissions()),
        ]),
        |ctx, a| async move {
            let body = Value::Object(a.rest(&["id"]));
            Ok(ok(ctx.client.patch(&format!("/api/ocr_templates/{}/", a.num_str("id")), &body).await?))
        },
    );

    r.tool(
        "get_ocr_page_image",
        r#"Render one page of a document as an image for vision-capable models, to measure OCR template zones on. PDF pages render at 150 dpi (PNG on Paperless-ngx 3.6.0, JPEG on later releases); the text part of the result gives the image's width and height in pixels. Measure x, y, width and height of a zone on this image and save its width and height as the template's source_width and source_height. Needs permission to view OCR templates. Requires Paperless-ngx 3.6+."#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
            ("page", number().min(1.0).describe(r#"1-based page number"#)),
        ]),
        |ctx, a| async move {
            let page = a.num_str("page");
            let res = ctx
                .client
                .download(&format!("/api/ocr_templates/document-page-image/{}/{page}/", a.num_str("id")), Init::new())
                .await?;
            if !res.ok() {
                return Err(Error::new(format!("{} {}: {}", res.status(), res.status_text(), res.text().await?)));
            }
            let ct = res.header("content-type").unwrap_or_default();
            let mime = ct.split(';').next().unwrap_or("").trim();
            let mime = if mime.is_empty() { "image/png" } else { mime };
            if !mime.starts_with("image/") {
                return Err(Error::new(format!(
                    "Expected an image but the server sent {mime}; this needs Paperless-ngx 3.6+"
                )));
            }
            let bytes = res.bytes().await?;
            let mut info = json!({"page": a.get("page"), "content_type": mime});
            if let Some((width, height)) = image_size(&bytes) {
                info["width"] = json!(width);
                info["height"] = json!(height);
            }
            Ok(image_with_info(&bytes, mime, &info))
        },
    );

    r.tool(
        "test_ocr_zone",
        r#"Preview what a zone reads from a document without changing anything: the raw OCR text, the value after the zone's transform and whether it matches validation_regex. Pass the width and height of the get_ocr_page_image image the coordinates were measured on as zone_source_width and zone_source_height; without them x, y, width and height are pixels of the 300 dpi render the OCR reads, twice the size of that image. Needs permission to view OCR templates. Requires Paperless-ngx 3.6+."#,
        object(vec![
            ("document", number().describe(r#"Document ID"#)),
            ("zone", test_zone()),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/ocr_templates/test-zone/", &a.to_value()).await?)) },
    );

    r.tool(
        "run_zone_ocr",
        r#"Run zone OCR on one document: read the zones of OCR templates into the document's fields, overwriting the values those zones fill (a zone that finds nothing leaves its field unchanged). Without `template`, every enabled template that matches the document and that you can view runs; with it, that template runs even if it does not match or is disabled. The run happens in the background: the response contains a task_id (check it with list_tasks), or result "skipped" with reason no_template when no template applies. You need permission to change the document. Requires Paperless-ngx 3.6+."#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
            ("template", number().nullable().optional().describe(r#"Run only this OCR template"#)),
            ("version", number().optional().describe(r#"File version ID to read the zones from (default: the latest version)"#)),
        ]),
        |ctx, a| async move {
            let qs = Qs::new().add("version", a.get("version")).build();
            let body = Value::Object(a.rest(&["id", "version"]));
            Ok(ok(ctx
                .client
                .post(&format!("/api/documents/{}/run-zone-ocr/{qs}", a.num_str("id")), &body)
                .await?))
        },
    );

    r.tool(
        "run_zone_ocr_documents",
        r#"Run zone OCR on several documents: read the zones of OCR templates into each document's fields, overwriting the values those zones fill. Without `template`, every enabled template that matches a document and that you can view runs on it; with it, that template runs on all of them. Uses the latest version of each document. The run happens in the background: the response contains a task_id (check it with list_tasks). You need permission to change the documents. Requires Paperless-ngx 3.6+."#,
        object(vec![
            ("documents", array(number()).optional().describe(r#"Explicit document IDs"#)),
            ("all", boolean().optional().describe(r#"Apply to every document matching `filters` instead of a list"#)),
            ("filters", record().optional().describe(r#"Filter object used when `all` is true, e.g. { tags__id__all: [3] }"#)),
            ("excluded_documents", array(number()).optional().describe(r#"Document IDs to leave out when `all` is true"#)),
            ("template", number().nullable().optional().describe(r#"Run only this OCR template"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/documents/run_zone_ocr/", &a.to_value()).await?)) },
    );
}
