use crate::prelude::*;

fn null_read(key: &str) -> Error {
    Error::named(
        "TypeError",
        format!("Cannot read properties of null (reading '{key}')"),
    )
}

fn nullish(suggestions: &Value, key: &str) -> Result<Option<Value>> {
    if suggestions.is_null() {
        return Err(null_read(key));
    }
    Ok(match suggestions.get(key) {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.clone()),
    })
}

fn non_empty(suggestions: &Value, key: &str) -> Result<bool> {
    Ok(match nullish(suggestions, key)? {
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::String(t)) => !t.is_empty(),
        _ => false,
    })
}

fn first_of(suggestions: &Value, key: &str) -> Result<Option<Value>> {
    Ok(match nullish(suggestions, key)? {
        Some(Value::Array(a)) => a.into_iter().next(),
        Some(Value::String(t)) => t.chars().next().map(|c| json!(c.to_string())),
        _ => None,
    })
}

fn index0(suggestions: &Value, key: &str) -> Result<Value> {
    Ok(match nullish(suggestions, key)? {
        Some(Value::Array(a)) => a.into_iter().next().unwrap_or(Value::Null),
        Some(Value::String(t)) => t
            .chars()
            .next()
            .map_or(Value::Null, |c| json!(c.to_string())),
        _ => Value::Null,
    })
}

fn results_error(data: &Value) -> Error {
    if data.is_null() {
        return null_read("results");
    }
    match data.get("results") {
        None => Error::named(
            "TypeError",
            "data.results is not iterable (cannot read property undefined)",
        ),
        Some(Value::Null) => Error::named(
            "TypeError",
            "data.results is not iterable (cannot read property null)",
        ),
        Some(_) => Error::named(
            "TypeError",
            "Spread syntax requires ...iterable[Symbol.iterator] to be a function",
        ),
    }
}

async fn fetch_pages(client: &PaperlessClient, path: &str) -> Result<Vec<Value>> {
    let mut all = Vec::new();
    let mut page = 1;
    loop {
        let sep = if path.contains('?') { "&" } else { "?" };
        let data = client
            .get(&format!("{path}{sep}page={page}&page_size=100"))
            .await?;
        match data.get("results") {
            Some(Value::Array(items)) => all.extend(items.iter().cloned()),
            Some(Value::String(text)) => all.extend(text.chars().map(|c| json!(c.to_string()))),
            _ => return Err(results_error(&data)),
        }
        let has_next = match data.get("next") {
            None | Some(Value::Null) | Some(Value::Bool(false)) => false,
            Some(Value::String(s)) => !s.is_empty(),
            Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
            Some(_) => true,
        };
        if !has_next {
            break;
        }
        page += 1;
    }
    Ok(all)
}

fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

pub fn register(r: &mut Registry) {
    r.tool(
        "auto_classify_document",
        r#"Get AI suggestions for a document and apply them in one step. Returns what was changed."#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
            ("apply_correspondent", boolean().optional().describe(r#"Apply suggested correspondent (default true)"#)),
            ("apply_document_type", boolean().optional().describe(r#"Apply suggested document type (default true)"#)),
            ("apply_tags", boolean().optional().describe(r#"Apply suggested tags (default true)"#)),
            ("apply_storage_path", boolean().optional().describe(r#"Apply suggested storage path (default true)"#)),
        ]),
        |ctx, a| async move {
            let id = a.num_str("id");
            let suggestions_path = format!("/api/documents/{id}/suggestions/");
            let doc_path = format!("/api/documents/{id}/");
            let (suggestions, doc) = tokio::try_join!(
                ctx.client.get(&suggestions_path),
                ctx.client.get(&doc_path),
            )?;
            let wants = |key: &str| a.bool(key).unwrap_or(true);
            let mut updates = Map::new();
            if wants("apply_correspondent") {
                if let Some(v) = first_of(&suggestions, "correspondents")? {
                    updates.insert("correspondent".into(), v);
                }
            }
            if wants("apply_document_type") {
                if let Some(v) = first_of(&suggestions, "document_types")? {
                    updates.insert("document_type".into(), v);
                }
            }
            if wants("apply_tags") && non_empty(&suggestions, "tags")? {
                let current = match &doc {
                    Value::Null => {
                        return Err(Error::named(
                            "TypeError",
                            "Cannot read properties of null (reading 'tags')",
                        ))
                    }
                    other => other.get("tags").and_then(Value::as_array),
                }
                .ok_or_else(|| Error::named("TypeError", "doc.tags is not iterable"))?;
                let mut merged: Vec<Value> = Vec::new();
                let extra: Vec<Value> = match &suggestions["tags"] {
                    Value::Array(a) => a.clone(),
                    Value::String(t) => t.chars().map(|c| json!(c.to_string())).collect(),
                    _ => Vec::new(),
                };
                for tag in current.iter().chain(extra.iter()) {
                    if !merged.iter().any(|m| same_value(m, tag)) {
                        merged.push(tag.clone());
                    }
                }
                updates.insert("tags".into(), Value::Array(merged));
            }
            if wants("apply_storage_path") {
                if let Some(v) = first_of(&suggestions, "storage_paths")? {
                    updates.insert("storage_path".into(), v);
                }
            }
            if updates.is_empty() {
                return Ok(ok(json!({"id": a.get("id"), "message": "No suggestions available", "suggestions": suggestions})));
            }
            let updated = ctx
                .client
                .patch(&format!("/api/documents/{id}/"), &Value::Object(updates.clone()))
                .await?;
            Ok(ok(json!({"id": a.get("id"), "applied": updates, "suggestions": suggestions, "updated_document": updated})))
        },
    );

    r.tool(
        "process_inbox",
        r#"Review all inbox documents and return proposed classifications. Does NOT apply changes — returns a plan for review."#,
        object(vec![
            ("limit", number().optional().describe(r#"Max documents to process (default 20)"#)),
        ]),
        |ctx, a| async move {
            let max = a.f64("limit").filter(|l| *l != 0.0).unwrap_or(20.0);
            let qs = Qs::new().add("is_in_inbox", true).add("page_size", max).build();
            let data = ctx.client.get(&format!("/api/documents/{qs}")).await?;
            if data.is_null() {
                return Err(null_read("results"));
            }
            let docs = data
                .get("results")
                .and_then(Value::as_array)
                .ok_or_else(|| Error::named("TypeError", "data.results is not iterable"))?;
            let mut proposals: Vec<Value> = Vec::new();
            for doc in docs {
                let id = doc.get("id").cloned().unwrap_or(Value::Null);
                let path = format!("/api/documents/{}/suggestions/", js::display(doc.get("id")));
                let suggestions = match ctx.client.get(&path).await {
                    Ok(s) => s,
                    Err(e) => {
                        let mut m = Map::new();
                        m.insert("id".into(), id);
                        if let Some(t) = doc.get("title") {
                            m.insert("title".into(), t.clone());
                        }
                        m.insert("error".into(), json!(e.to_string()));
                        proposals.push(Value::Object(m));
                        continue;
                    }
                };
                let outcome = (|| -> Result<Value> {
                    let mut m = Map::new();
                    m.insert("id".into(), id.clone());
                    if let Some(t) = doc.get("title") {
                        m.insert("title".into(), t.clone());
                    }
                    let mut current = Map::new();
                    for key in ["correspondent", "document_type", "tags", "storage_path"] {
                        if let Some(v) = doc.get(key) {
                            current.insert(key.into(), v.clone());
                        }
                    }
                    m.insert("current".into(), Value::Object(current));
                    let correspondent = index0(&suggestions, "correspondents")?;
                    let document_type = index0(&suggestions, "document_types")?;
                    let tags = nullish(&suggestions, "tags")?.unwrap_or_else(|| json!([]));
                    let storage_path = index0(&suggestions, "storage_paths")?;
                    m.insert(
                        "suggested".into(),
                        json!({
                            "correspondent": correspondent,
                            "document_type": document_type,
                            "tags": tags,
                            "storage_path": storage_path,
                        }),
                    );
                    Ok(Value::Object(m))
                })();
                proposals.push(match outcome {
                    Ok(v) => v,
                    Err(e) => {
                        let mut m = Map::new();
                        m.insert("id".into(), id);
                        if let Some(t) = doc.get("title") {
                            m.insert("title".into(), t.clone());
                        }
                        m.insert("error".into(), json!(e.to_string()));
                        Value::Object(m)
                    }
                });
            }
            let mut out = Map::new();
            if let Some(count) = data.get("count") {
                out.insert("total_inbox".into(), count.clone());
            }
            out.insert("processed".into(), json!(proposals.len()));
            out.insert("proposals".into(), Value::Array(proposals));
            out.insert("note".into(), json!("Use auto_classify_document or update_document to apply changes."));
            Ok(ok(Value::Object(out)))
        },
    );

    r.tool(
        "bulk_tag_by_content",
        r#"Search for documents matching a query and add a tag to all results. On Paperless-ngx 3.5+ the tagging is queued: the response contains a task_id (check it with list_tasks) and the tags appear once that task has finished."#,
        object(vec![
            ("query", string().describe(r#"Search query to find matching documents"#)),
            ("tag_id", number().describe(r#"Tag ID to add to matching documents"#)),
            ("dry_run", boolean().optional().describe(r#"If true, only return matching documents without tagging"#)),
        ]),
        |ctx, a| async move {
            let query = a.req("query");
            let qs = Qs::new().add("query", query).add("fields", "id,title").build();
            let docs = fetch_pages(&ctx.client, &format!("/api/documents/{qs}")).await?;
            let ids: Vec<Value> = docs.iter().map(|d| d.get("id").cloned().unwrap_or(Value::Null)).collect();
            if a.bool("dry_run") == Some(true) {
                let matching: Vec<Value> = docs.iter().map(|d| pick(d, &["id", "title"])).collect();
                return Ok(ok(json!({
                    "query": query,
                    "tag_id": a.get("tag_id"),
                    "matching_documents": matching,
                    "count": ids.len(),
                    "note": "Dry run — no changes made. Set dry_run to false to apply.",
                })));
            }
            if ids.is_empty() {
                return Ok(ok(json!({"query": query, "tag_id": a.get("tag_id"), "message": "No documents matched the query"})));
            }
            let result = ctx
                .client
                .post(
                    "/api/documents/bulk_edit/",
                    &json!({"documents": ids, "method": "add_tag", "parameters": {"tag": a.get("tag_id")}}),
                )
                .await?;
            Ok(ok(json!({"query": query, "tag_id": a.get("tag_id"), "tagged_count": ids.len(), "result": result})))
        },
    );
}
