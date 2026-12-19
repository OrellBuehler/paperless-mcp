use crate::prelude::*;

pub fn register(r: &mut Registry) {
    r.tool(
        "get_config",
        r#"Get the Paperless application configuration (OCR and barcode settings)"#,
        object(vec![]),
        |ctx, _a| async move { Ok(ok(ctx.client.get("/api/config/").await?)) },
    );

    r.tool(
        "update_config",
        r#"Update the Paperless application configuration (partial update). Affects OCR and barcode handling for future consumption."#,
        object(vec![
            ("id", number().describe(r#"Configuration ID, normally 1"#)),
            ("output_type", string().nullable().optional().describe(r#"e.g. pdfa, pdf"#)),
            ("language", string().nullable().optional().describe(r#"OCR language, e.g. deu or eng"#)),
            ("pages", number().nullable().optional().describe(r#"Limit OCR to the first N pages"#)),
            ("mode", string().nullable().optional().describe(r#"OCR mode. Paperless-ngx 3.x: auto, redo, force, off. 2.x: skip, redo, force, skip_noarchive"#)),
            ("skip_archive_file", string().nullable().optional().describe(r#"Paperless-ngx 2.x only (never, with_text, always); 3.x uses archive_file_generation"#)),
            ("archive_file_generation", string().nullable().optional().describe(r#"When to create the archive file: auto, always, never. Paperless-ngx 3.x"#)),
            ("image_dpi", number().nullable().optional()),
            ("unpaper_clean", string().nullable().optional()),
            ("deskew", boolean().nullable().optional()),
            ("rotate_pages", boolean().nullable().optional()),
            ("rotate_pages_threshold", number().nullable().optional()),
            ("max_image_pixels", number().nullable().optional()),
            ("color_conversion_strategy", string().nullable().optional()),
            ("user_args", record().nullable().optional().describe(r#"Extra OCRmyPDF arguments"#)),
            ("app_title", string().nullable().optional()),
            ("app_logo", string().nullable().optional()),
            ("barcodes_enabled", boolean().nullable().optional()),
            ("barcode_store_values", boolean().nullable().optional().describe(r#"Store the content of every detected barcode with the document so it can be listed and searched. Paperless-ngx 3.3+"#)),
            ("barcode_enable_tiff_support", boolean().nullable().optional()),
            ("barcode_string", string().nullable().optional()),
            ("barcode_retain_split_pages", boolean().nullable().optional()),
            ("barcode_enable_asn", boolean().nullable().optional()),
            ("barcode_asn_prefix", string().nullable().optional()),
            ("barcode_upscale", number().nullable().optional()),
            ("barcode_dpi", number().nullable().optional()),
            ("barcode_max_pages", number().nullable().optional()),
            ("barcode_enable_tag", boolean().nullable().optional()),
            ("barcode_tag_mapping", record().nullable().optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx.client.patch(&format!("/api/config/{}/", a.num_str("id")), &Value::Object(a.rest(&["id"]))).await?))
        },
    );

    r.tool(
        "get_ui_settings",
        r#"Get the current user's UI settings, permissions and display preferences"#,
        object(vec![]),
        |ctx, _a| async move { Ok(ok(ctx.client.get("/api/ui_settings/").await?)) },
    );

    r.tool(
        "get_profile",
        r#"Get the current user's profile (email, first/last name, social accounts)"#,
        object(vec![]),
        |ctx, _a| async move { Ok(ok(ctx.client.get("/api/profile/").await?)) },
    );

    r.tool(
        "get_remote_version",
        r#"Check whether a newer Paperless-ngx release is available upstream"#,
        object(vec![]),
        |ctx, _a| async move { Ok(ok(ctx.client.get("/api/remote_version/").await?)) },
    );

    r.tool(
        "get_release_notes",
        r#"Get the Paperless-ngx release notes (as HTML) for the releases newer than `since`, up to and including `until`. Without `since` only the notes of the `until` release are returned. The server fetches them from GitHub, so the list is empty when it cannot reach GitHub. Requires Paperless-ngx 3.6+."#,
        object(vec![
            ("since", string().optional().describe(r#"Version to start after, e.g. 3.5.1"#)),
            ("until", string().optional().describe(r#"Newest version to include (default: the version the server runs)"#)),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/release_notes/{}", build_qs(a.map())))
                .await?))
        },
    );

    r.tool(
        "list_logs",
        r#"List the available server log files"#,
        object(vec![]),
        |ctx, _a| async move { Ok(ok(ctx.client.get("/api/logs/").await?)) },
    );

    r.tool(
        "get_log",
        r#"Read one server log file's contents"#,
        object(vec![(
            "id",
            string().describe(r#"Log name, e.g. paperless or mail"#),
        )]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/logs/{}/", a.req("id")))
                .await?))
        },
    );

    r.tool(
        "list_trash",
        r#"List documents currently in the trash, with the date each is permanently removed"#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/trash/{}", build_qs(a.map())))
                .await?))
        },
    );

    r.tool(
        "restore_from_trash",
        r#"Restore trashed documents back into the archive"#,
        object(vec![(
            "documents",
            array(number()).describe(r#"Document IDs to restore"#),
        )]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .post(
                    "/api/trash/",
                    &json!({"action": "restore", "documents": a.get("documents")}),
                )
                .await?))
        },
    );

    r.tool(
        "empty_trash",
        r#"Permanently delete trashed documents. This cannot be undone. Omit `documents` to empty the entire trash."#,
        object(vec![
            ("documents", array(number()).optional().describe(r#"Document IDs to purge; omit to purge everything in the trash"#)),
        ]),
        |ctx, a| async move {
            let mut body = json!({"action": "empty"});
            if let Some(d) = a.get("documents") {
                body["documents"] = d.clone();
            }
            Ok(ok(ctx.client.post("/api/trash/", &body).await?))
        },
    );

    r.tool(
        "acknowledge_tasks",
        r#"Dismiss background tasks from the tasks list"#,
        object(vec![(
            "tasks",
            array(number()).describe(r#"Task IDs to acknowledge"#),
        )]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .post("/api/tasks/acknowledge/", &json!({"tasks": a.get("tasks")}))
                .await?))
        },
    );

    r.tool(
        "run_task",
        r#"Manually dispatch a background task. Superuser only, and requires Paperless-ngx 3.0+."#,
        object(vec![(
            "task_type",
            string_enum(&["train_classifier", "sanity_check", "llm_index"])
                .describe(r#"Which task to run"#),
        )]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .post("/api/tasks/run/", &a.to_value())
                .await?))
        },
    );

    r.tool(
        "get_task_summary",
        r#"Aggregated task statistics per task type. Requires Paperless-ngx 3.0+."#,
        object(vec![(
            "days",
            number()
                .optional()
                .describe(r#"Look-back window in days (1-365, default 30)"#),
        )]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/tasks/summary/{}", build_qs(a.map())))
                .await?))
        },
    );

    r.tool(
        "get_task_status_counts",
        r#"Counts of tasks grouped by status. Requires Paperless-ngx 3.0+."#,
        object(vec![]),
        |ctx, _a| async move { Ok(ok(ctx.client.get("/api/tasks/status_counts/").await?)) },
    );

    r.tool(
        "get_active_tasks",
        r#"Currently pending and running tasks (capped at 50). Requires Paperless-ngx 3.0+. Task fields follow the API version, as in list_tasks."#,
        object(vec![]),
        |ctx, _a| async move {
            Ok(ok(ctx.client.get("/api/tasks/active/").await?))
        },
    );
}
