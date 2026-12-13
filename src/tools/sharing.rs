use crate::prelude::*;

pub fn register(r: &mut Registry) {
    r.tool(
        "list_share_links",
        r#"List public share links"#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/share_links/{}", build_qs(a.map())))
                .await?))
        },
    );

    r.tool(
        "get_share_link",
        r#"Get a single share link by ID"#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/share_links/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "get_document_share_links",
        r#"List all share links pointing at one document"#,
        object(vec![("id", number().describe(r#"Document ID"#))]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/documents/{}/share_links/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "create_share_link",
        r#"Create a public share link for a document. Anyone with the returned slug URL can read it."#,
        object(vec![
            ("document", number().describe(r#"Document ID"#)),
            ("expiration", string().nullable().optional().describe(r#"ISO 8601 datetime when the link stops working, or null for no expiry"#)),
            ("file_version", string_enum(&["archive", "original"]).optional().describe(r#"Which file version the link serves"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/share_links/", &a.to_value()).await?)) },
    );

    r.tool(
        "list_share_link_bundles",
        r#"List share link bundles (one link serving a zip of several documents). Requires Paperless-ngx 3.0+."#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.get(&format!("/api/share_link_bundles/{}", build_qs(a.map()))).await?)) },
    );

    r.tool(
        "get_share_link_bundle",
        r#"Get a single share link bundle by ID. Requires Paperless-ngx 3.0+."#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/share_link_bundles/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "create_share_link_bundle",
        r#"Create a share link bundle serving several documents as one zip. Requires Paperless-ngx 3.0+."#,
        object(vec![
            ("document_ids", array(number()).describe(r#"Document IDs to include"#)),
            ("expiration_days", number().nullable().optional().describe(r#"Days until the link expires"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/share_link_bundles/", &a.to_value()).await?)) },
    );

    r.tool(
        "rebuild_share_link_bundle",
        r#"Rebuild a share link bundle's zip after its documents changed. Requires Paperless-ngx 3.0+."#,
        object(vec![
            ("id", number()),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.fetch(&format!("/api/share_link_bundles/{}/rebuild/", a.num_str("id")), Init::new().method("POST")).await?)) },
    );

    r.tool(
        "email_document",
        r#"Email a single document as an attachment"#,
        object(vec![
            ("id", number().describe(r#"Document ID"#)),
            (
                "addresses",
                string().describe(r#"Comma-separated recipient email addresses"#),
            ),
            ("subject", string()),
            ("message", string()),
            (
                "use_archive_version",
                boolean()
                    .optional()
                    .describe(r#"Send the archived PDF instead of the original file"#),
            ),
        ]),
        |ctx, a| async move {
            let mut body = a.rest(&["id"]);
            body.insert(
                "documents".to_string(),
                Value::Array(a.get("id").cloned().into_iter().collect()),
            );
            Ok(ok(ctx
                .client
                .post("/api/documents/email/", &Value::Object(body))
                .await?))
        },
    );

    r.tool(
        "email_documents",
        r#"Email several documents as attachments in one message"#,
        object(vec![
            ("documents", array(number()).describe(r#"Document IDs"#)),
            (
                "addresses",
                string().describe(r#"Comma-separated recipient email addresses"#),
            ),
            ("subject", string()),
            ("message", string()),
            (
                "use_archive_version",
                boolean()
                    .optional()
                    .describe(r#"Send the archived PDFs instead of the original files"#),
            ),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .post("/api/documents/email/", &a.to_value())
                .await?))
        },
    );
}
