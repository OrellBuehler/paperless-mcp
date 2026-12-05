import { J, NOT_FOUND, page, tool } from "./cases.mjs";

const FORBIDDEN = { status: 403, statusText: "Forbidden", json: { detail: "no permission" } };
const user = { id: 2, username: "andri", groups: [1], user_permissions: [] };
const group = { id: 3, name: "household", permissions: [] };
const bad = (json) => ({ status: 400, statusText: "Bad Request", json });

export const cases = [
  tool("list_users", {}, { "GET /api/users/": page([user]) }),
  tool("list_users", {}, { "GET /api/users/": page([]) }, { label: "empty" }),
  tool(
    "list_users",
    { page: 2, page_size: 5, ordering: "-username" },
    { "GET /api/users/?page=2&page_size=5&ordering=-username": page([user]) },
    { label: "filters" },
  ),
  tool(
    "list_users",
    { ordering: "a b&c=d/é" },
    { "GET /api/users/?ordering=a+b%26c%3Dd%2F%C3%A9": page([]) },
    { label: "escaped ordering" },
  ),
  tool(
    "list_users",
    { ordering: "x", page: 1 },
    { "GET /api/users/?page=1&ordering=x": page([]) },
    { label: "argument order is normalized" },
  ),
  tool("list_users", {}, { "GET /api/users/": FORBIDDEN }, { label: "forbidden" }),
  tool("list_users", {}, { "GET /api/users/": { destroy: true } }, { label: "connection reset" }),
  tool(
    "list_users",
    {},
    { "GET /api/users/": { status: 500, statusText: "Internal Server Error", text: "boom" } },
    { label: "server error" },
  ),

  tool("get_user", { id: 2 }, { "GET /api/users/2/": J(user) }),
  tool("get_user", { id: 99 }, { "GET /api/users/99/": NOT_FOUND }, { label: "not found" }),
  tool("get_user", { id: 2.5 }, { "GET /api/users/2.5/": J(user) }, { label: "fractional id" }),
  tool("get_user", { id: -1 }, { "GET /api/users/-1/": NOT_FOUND }, { label: "negative id" }),
  tool("get_user", { id: 1e21 }, { "GET /api/users/1e+21/": NOT_FOUND }, { label: "huge id" }),

  tool(
    "create_user",
    { username: "andri", password: "pw", groups: [1] },
    { "POST /api/users/": J(user, { status: 201 }) },
  ),
  tool(
    "create_user",
    { username: "x" },
    { "POST /api/users/": J(user, { status: 201 }) },
    { label: "username only" },
  ),
  tool(
    "create_user",
    {
      user_permissions: ["documents.view_document"],
      groups: [1, 2],
      is_superuser: false,
      is_staff: true,
      is_active: true,
      last_name: "B",
      first_name: "A",
      email: "a@example.com",
      password: "pw",
      username: "full",
    },
    { "POST /api/users/": J(user, { status: 201 }) },
    { label: "every field, argument order is normalized" },
  ),
  tool("create_user", { username: "x" }, { "POST /api/users/": FORBIDDEN }, { label: "forbidden" }),
  tool(
    "create_user",
    { username: "x" },
    { "POST /api/users/": bad({ username: ["A user with that username already exists."] }) },
    { label: "upstream 400" },
  ),
  tool(
    "create_user",
    { username: "x" },
    { "POST /api/users/": { status: 201, text: "created" } },
    { label: "non-json reply" },
  ),

  tool("update_user", { id: 2, is_superuser: true }, { "PATCH /api/users/2/": J(user) }),
  tool(
    "update_user",
    {
      user_permissions: ["a.b"],
      groups: [],
      is_superuser: false,
      is_staff: false,
      is_active: false,
      last_name: "B",
      first_name: "A",
      email: "e@x.y",
      password: "pw",
      username: "n",
      id: 2,
    },
    { "PATCH /api/users/2/": J(user) },
    { label: "every field" },
  ),
  tool("update_user", { id: 2 }, { "PATCH /api/users/2/": J(user) }, { label: "only id" }),
  tool(
    "update_user",
    { id: 9, email: "a@b.c" },
    { "PATCH /api/users/9/": NOT_FOUND },
    { label: "not found" },
  ),
  tool(
    "update_user",
    { id: 2, username: "" },
    { "PATCH /api/users/2/": bad({ username: ["This field may not be blank."] }) },
    { label: "upstream 400" },
  ),

  tool("list_groups", {}, { "GET /api/groups/": page([group]) }),
  tool(
    "list_groups",
    { page: 1, page_size: 10, ordering: "name" },
    { "GET /api/groups/?page=1&page_size=10&ordering=name": page([group]) },
    { label: "filters" },
  ),
  tool("list_groups", {}, { "GET /api/groups/": FORBIDDEN }, { label: "forbidden" }),

  tool("get_group", { id: 3 }, { "GET /api/groups/3/": J(group) }),
  tool("get_group", { id: 99 }, { "GET /api/groups/99/": NOT_FOUND }, { label: "not found" }),

  tool(
    "create_group",
    { name: "household", permissions: ["documents.view_document"] },
    { "POST /api/groups/": J(group, { status: 201 }) },
  ),
  tool(
    "create_group",
    { name: "household" },
    { "POST /api/groups/": J(group, { status: 201 }) },
    { label: "default permissions" },
  ),
  tool(
    "create_group",
    { name: "household", permissions: [] },
    { "POST /api/groups/": J(group, { status: 201 }) },
    { label: "empty permissions" },
  ),
  tool(
    "create_group",
    { permissions: ["a.b"], name: "g" },
    { "POST /api/groups/": J(group, { status: 201 }) },
    { label: "argument order is normalized" },
  ),
  tool("create_group", { name: "g" }, { "POST /api/groups/": FORBIDDEN }, { label: "forbidden" }),
  tool(
    "create_group",
    { name: "g" },
    { "POST /api/groups/": bad({ name: ["group with this name already exists."] }) },
    { label: "upstream 400" },
  ),

  tool("update_group", { id: 3, name: "family" }, { "PATCH /api/groups/3/": J(group) }),
  tool(
    "update_group",
    { id: 3, name: "family", permissions: ["a.b", "c.d"] },
    { "PATCH /api/groups/3/": J(group) },
    { label: "name and permissions" },
  ),
  tool(
    "update_group",
    { id: 3, permissions: [] },
    { "PATCH /api/groups/3/": J(group) },
    { label: "clear permissions" },
  ),
  tool("update_group", { id: 3 }, { "PATCH /api/groups/3/": J(group) }, { label: "only id" }),
  tool(
    "update_group",
    { id: 9, name: "x" },
    { "PATCH /api/groups/9/": NOT_FOUND },
    { label: "not found" },
  ),

  tool(
    "list_users",
    {},
    { "GET /api/users/": page([user]) },
    { label: "toolset users only", env: { PAPERLESS_TOOLSETS: "users" } },
  ),
  tool(
    "get_group",
    { id: 3 },
    { "GET /api/groups/3/": J(group) },
    { label: "read-only mode", env: { PAPERLESS_READ_ONLY: "true" } },
  ),
  tool(
    "get_user",
    { id: 2 },
    { "GET /api/users/2/": J(user) },
    {
      label: "read-only with other tool disabled",
      env: { PAPERLESS_READ_ONLY: "true", PAPERLESS_DISABLED_TOOLS: "list_users" },
    },
  ),
  tool(
    "create_group",
    { name: "g" },
    { "POST /api/groups/": J(group, { status: 201 }) },
    { label: "other tool disabled", env: { PAPERLESS_DISABLED_TOOLS: "create_user" } },
  ),
  tool(
    "list_groups",
    {},
    { "GET /api/groups/": page([group]) },
    { label: "user token over http", token: "user-token", transports: ["http"] },
  ),
];
