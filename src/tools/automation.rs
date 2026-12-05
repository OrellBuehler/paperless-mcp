use crate::prelude::*;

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
}
