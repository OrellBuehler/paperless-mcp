use crate::prelude::*;

pub fn register(r: &mut Registry) {
    r.tool(
        "list_mail_accounts",
        r#"List configured email accounts that Paperless polls for documents"#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/mail_accounts/{}", build_qs(a.map())))
                .await?))
        },
    );

    r.tool(
        "get_mail_account",
        r#"Get a single mail account by ID"#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/mail_accounts/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "create_mail_account",
        r#"Create a new mail account"#,
        object(vec![
            ("name", string()),
            ("imap_server", string()),
            ("username", string()),
            ("password", string()),
            ("imap_port", number().optional().describe(r#"Required when creating an account on Paperless-ngx 3.1.1+"#)),
            ("imap_security", number().optional().describe(r#"1=no encryption, 2=SSL, 3=STARTTLS"#)),
            ("character_set", string().optional()),
            ("is_token", boolean().optional().describe(r#"Treat password as an access token"#)),
            ("account_type", number().optional().describe(r#"1=IMAP, 2=Gmail OAuth, 3=Outlook OAuth"#)),
            ("owner", number().nullable().optional()),
            ("set_permissions", object(vec![
                ("view", object(vec![
                    ("users", array(number()).optional()),
                    ("groups", array(number()).optional()),
                ]).optional()),
                ("change", object(vec![
                    ("users", array(number()).optional()),
                    ("groups", array(number()).optional()),
                ]).optional()),
            ]).optional().describe(r#"Sharing permissions: { view: { users, groups }, change: { users, groups } }"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/mail_accounts/", &a.to_value()).await?)) },
    );

    r.tool(
        "update_mail_account",
        r#"Update an existing mail account (partial update)"#,
        object(vec![
            ("id", number()),
            ("name", string().optional()),
            ("imap_server", string().optional()),
            ("username", string().optional()),
            ("password", string().optional()),
            ("imap_port", number().optional().describe(r#"Required when creating an account on Paperless-ngx 3.1.1+"#)),
            ("imap_security", number().optional().describe(r#"1=no encryption, 2=SSL, 3=STARTTLS"#)),
            ("character_set", string().optional()),
            ("is_token", boolean().optional().describe(r#"Treat password as an access token"#)),
            ("account_type", number().optional().describe(r#"1=IMAP, 2=Gmail OAuth, 3=Outlook OAuth"#)),
            ("owner", number().nullable().optional()),
            ("set_permissions", object(vec![
                ("view", object(vec![
                    ("users", array(number()).optional()),
                    ("groups", array(number()).optional()),
                ]).optional()),
                ("change", object(vec![
                    ("users", array(number()).optional()),
                    ("groups", array(number()).optional()),
                ]).optional()),
            ]).optional().describe(r#"Sharing permissions: { view: { users, groups }, change: { users, groups } }"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.patch(&format!("/api/mail_accounts/{}/", a.num_str("id")), &Value::Object(a.rest(&["id"]))).await?)) },
    );

    r.tool(
        "test_mail_account",
        r#"Test mail account credentials without saving them. Pass the full connection details."#,
        object(vec![
            ("name", string()),
            ("imap_server", string()),
            ("username", string()),
            ("password", string()),
            ("imap_port", number().optional().describe(r#"Required when creating an account on Paperless-ngx 3.1.1+"#)),
            ("imap_security", number().optional().describe(r#"1=no encryption, 2=SSL, 3=STARTTLS"#)),
            ("character_set", string().optional()),
            ("is_token", boolean().optional().describe(r#"Treat password as an access token"#)),
            ("account_type", number().optional().describe(r#"1=IMAP, 2=Gmail OAuth, 3=Outlook OAuth"#)),
            ("owner", number().nullable().optional()),
            ("set_permissions", object(vec![
                ("view", object(vec![
                    ("users", array(number()).optional()),
                    ("groups", array(number()).optional()),
                ]).optional()),
                ("change", object(vec![
                    ("users", array(number()).optional()),
                    ("groups", array(number()).optional()),
                ]).optional()),
            ]).optional().describe(r#"Sharing permissions: { view: { users, groups }, change: { users, groups } }"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/mail_accounts/test/", &a.to_value()).await?)) },
    );

    r.tool(
        "process_mail_account",
        r#"Trigger an immediate mail fetch for one account instead of waiting for the schedule"#,
        object(vec![("id", number().describe(r#"Mail account ID"#))]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .fetch(
                    &format!("/api/mail_accounts/{}/process/", a.num_str("id")),
                    Init::new().method("POST"),
                )
                .await?))
        },
    );

    r.tool(
        "list_mail_rules",
        r#"List mail rules (which messages get consumed, and how they are tagged)"#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/mail_rules/{}", build_qs(a.map())))
                .await?))
        },
    );

    r.tool(
        "get_mail_rule",
        r#"Get a single mail rule by ID"#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/mail_rules/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "create_mail_rule",
        r#"Create a new mail rule"#,
        object(vec![
            ("name", string()),
            ("account", number().describe(r#"Mail account ID"#)),
            ("enabled", boolean().optional()),
            ("folder", string().optional().describe(r#"Mail folder to scan, e.g. INBOX"#)),
            ("filter_from", string().nullable().optional()),
            ("filter_to", string().nullable().optional()),
            ("filter_subject", string().nullable().optional()),
            ("filter_body", string().nullable().optional()),
            ("filter_attachment_filename_include", string().nullable().optional()),
            ("filter_attachment_filename_exclude", string().nullable().optional()),
            ("maximum_age", number().optional().describe(r#"Only consider mails newer than this many days"#)),
            ("action", number().optional().describe(r#"1=delete, 2=move to folder, 3=mark read, 4=flag, 5=tag (2 and 5 need action_parameter)"#)),
            ("action_parameter", string().nullable().optional()),
            ("assign_title_from", number().optional().describe(r#"1=subject, 2=attachment filename, 3=do not assign"#)),
            ("assign_tags", array(number()).optional()),
            ("assign_correspondent_from", number().optional().describe(r#"1=none, 2=mail address, 3=name, 4=use assign_correspondent"#)),
            ("assign_correspondent", number().nullable().optional()),
            ("assign_document_type", number().nullable().optional()),
            ("assign_owner_from_rule", boolean().optional()),
            ("order", number().optional()),
            ("attachment_type", number().optional().describe(r#"1=attachments only, 2=include inline"#)),
            ("consumption_scope", number().optional().describe(r#"1=attachments only, 2=full mail as .eml, 3=both"#)),
            ("pdf_layout", number().optional().describe(r#"0=system default, 1=text then HTML, 2=HTML then text, 3=HTML only, 4=text only"#)),
            ("owner", number().nullable().optional()),
            ("set_permissions", object(vec![
                ("view", object(vec![
                    ("users", array(number()).optional()),
                    ("groups", array(number()).optional()),
                ]).optional()),
                ("change", object(vec![
                    ("users", array(number()).optional()),
                    ("groups", array(number()).optional()),
                ]).optional()),
            ]).optional().describe(r#"Sharing permissions: { view: { users, groups }, change: { users, groups } }"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.post("/api/mail_rules/", &a.to_value()).await?)) },
    );

    r.tool(
        "update_mail_rule",
        r#"Update an existing mail rule (partial update)"#,
        object(vec![
            ("id", number()),
            ("name", string().optional()),
            ("account", number().optional().describe(r#"Mail account ID"#)),
            ("enabled", boolean().optional()),
            ("folder", string().optional().describe(r#"Mail folder to scan, e.g. INBOX"#)),
            ("filter_from", string().nullable().optional()),
            ("filter_to", string().nullable().optional()),
            ("filter_subject", string().nullable().optional()),
            ("filter_body", string().nullable().optional()),
            ("filter_attachment_filename_include", string().nullable().optional()),
            ("filter_attachment_filename_exclude", string().nullable().optional()),
            ("maximum_age", number().optional().describe(r#"Only consider mails newer than this many days"#)),
            ("action", number().optional().describe(r#"1=delete, 2=move to folder, 3=mark read, 4=flag, 5=tag (2 and 5 need action_parameter)"#)),
            ("action_parameter", string().nullable().optional()),
            ("assign_title_from", number().optional().describe(r#"1=subject, 2=attachment filename, 3=do not assign"#)),
            ("assign_tags", array(number()).optional()),
            ("assign_correspondent_from", number().optional().describe(r#"1=none, 2=mail address, 3=name, 4=use assign_correspondent"#)),
            ("assign_correspondent", number().nullable().optional()),
            ("assign_document_type", number().nullable().optional()),
            ("assign_owner_from_rule", boolean().optional()),
            ("order", number().optional()),
            ("attachment_type", number().optional().describe(r#"1=attachments only, 2=include inline"#)),
            ("consumption_scope", number().optional().describe(r#"1=attachments only, 2=full mail as .eml, 3=both"#)),
            ("pdf_layout", number().optional().describe(r#"0=system default, 1=text then HTML, 2=HTML then text, 3=HTML only, 4=text only"#)),
            ("owner", number().nullable().optional()),
            ("set_permissions", object(vec![
                ("view", object(vec![
                    ("users", array(number()).optional()),
                    ("groups", array(number()).optional()),
                ]).optional()),
                ("change", object(vec![
                    ("users", array(number()).optional()),
                    ("groups", array(number()).optional()),
                ]).optional()),
            ]).optional().describe(r#"Sharing permissions: { view: { users, groups }, change: { users, groups } }"#)),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.patch(&format!("/api/mail_rules/{}/", a.num_str("id")), &Value::Object(a.rest(&["id"]))).await?)) },
    );

    r.tool(
        "list_processed_mail",
        r#"List mail messages Paperless has already processed (useful for debugging why a mail was skipped)"#,
        object(vec![
            ("rule", number().optional().describe(r#"Filter by mail rule ID"#)),
            ("page", number().optional()),
            ("page_size", number().optional()),
        ]),
        |ctx, a| async move { Ok(ok(ctx.client.get(&format!("/api/processed_mail/{}", build_qs(a.map()))).await?)) },
    );
}
