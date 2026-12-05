use crate::prelude::*;

const MAX_CONTENT: usize = 20000;

const LISTS: [(&str, &str, &str, &[&str]); 6] = [
    (
        "tags",
        "/api/tags/",
        "All tags (id, name, color, inbox flag, parent, document count)",
        &[
            "id",
            "name",
            "color",
            "is_inbox_tag",
            "parent",
            "document_count",
        ],
    ),
    (
        "correspondents",
        "/api/correspondents/",
        "All correspondents (id, name, document count, last correspondence)",
        &["id", "name", "document_count", "last_correspondence"],
    ),
    (
        "document-types",
        "/api/document_types/",
        "All document types (id, name, document count)",
        &["id", "name", "document_count"],
    ),
    (
        "storage-paths",
        "/api/storage_paths/",
        "All storage paths (id, name, path template, document count)",
        &["id", "name", "path", "document_count"],
    ),
    (
        "custom-fields",
        "/api/custom_fields/",
        "All custom fields (id, name, data type, extra data such as select options)",
        &["id", "name", "data_type", "extra_data", "document_count"],
    ),
    (
        "saved-views",
        "/api/saved_views/",
        "All saved views (id, name, filter rules, sort order)",
        &["id", "name", "filter_rules", "sort_field", "sort_reverse"],
    ),
];

pub fn register(r: &mut Registry) {
    for (name, path, description, fields) in LISTS {
        r.resource(
            name,
            &format!("paperless://{name}"),
            description,
            "application/json",
            false,
            move |ctx, _call| async move {
                let items = ctx.client.fetch_all_pages(path).await?;
                let mut picked = Vec::new();
                for item in &items {
                    if !matches!(item, Value::Object(_) | Value::Array(_)) {
                        return Err(Error::named(
                            "TypeError",
                            format!(
                                "Cannot use 'in' operator to search for '{}' in {}",
                                fields[0],
                                js::to_js_string(item)
                            ),
                        ));
                    }
                    picked.push(pick(item, fields));
                }
                Ok(Value::Array(picked))
            },
        );
    }

    r.resource(
        "document",
        "paperless://documents/{id}",
        format!("A single document's metadata plus its OCR text content (truncated to {MAX_CONTENT} characters; use get_document_content for the full text)"),
        "application/json",
        true,
        |ctx, call| async move {
            let id = call.vars.get("id").cloned().unwrap_or_default();
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
                return Err(Error::new(format!("Invalid document id: {id}")));
            }
            let mut doc = ctx.client.get(&format!("/api/documents/{id}/")).await?;
            if let Some(text) = doc.get("content").and_then(Value::as_str) {
                let len = js::utf16_len(text);
                if len > MAX_CONTENT {
                    let cut = js::utf16_slice(text, 0, MAX_CONTENT);
                    doc["content"] = json!(cut);
                    doc["content_length"] = json!(len);
                    doc["content_truncated"] = json!(true);
                }
            }
            Ok(doc)
        },
    );
}
