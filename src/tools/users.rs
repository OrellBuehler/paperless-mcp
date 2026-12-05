use crate::prelude::*;

pub fn register(r: &mut Registry) {
    r.tool(
        "list_users",
        r#"List all users"#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
            ("ordering", string().optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/users/{}", build_qs(a.map())))
                .await?))
        },
    );

    r.tool(
        "get_user",
        r#"Get a single user by ID. Reveals the permission-string format used by user_permissions."#,
        object(vec![
            ("id", number()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx.client.get(&format!("/api/users/{}/", a.num_str("id"))).await?))
        },
    );

    r.tool(
        "create_user",
        r#"Create a new user (requires Paperless admin privileges)"#,
        object(vec![
            ("username", string()),
            ("password", string().optional()),
            ("email", string().optional()),
            ("first_name", string().optional()),
            ("last_name", string().optional()),
            ("is_active", boolean().optional()),
            ("is_staff", boolean().optional()),
            ("is_superuser", boolean().optional()),
            ("groups", array(number()).optional().describe(r#"Group IDs"#)),
            ("user_permissions", array(string()).optional().describe(r#"Permission codenames like 'documents.view_document'. Call get_user/get_group to see valid strings."#)),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx.client.post("/api/users/", &a.to_value()).await?))
        },
    );

    r.tool(
        "update_user",
        r#"Update an existing user (partial update; requires Paperless admin privileges)"#,
        object(vec![
            ("id", number()),
            ("username", string().optional()),
            ("password", string().optional()),
            ("email", string().optional()),
            ("first_name", string().optional()),
            ("last_name", string().optional()),
            ("is_active", boolean().optional()),
            ("is_staff", boolean().optional()),
            ("is_superuser", boolean().optional()),
            (
                "groups",
                array(number()).optional().describe(r#"Group IDs"#),
            ),
            ("user_permissions", array(string()).optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .patch(
                    &format!("/api/users/{}/", a.num_str("id")),
                    &Value::Object(a.rest(&["id"])),
                )
                .await?))
        },
    );

    r.tool(
        "list_groups",
        r#"List all groups"#,
        object(vec![
            ("page", number().optional()),
            ("page_size", number().optional()),
            ("ordering", string().optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/groups/{}", build_qs(a.map())))
                .await?))
        },
    );

    r.tool(
        "get_group",
        r#"Get a single group by ID. Reveals the permission-string format used by permissions."#,
        object(vec![("id", number())]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .get(&format!("/api/groups/{}/", a.num_str("id")))
                .await?))
        },
    );

    r.tool(
        "create_group",
        r#"Create a new group (requires Paperless admin privileges)"#,
        object(vec![
            ("name", string()),
            (
                "permissions",
                array(string())
                    .optional()
                    .describe(r#"Permission codenames like 'documents.view_document'"#),
            ),
        ]),
        |ctx, a| async move {
            let mut body = a.map().clone();
            body.entry("permissions").or_insert_with(|| json!([]));
            Ok(ok(ctx
                .client
                .post("/api/groups/", &Value::Object(body))
                .await?))
        },
    );

    r.tool(
        "update_group",
        r#"Update an existing group (partial update; requires Paperless admin privileges)"#,
        object(vec![
            ("id", number()),
            ("name", string().optional()),
            ("permissions", array(string()).optional()),
        ]),
        |ctx, a| async move {
            Ok(ok(ctx
                .client
                .patch(
                    &format!("/api/groups/{}/", a.num_str("id")),
                    &Value::Object(a.rest(&["id"])),
                )
                .await?))
        },
    );
}
