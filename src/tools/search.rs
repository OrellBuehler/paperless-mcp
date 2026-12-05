use crate::embeddings::Embeddings;
use crate::prelude::*;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::sync::Arc;

const BATCH_SIZE: usize = 20;

fn content_hash(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))[..16].to_string()
}

fn embeddings(ctx: &Ctx) -> Result<Arc<Embeddings>> {
    ctx.embeddings
        .clone()
        .ok_or_else(|| Error::new("Embeddings are not enabled"))
}

pub fn register(r: &mut Registry) {
    r.tool(
        "semantic_search",
        r#"Search documents by meaning using vector embeddings. Requires sync_embeddings to be run first."#,
        object(vec![
            ("query", string().describe(r#"Natural language search query"#)),
            ("limit", number().optional().describe(r#"Max results (default 10)"#)),
        ]),
        |ctx, a| async move { let emb = embeddings(&ctx)?;
            let limit = a.f64("limit").filter(|l| *l != 0.0).unwrap_or(10.0);
            let query = emb.embed_single(a.req("query")).await?;
            let hits = emb.store.search_similar(&query, limit * 5.0)?;
            if hits.is_empty() {
                return Ok(ok(json!({"count": 0, "results": []})));
            }
            let ids = Value::Array(hits.iter().map(|h| json!(h.id)).collect());
            let qs = Qs::new().add("id__in", ids).add("page_size", hits.len()).build();
            let resp = ctx.client.get(&format!("/api/documents/{qs}")).await?;
            let allowed: HashSet<i64> = resp
                .get("results")
                .and_then(Value::as_array)
                .map(|r| r.iter().filter_map(|d| d.get("id").and_then(Value::as_i64)).collect())
                .unwrap_or_default();
            let kept: Vec<_> = hits.iter().filter(|h| allowed.contains(&h.id)).collect();
            let take = if limit < 0.0 {
                (kept.len() as f64 + limit.trunc()).max(0.0) as usize
            } else {
                (limit.trunc() as usize).min(kept.len())
            };
            let results: Vec<Value> = kept[..take]
                .iter()
                .map(|h| json!({"id": h.id, "title": h.title, "distance": h.distance}))
                .collect();
            Ok(ok(json!({"count": results.len(), "results": results}))) },
    );

    if r.ctx.is_admin() {
        r.tool(
            "sync_embeddings",
            r#"Sync document embeddings to the local vector database. Indexes all documents for semantic search. Only re-embeds documents whose content has changed. Admin only."#,
            object(vec![
                ("force", boolean().optional().describe(r#"Force re-embedding of all documents"#)),
            ]),
            |ctx, a| async move { let emb = embeddings(&ctx)?;
                let provider = emb.provider_info();
                let docs = ctx.admin.fetch_all_pages("/api/documents/").await?;
                let indexed_ids = emb.store.indexed_doc_ids()?;
                let (mut indexed, mut skipped, mut removed) = (0usize, 0usize, 0usize);
                let mut errors: Vec<String> = Vec::new();
                let current: HashSet<i64> = docs.iter().filter_map(|d| d.get("id").and_then(Value::as_i64)).collect();
                for id in indexed_ids {
                    if !current.contains(&id) {
                        emb.store.remove_document(id)?;
                        removed += 1;
                    }
                }
                let force = a.bool("force") == Some(true);
                for batch in docs.chunks(BATCH_SIZE) {
                    let mut pending: Vec<(&Value, String, String)> = Vec::new();
                    for doc in batch {
                        let step: Result<Option<(String, String)>> = async {
                            let mut content = doc.get("content").cloned();
                            if !js::truthy(content.as_ref()) {
                                let detail = ctx.admin.get(&format!("/api/documents/{}/", js::display(doc.get("id")))).await?;
                                content = detail.get("content").cloned();
                            }
                            if !js::truthy(content.as_ref()) {
                                return Ok(None);
                            }
                            let content = js::display(content.as_ref());
                            let hash = content_hash(&content);
                            let id = doc.get("id").and_then(Value::as_i64).unwrap_or(0);
                            if !force && emb.store.document_hash(id)?.as_deref() == Some(hash.as_str()) {
                                return Ok(None);
                            }
                            Ok(Some((content, hash)))
                        }
                        .await;
                        match step {
                            Ok(Some((content, hash))) => pending.push((doc, content, hash)),
                            Ok(None) => skipped += 1,
                            Err(e) => errors.push(format!("Doc {}: {e}", js::display(doc.get("id")))),
                        }
                    }
                    if pending.is_empty() {
                        continue;
                    }
                    let run: Result<()> = async {
                        let texts: Vec<String> = pending
                            .iter()
                            .map(|(doc, content, _)| {
                                js::utf16_slice(&format!("{}\n\n{content}", js::display(doc.get("title"))), 0, 8000)
                            })
                            .collect();
                        let vectors = emb.embed(&texts).await?;
                        for ((doc, _, hash), vector) in pending.iter().zip(vectors.iter()) {
                            let id = doc.get("id").and_then(Value::as_i64).unwrap_or(0);
                            emb.store.upsert_document(id, &js::display(doc.get("title")), hash, vector)?;
                            indexed += 1;
                        }
                        Ok(())
                    }
                    .await;
                    if let Err(e) = run {
                        errors.push(format!("Batch embed error: {e}"));
                    }
                }
                let stats = emb.store.stats()?;
                let mut out = Map::new();
                out.insert("provider".into(), provider);
                out.insert("indexed".into(), json!(indexed));
                out.insert("skipped".into(), json!(skipped));
                out.insert("removed".into(), json!(removed));
                out.insert("total_in_db".into(), stats["indexed_documents"].clone());
                out.insert("db_path".into(), stats["db_path"].clone());
                if !errors.is_empty() {
                    out.insert("errors".into(), json!(errors));
                }
                Ok(ok(Value::Object(out))) },
        );
    }

    r.tool(
        "embedding_status",
        r#"Get the status of the local vector embedding database"#,
        object(vec![]),
        |ctx, _a| async move {
            let emb = embeddings(&ctx)?;
            let stats = emb.store.stats()?;
            let provider = emb.provider_info();
            let mut out = Map::new();
            out.insert(
                "indexed_documents".into(),
                stats["indexed_documents"].clone(),
            );
            if ctx.is_admin() {
                out.insert("db_path".into(), stats["db_path"].clone());
            }
            if let Value::Object(p) = provider {
                out.extend(p);
            }
            Ok(ok(Value::Object(out)))
        },
    );
}
