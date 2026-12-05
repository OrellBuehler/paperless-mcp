use crate::download::{download_url, DownloadOptions};
use crate::prelude::*;
use futures_util::FutureExt;
use std::collections::HashMap;

type Group = (String, Map<String, Value>, Vec<Value>, usize);

fn results_of(value: &Value) -> Result<&Vec<Value>> {
    value
        .get("results")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            Error::named(
                "TypeError",
                "Cannot read properties of undefined (reading 'length')",
            )
        })
}

fn bump(map: &mut Map<String, Value>, key: String) {
    let n = map.get(&key).and_then(Value::as_i64).unwrap_or(0);
    map.insert(key, json!(n + 1));
}

fn disposition_filename(header: &str) -> Option<String> {
    let mut from = 0;
    while let Some(found) = header[from..].find("filename") {
        let mut rest = &header[from + found + "filename".len()..];
        let skip = rest.find([';', '=', '\n']).unwrap_or(rest.len());
        rest = &rest[skip..];
        if let Some(value) = rest.strip_prefix('=') {
            let quoted = value
                .chars()
                .next()
                .filter(|q| matches!(q, '"' | '\''))
                .and_then(|q| {
                    let inner = &value[1..];
                    let end = inner
                        .find([q, '\n'])
                        .filter(|i| inner[*i..].starts_with(q))?;
                    Some(&value[..end + 2])
                });
            let matched = quoted.unwrap_or_else(|| {
                let end = value.find([';', '\n']).unwrap_or(value.len());
                &value[..end]
            });
            return Some(matched.replace(['\'', '"'], ""));
        }
        from += found + 1;
    }
    None
}

pub fn register(r: &mut Registry) {
    r.tool(
        "get_document_content",
        r#"Get the text content of a document (OCR'd text for PDFs, raw text for text files)"#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
            ("max_length", number().optional().describe(r#"Truncate content to this many characters"#)),
        ]),
        |ctx, a| async move { let id = a.num_str("id");
            let mut content = ctx.client.get_document_content(&id).await?;
            if content.is_empty() {
                let doc = ctx.client.get(&format!("/api/documents/{id}/")).await?;
                content = doc.get("content").and_then(Value::as_str).unwrap_or("").to_string();
            }
            if content.is_empty() {
                return Ok(ok(json!({"id": a.get("id"), "content": "", "note": "No text content available for this document"})));
            }
            let total = js::utf16_len(&content);
            if let Some(max) = a.f64("max_length").filter(|m| *m != 0.0) {
                if total as f64 > max {
                    content = format!(
                        "{}\n\n[Truncated at {} characters, total: {}]",
                        js::slice_to(&content, max),
                        js::number_to_string(max),
                        total
                    );
                }
            }
            Ok(ok(json!({"id": a.get("id"), "length": js::utf16_len(&content), "content": content}))) },
    );

    r.tool(
        "get_documents",
        r#"Get full details (including OCR text content) for one or more documents by ID. Use this after list_documents/search_documents, which return metadata only."#,
        object(vec![
            ("ids", array(number()).describe(r#"Document IDs to fetch in full"#)),
            ("max_content_length", number().optional().describe(r#"Truncate each document's content to this many characters"#)),
        ]),
        |ctx, a| async move { let ids = a.array("ids").cloned().unwrap_or_default();
            let docs = js::promise_all(
                ids.iter()
                    .map(|id| {
                        let client = ctx.client.clone();
                        let path = format!("/api/documents/{}/", js::to_js_string(id));
                        async move { client.get(&path).await }.boxed()
                    })
                    .collect(),
            )
            .await?;
            let max = a.f64("max_content_length").filter(|m| *m != 0.0);
            let result: Vec<Value> = docs
                .into_iter()
                .map(|mut doc| {
                    if let (Some(max), Some(text)) = (max, doc.get("content").and_then(Value::as_str)) {
                        let len = js::utf16_len(text);
                        if len as f64 > max {
                            let cut = js::slice_to(text, max);
                            doc["content"] = json!(cut);
                            doc["content_length"] = json!(len);
                            doc["content_truncated"] = json!(true);
                        }
                    }
                    doc
                })
                .collect();
            Ok(ok(Value::Array(result))) },
    );

    r.tool(
        "get_documents_by_correspondent",
        r#"Find a correspondent by name and list their documents"#,
        object(vec![
            (
                "name",
                string().describe(r#"Correspondent name (partial match)"#),
            ),
            ("page", number().optional()),
            ("page_size", number().optional()),
        ]),
        |ctx, a| async move {
            let name = a.req("name");
            let corrs = ctx
                .client
                .get(&format!(
                    "/api/correspondents/{}",
                    Qs::new().add("name__icontains", name).build()
                ))
                .await?;
            let results = results_of(&corrs)?;
            if results.is_empty() {
                return Ok(ok(
                    json!({"query": name, "message": "No correspondents found matching that name"}),
                ));
            }
            let correspondent = &results[0];
            let page = a.f64("page").filter(|p| *p != 0.0).unwrap_or(1.0);
            let page_size = a.f64("page_size").filter(|p| *p != 0.0).unwrap_or(25.0);
            let qs = Qs::new()
                .add("correspondent__id", correspondent.get("id").cloned())
                .add("page", page)
                .add("page_size", page_size)
                .add("ordering", "-created")
                .build();
            let docs = ctx.client.get(&format!("/api/documents/{qs}")).await?;
            let mut out = Map::new();
            out.insert(
                "correspondent".into(),
                pick(correspondent, &["id", "name", "document_count"]),
            );
            if results.len() > 1 {
                out.insert(
                    "other_matches".into(),
                    Value::Array(
                        results[1..]
                            .iter()
                            .map(|c| pick(c, &["id", "name"]))
                            .collect(),
                    ),
                );
            }
            out.insert("documents".into(), docs);
            Ok(ok(Value::Object(out)))
        },
    );

    r.tool(
        "monthly_summary",
        r#"Get a summary of documents added or created in a given month"#,
        object(vec![
            ("year", number().describe(r#"Year (e.g. 2024)"#)),
            ("month", number().describe(r#"Month (1-12)"#)),
        ]),
        |ctx, a| async move { let (year, month) = (a.num("year"), a.num("month"));
            let padded = js::pad_start(&js::number_to_string(month), 2, '0');
            let start = format!("{}-{padded}-01", js::number_to_string(year));
            let (end_month, end_year) = if month == 12.0 { (1.0, year + 1.0) } else { (month + 1.0, year) };
            let end = format!(
                "{}-{}-01",
                js::number_to_string(end_year),
                js::pad_start(&js::number_to_string(end_month), 2, '0')
            );
            let qs = Qs::new()
                .add("added__date__gte", start)
                .add("added__date__lt", end)
                .add("ordering", "-added")
                .build();
            let docs = ctx.client.fetch_all_pages(&format!("/api/documents/{qs}")).await?;
            let mut by_type = Map::new();
            let mut by_correspondent = Map::new();
            for doc in &docs {
                let key = if js::truthy(doc.get("document_type")) {
                    js::display(doc.get("document_type"))
                } else {
                    "unclassified".into()
                };
                bump(&mut by_type, key);
                let key = if js::truthy(doc.get("correspondent")) {
                    js::display(doc.get("correspondent"))
                } else {
                    "unknown".into()
                };
                bump(&mut by_correspondent, key);
            }
            Ok(ok(json!({
                "period": format!("{}-{padded}", js::number_to_string(year)),
                "total_added": docs.len(),
                "by_document_type_id": js::order_keys(Value::Object(by_type)),
                "by_correspondent_id": js::order_keys(Value::Object(by_correspondent)),
                "documents": docs
                    .iter()
                    .map(|d| pick(d, &["id", "title", "created", "added", "correspondent", "document_type"]))
                    .collect::<Vec<_>>(),
            }))) },
    );

    r.tool(
        "yearly_document_check",
        r#"Compare documents of a year against the previous year, grouped by correspondent + document type. Lists combinations present last year but missing this year — useful for spotting missing recurring documents (salary certificate, bank tax statement, insurance summary) when preparing a tax report."#,
        object(vec![
            ("year", number().describe(r#"Year to check (e.g. 2025), compared against the previous year"#)),
            ("tags__id__all", array(number()).optional().describe(r#"Only consider documents with ALL these tags"#)),
        ]),
        |ctx, a| async move { let year = a.num("year");
            let tags = a.get("tags__id__all").cloned();
            let fetch_year = |y: f64| {
                let client = ctx.client.clone();
                let qs = Qs::new()
                    .add("created__date__gte", format!("{}-01-01", js::number_to_string(y)))
                    .add("created__date__lt", format!("{}-01-01", js::number_to_string(y + 1.0)))
                    .add("tags__id__all", tags.clone())
                    .build();
                async move { client.fetch_all_pages(&format!("/api/documents/{qs}")).await }
            };
            let mut settled = js::promise_all(vec![
                fetch_year(year).boxed(),
                fetch_year(year - 1.0).boxed(),
                ctx.client.fetch_all_pages("/api/correspondents/").boxed(),
                ctx.client.fetch_all_pages("/api/document_types/").boxed(),
            ])
            .await?
            .into_iter();
            let (current, previous, corrs, types) = (
                settled.next().unwrap_or_default(),
                settled.next().unwrap_or_default(),
                settled.next().unwrap_or_default(),
                settled.next().unwrap_or_default(),
            );
            let names = |items: &[Value]| -> HashMap<String, Value> {
                items
                    .iter()
                    .filter_map(|c| Some((js::to_js_string(c.get("id")?), c.get("name")?.clone())))
                    .collect()
            };
            let (corr_names, type_names) = (names(&corrs), names(&types));
            let describe = |doc: &Value| -> Map<String, Value> {
                let mut m = Map::new();
                let mut put = |key: &str, value: Option<Value>| {
                    if let Some(v) = value {
                        m.insert(key.to_string(), v);
                    }
                };
                let lookup = |field: &str, table: &HashMap<String, Value>| -> Option<Value> {
                    if js::truthy(doc.get(field)) {
                        table.get(&js::display(doc.get(field))).cloned()
                    } else {
                        Some(Value::Null)
                    }
                };
                put("correspondent", doc.get("correspondent").cloned());
                put("correspondent_name", lookup("correspondent", &corr_names));
                put("document_type", doc.get("document_type").cloned());
                put("document_type_name", lookup("document_type", &type_names));
                m
            };
            let group = |docs: &[Value]| -> Vec<Group> {
                let mut groups: Vec<Group> = Vec::new();
                for doc in docs {
                    let part = |f: &str| match doc.get(f) {
                        None | Some(Value::Null) => "none".to_string(),
                        Some(v) => js::to_js_string(v),
                    };
                    let key = format!("{}|{}", part("correspondent"), part("document_type"));
                    let title = doc.get("title").cloned().unwrap_or(Value::Null);
                    match groups.iter_mut().find(|g| g.0 == key) {
                        Some(g) => {
                            g.3 += 1;
                            if g.2.len() < 3 {
                                g.2.push(title);
                            }
                        }
                        None => groups.push((key, describe(doc), vec![title], 1)),
                    }
                }
                groups
            };
            let current_groups = group(&current);
            let previous_groups = group(&previous);
            let finish = |(_, mut fields, titles, count): Group, label: &str| {
                fields.insert("count".into(), json!(count));
                fields.insert(label.into(), Value::Array(titles));
                Value::Object(fields)
            };
            let missing: Vec<Value> = previous_groups
                .iter()
                .filter(|g| !current_groups.iter().any(|c| c.0 == g.0))
                .map(|g| finish(g.clone(), "example_titles_from_previous_year"))
                .collect();
            let added: Vec<Value> = current_groups
                .iter()
                .filter(|g| !previous_groups.iter().any(|p| p.0 == g.0))
                .map(|g| finish(g.clone(), "example_titles"))
                .collect();
            let both = previous_groups
                .iter()
                .filter(|g| current_groups.iter().any(|c| c.0 == g.0))
                .count();
            let mut totals = Map::new();
            totals.insert(js::number_to_string(year), json!(current.len()));
            totals.insert(js::number_to_string(year - 1.0), json!(previous.len()));
            Ok(ok(json!({
                "year": year,
                "previous_year": year - 1.0,
                "total_documents": js::order_keys(Value::Object(totals)),
                "missing_this_year": missing,
                "new_this_year": added,
                "combos_in_both": both,
            }))) },
    );

    r.tool(
        "upload_from_url",
        r#"Download a file from a URL (max 100 MB, redirects are not followed) and upload it to Paperless-ngx. Over the HTTP transport, private and local addresses are refused."#,
        object(vec![
            ("url", string().describe(r#"URL to download the file from"#)),
            ("title", string().optional()),
            ("correspondent", number().optional()),
            ("document_type", number().optional()),
            ("storage_path", number().optional()),
            ("tags", array(number()).optional()),
        ]),
        |ctx, a| async move { let url = a.req("url");
            let parsed = url::Url::parse(url).map_err(|_| Error::named("TypeError", "Invalid URL"))?;
            if !["http", "https"].contains(&parsed.scheme()) {
                return Err(Error::new(format!(
                    "Unsupported URL scheme: {}:. Only http and https are allowed.",
                    parsed.scheme()
                )));
            }
            let downloaded = download_url(
                &parsed,
                DownloadOptions {
                    max_bytes: 100 * 1024 * 1024,
                    idle_timeout_ms: ctx.client.timeout_ms(),
                    block_private: ctx.config.is_http(),
                },
            )
            .await?;
            let mut filename = url
                .rsplit('/')
                .next()
                .and_then(|s| s.split('?').next())
                .filter(|s| !s.is_empty())
                .unwrap_or("document")
                .to_string();
            if let Some(name) = downloaded
                .headers
                .get("content-disposition")
                .and_then(|v| v.to_str().ok())
                .and_then(disposition_filename)
            {
                filename = name;
            }
            let mime = downloaded
                .headers
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .filter(|v| !v.is_empty())
                .unwrap_or("application/octet-stream")
                .to_string();
            let mut form = Form::new().bytes("document", downloaded.data, &filename, &mime);
            if let Some(v) = a.str("title") {
                form = form.text("title", v);
            }
            for key in ["correspondent", "document_type", "storage_path"] {
                if a.has(key) {
                    form = form.text(key, a.num_str(key));
                }
            }
            for tag in a.array("tags").into_iter().flatten() {
                form = form.text("tags", js::to_js_string(tag));
            }
            let res = ctx.client.upload("/api/documents/post_document/", form, "POST").await?;
            if !res.ok() {
                return Err(Error::new(format!("Upload failed: {}: {}", res.status(), res.text().await?)));
            }
            let location = res.header("location");
            Ok(ok(match res.json().await {
                Ok(v) => v,
                Err(_) => json!({"status": "accepted", "task": location, "filename": filename, "source_url": url}),
            })) },
    );
}
