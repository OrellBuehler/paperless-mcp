import { J, NOT_FOUND, page, tool } from "./cases.mjs";

const BAD_REQUEST = (json) => ({ status: 400, statusText: "Bad Request", json });
const SERVER_ERROR = { status: 500, statusText: "Internal Server Error", text: "boom" };

const account = {
  id: 3,
  name: "Gmail",
  imap_server: "imap.gmail.com",
  imap_port: 993,
  imap_security: 2,
  username: "me@example.com",
  character_set: "UTF-8",
  is_token: false,
  account_type: 1,
  owner: 1,
};
const createAccount = {
  name: "Gmail",
  imap_server: "imap.gmail.com",
  username: "me@example.com",
  password: "pw",
};
const fullAccount = {
  ...createAccount,
  imap_port: 993,
  imap_security: 2,
  character_set: "UTF-8",
  is_token: true,
  account_type: 3,
  owner: null,
  set_permissions: { view: { users: [1], groups: [] }, change: { users: [2] } },
};
const rule = { id: 7, name: "Invoices", account: 3, enabled: true, folder: "INBOX", action: 3 };
const fullRule = {
  name: "Invoices",
  account: 3,
  enabled: true,
  folder: "INBOX",
  filter_from: "billing@example.com",
  filter_to: null,
  filter_subject: "Invoice",
  filter_body: null,
  filter_attachment_filename_include: "*.pdf",
  filter_attachment_filename_exclude: null,
  maximum_age: 30,
  action: 5,
  action_parameter: "processed",
  assign_title_from: 2,
  assign_tags: [1, 2],
  assign_correspondent_from: 4,
  assign_correspondent: 9,
  assign_document_type: null,
  assign_owner_from_rule: false,
  order: 2,
  attachment_type: 2,
  consumption_scope: 3,
  pdf_layout: 0,
  owner: 1,
  set_permissions: { view: { groups: [3] }, change: { users: [] } },
};

const TOOLS = [
  "list_mail_accounts",
  "get_mail_account",
  "create_mail_account",
  "update_mail_account",
  "test_mail_account",
  "process_mail_account",
  "list_mail_rules",
  "get_mail_rule",
  "create_mail_rule",
  "update_mail_rule",
  "list_processed_mail",
];

const modes = [
  ["default", {}],
  ["read-only", { PAPERLESS_READ_ONLY: "true" }],
  ["toolset mail", { PAPERLESS_TOOLSETS: "mail" }],
  ["toolset mail read-only", { PAPERLESS_TOOLSETS: "mail", PAPERLESS_READ_ONLY: "true" }],
  ["toolset core hides mail", { PAPERLESS_TOOLSETS: "core,sharing" }],
  [
    "disabled mail tools",
    {
      PAPERLESS_TOOLSETS: "mail",
      PAPERLESS_DISABLED_TOOLS: "create_mail_account, update_mail_rule,nope",
    },
  ],
  [
    "read-only with a disabled read tool",
    {
      PAPERLESS_TOOLSETS: "mail",
      PAPERLESS_READ_ONLY: "1",
      PAPERLESS_DISABLED_TOOLS: "list_processed_mail",
    },
  ],
];

export const cases = [
  tool("list_mail_accounts", {}, { "GET /api/mail_accounts/": page([account]) }),
  tool(
    "list_mail_accounts",
    { page: 2, page_size: 5 },
    { "GET /api/mail_accounts/?page=2&page_size=5": page([account]) },
    { label: "pagination" },
  ),
  tool(
    "list_mail_accounts",
    { page_size: 5, page: 2 },
    { "GET /api/mail_accounts/?page=2&page_size=5": page([account]) },
    { label: "argument order is normalized" },
  ),
  tool(
    "list_mail_accounts",
    { page: 0 },
    { "GET /api/mail_accounts/?page=0": page([]) },
    { label: "page zero" },
  ),
  tool(
    "list_mail_accounts",
    { page: 1.5, page_size: -3 },
    { "GET /api/mail_accounts/?page=1.5&page_size=-3": page([]) },
    { label: "odd numbers" },
  ),
  tool("list_mail_accounts", {}, { "GET /api/mail_accounts/": page([]) }, { label: "empty" }),
  tool("list_mail_accounts", {}, { "GET /api/mail_accounts/": J([]) }, { label: "bare array" }),
  tool("list_mail_accounts", {}, { "GET /api/mail_accounts/": SERVER_ERROR }, { label: "500" }),
  tool(
    "list_mail_accounts",
    {},
    { "GET /api/mail_accounts/": { status: 403, statusText: "Forbidden", json: { detail: "x" } } },
    { label: "403" },
  ),
  tool(
    "list_mail_accounts",
    {},
    { "GET /api/mail_accounts/": { destroy: true } },
    { label: "connection reset" },
  ),
  tool(
    "list_mail_accounts",
    {},
    { "GET /api/mail_accounts/": { text: "<html>not json</html>" } },
    { label: "non-JSON body" },
  ),
  tool(
    "list_mail_accounts",
    {},
    { "GET /api/mail_accounts/": { text: "" } },
    { label: "empty body" },
  ),
  tool("list_mail_accounts", {}, { "GET /api/mail_accounts/": { status: 204 } }, { label: "204" }),

  tool("get_mail_account", { id: 3 }, { "GET /api/mail_accounts/3/": J(account) }),
  tool(
    "get_mail_account",
    { id: 99 },
    { "GET /api/mail_accounts/99/": NOT_FOUND },
    { label: "not found" },
  ),
  tool(
    "get_mail_account",
    { id: 1.5 },
    { "GET /api/mail_accounts/1.5/": J(account) },
    { label: "fractional id" },
  ),
  tool(
    "get_mail_account",
    { id: -1 },
    { "GET /api/mail_accounts/-1/": NOT_FOUND },
    { label: "negative id" },
  ),
  tool(
    "get_mail_account",
    { id: 1e21 },
    { "GET /api/mail_accounts/1e+21/": NOT_FOUND },
    { label: "huge id" },
  ),
  tool(
    "get_mail_account",
    { id: 3 },
    { "GET /api/mail_accounts/3/": SERVER_ERROR },
    { label: "500" },
  ),

  tool("create_mail_account", createAccount, {
    "POST /api/mail_accounts/": J({ ...account, id: 4 }, { status: 201 }),
  }),
  tool(
    "create_mail_account",
    fullAccount,
    { "POST /api/mail_accounts/": J({ ...account, id: 4 }, { status: 201 }) },
    { label: "all fields" },
  ),
  tool(
    "create_mail_account",
    {
      set_permissions: { change: { groups: [4] } },
      owner: 5,
      password: "pw",
      username: "u",
      imap_server: "s",
      name: "n",
      imap_port: 143,
    },
    { "POST /api/mail_accounts/": J({ id: 4 }, { status: 201 }) },
    { label: "argument order is normalized" },
  ),
  tool(
    "create_mail_account",
    { ...createAccount, owner: null, set_permissions: {} },
    { "POST /api/mail_accounts/": J({ id: 4 }, { status: 201 }) },
    { label: "null owner and empty permissions" },
  ),
  tool(
    "create_mail_account",
    { ...createAccount, set_permissions: { view: {}, change: {} } },
    { "POST /api/mail_accounts/": J({ id: 4 }, { status: 201 }) },
    { label: "empty permission groups" },
  ),
  tool(
    "create_mail_account",
    { ...createAccount, name: "", password: "" },
    { "POST /api/mail_accounts/": J({ id: 4 }, { status: 201 }) },
    { label: "empty strings" },
  ),
  tool(
    "create_mail_account",
    { ...createAccount, name: 'Pöst \u{1F4E7} "quoted"\n' },
    { "POST /api/mail_accounts/": J({ id: 4 }, { status: 201 }) },
    { label: "unicode and escapes" },
  ),
  tool(
    "create_mail_account",
    createAccount,
    { "POST /api/mail_accounts/": BAD_REQUEST({ imap_port: ["This field is required."] }) },
    { label: "upstream 400" },
  ),
  tool(
    "create_mail_account",
    createAccount,
    { "POST /api/mail_accounts/": SERVER_ERROR },
    { label: "upstream 500" },
  ),
  tool(
    "create_mail_account",
    createAccount,
    { "POST /api/mail_accounts/": { status: 201 } },
    { label: "empty 201" },
  ),
  tool(
    "create_mail_account",
    createAccount,
    { "POST /api/mail_accounts/": { destroy: true } },
    { label: "connection reset" },
  ),
  tool(
    "create_mail_account",
    { ...createAccount, set_permissions: { view: { users: ["x"] } } },
    {},
    { label: "validation: nested permission type" },
  ),
  tool(
    "create_mail_account",
    { ...createAccount, set_permissions: { view: { users: [1] }, other: 1 } },
    { "POST /api/mail_accounts/": J({ id: 4 }) },
    { label: "unknown nested key is stripped" },
  ),
  tool(
    "create_mail_account",
    { ...createAccount, owner: "x" },
    {},
    { label: "validation: owner type" },
  ),

  tool(
    "update_mail_account",
    { id: 3, name: "Renamed" },
    { "PATCH /api/mail_accounts/3/": J({ ...account, name: "Renamed" }) },
  ),
  tool(
    "update_mail_account",
    { id: 3, ...fullAccount },
    { "PATCH /api/mail_accounts/3/": J(account) },
    { label: "all fields" },
  ),
  tool(
    "update_mail_account",
    { id: 3 },
    { "PATCH /api/mail_accounts/3/": J(account) },
    { label: "id only" },
  ),
  tool(
    "update_mail_account",
    { set_permissions: { change: { groups: [4] } }, owner: 5, id: 3, password: "x" },
    { "PATCH /api/mail_accounts/3/": J(account) },
    { label: "argument order is normalized" },
  ),
  tool(
    "update_mail_account",
    { id: 3, owner: null },
    { "PATCH /api/mail_accounts/3/": J(account) },
    { label: "null owner" },
  ),
  tool(
    "update_mail_account",
    { id: 99, name: "x" },
    { "PATCH /api/mail_accounts/99/": NOT_FOUND },
    { label: "not found" },
  ),
  tool(
    "update_mail_account",
    { id: 3, imap_security: 9 },
    {
      "PATCH /api/mail_accounts/3/": BAD_REQUEST({ imap_security: ['"9" is not a valid choice.'] }),
    },
    { label: "upstream 400" },
  ),
  tool(
    "update_mail_account",
    { id: 3, name: "x" },
    { "PATCH /api/mail_accounts/3/": { status: 204 } },
    { label: "204" },
  ),

  tool("test_mail_account", createAccount, {
    "POST /api/mail_accounts/test/": J({ success: true }),
  }),
  tool(
    "test_mail_account",
    fullAccount,
    { "POST /api/mail_accounts/test/": J({ success: true }) },
    { label: "all fields" },
  ),
  tool(
    "test_mail_account",
    { username: "u", name: "n", password: "p", imap_server: "s", imap_security: 3 },
    { "POST /api/mail_accounts/test/": J({ success: true }) },
    { label: "argument order is normalized" },
  ),
  tool(
    "test_mail_account",
    createAccount,
    { "POST /api/mail_accounts/test/": BAD_REQUEST({ detail: "Unable to authenticate." }) },
    { label: "upstream 400" },
  ),
  tool(
    "test_mail_account",
    createAccount,
    { "POST /api/mail_accounts/test/": SERVER_ERROR },
    { label: "upstream 500" },
  ),
  tool(
    "test_mail_account",
    createAccount,
    { "POST /api/mail_accounts/test/": { status: 204 } },
    { label: "204" },
  ),

  tool(
    "process_mail_account",
    { id: 3 },
    { "POST /api/mail_accounts/3/process/": J({ result: "OK" }) },
  ),
  tool(
    "process_mail_account",
    { id: 3 },
    { "POST /api/mail_accounts/3/process/": { status: 204 } },
    { label: "204" },
  ),
  tool(
    "process_mail_account",
    { id: 3 },
    { "POST /api/mail_accounts/3/process/": { text: "OK" } },
    { label: "non-JSON reply" },
  ),
  tool(
    "process_mail_account",
    { id: 99 },
    { "POST /api/mail_accounts/99/process/": NOT_FOUND },
    { label: "not found" },
  ),
  tool(
    "process_mail_account",
    { id: 3 },
    { "POST /api/mail_accounts/3/process/": SERVER_ERROR },
    { label: "500" },
  ),

  tool("list_mail_rules", {}, { "GET /api/mail_rules/": page([rule]) }),
  tool(
    "list_mail_rules",
    { page: 3, page_size: 10 },
    { "GET /api/mail_rules/?page=3&page_size=10": page([rule]) },
    { label: "pagination" },
  ),
  tool(
    "list_mail_rules",
    { page_size: 10 },
    { "GET /api/mail_rules/?page_size=10": page([]) },
    { label: "page size only" },
  ),
  tool("list_mail_rules", {}, { "GET /api/mail_rules/": SERVER_ERROR }, { label: "500" }),
  tool(
    "list_mail_rules",
    {},
    { "GET /api/mail_rules/": { destroy: true } },
    { label: "connection reset" },
  ),

  tool("get_mail_rule", { id: 7 }, { "GET /api/mail_rules/7/": J(rule) }),
  tool(
    "get_mail_rule",
    { id: 99 },
    { "GET /api/mail_rules/99/": NOT_FOUND },
    { label: "not found" },
  ),
  tool("get_mail_rule", { id: 0 }, { "GET /api/mail_rules/0/": NOT_FOUND }, { label: "zero id" }),

  tool(
    "create_mail_rule",
    { name: "Invoices", account: 3 },
    {
      "POST /api/mail_rules/": J(rule, { status: 201 }),
    },
  ),
  tool(
    "create_mail_rule",
    fullRule,
    { "POST /api/mail_rules/": J(rule, { status: 201 }) },
    { label: "all fields" },
  ),
  tool(
    "create_mail_rule",
    {
      set_permissions: { view: { users: [1] } },
      pdf_layout: 4,
      folder: "Archive",
      account: 3,
      name: "n",
      filter_from: null,
      assign_tags: [],
    },
    { "POST /api/mail_rules/": J(rule, { status: 201 }) },
    { label: "argument order is normalized" },
  ),
  tool(
    "create_mail_rule",
    { name: "n", account: 3, enabled: false, assign_owner_from_rule: true },
    { "POST /api/mail_rules/": J(rule, { status: 201 }) },
    { label: "booleans" },
  ),
  tool(
    "create_mail_rule",
    {
      name: "n",
      account: 3,
      filter_from: null,
      filter_to: null,
      filter_subject: null,
      filter_body: null,
      filter_attachment_filename_include: null,
      filter_attachment_filename_exclude: null,
      action_parameter: null,
      assign_correspondent: null,
      assign_document_type: null,
      owner: null,
    },
    { "POST /api/mail_rules/": J(rule, { status: 201 }) },
    { label: "all nullable fields null" },
  ),
  tool(
    "create_mail_rule",
    { name: "n", account: 3, maximum_age: 0.5, order: -1 },
    { "POST /api/mail_rules/": J(rule, { status: 201 }) },
    { label: "odd numbers" },
  ),
  tool(
    "create_mail_rule",
    { name: "n", account: 3, action: 5 },
    { "POST /api/mail_rules/": BAD_REQUEST({ action_parameter: ["A tag must be specified."] }) },
    { label: "upstream 400" },
  ),
  tool(
    "create_mail_rule",
    { name: "n", account: 3 },
    { "POST /api/mail_rules/": SERVER_ERROR },
    { label: "upstream 500" },
  ),
  tool(
    "create_mail_rule",
    { name: "n", account: 3, assign_tags: [1, "x"] },
    {},
    { label: "validation: tag item type" },
  ),

  tool(
    "update_mail_rule",
    { id: 7, name: "Renamed", action: 3 },
    { "PATCH /api/mail_rules/7/": J({ ...rule, name: "Renamed" }) },
  ),
  tool(
    "update_mail_rule",
    { id: 7, ...fullRule },
    { "PATCH /api/mail_rules/7/": J(rule) },
    { label: "all fields" },
  ),
  tool(
    "update_mail_rule",
    { id: 7 },
    { "PATCH /api/mail_rules/7/": J(rule) },
    { label: "id only" },
  ),
  tool(
    "update_mail_rule",
    { action: 3, set_permissions: { change: { users: [1] } }, id: 7, account: 2, name: "x" },
    { "PATCH /api/mail_rules/7/": J(rule) },
    { label: "argument order is normalized" },
  ),
  tool(
    "update_mail_rule",
    { id: 7, assign_correspondent: null, assign_tags: [] },
    { "PATCH /api/mail_rules/7/": J(rule) },
    { label: "null and empty values" },
  ),
  tool(
    "update_mail_rule",
    { id: 99, enabled: false },
    { "PATCH /api/mail_rules/99/": NOT_FOUND },
    { label: "not found" },
  ),
  tool(
    "update_mail_rule",
    { id: 7, action: 9 },
    { "PATCH /api/mail_rules/7/": BAD_REQUEST({ action: ['"9" is not a valid choice.'] }) },
    { label: "upstream 400" },
  ),

  tool(
    "list_processed_mail",
    {},
    {
      "GET /api/processed_mail/": page([
        { id: 1, rule: 7, folder: "INBOX", uid: "42", status: "SUCCESS" },
      ]),
    },
  ),
  tool(
    "list_processed_mail",
    { rule: 7 },
    { "GET /api/processed_mail/?rule=7": page([]) },
    { label: "rule filter" },
  ),
  tool(
    "list_processed_mail",
    { page_size: 20, page: 2, rule: 7 },
    { "GET /api/processed_mail/?rule=7&page=2&page_size=20": page([]) },
    { label: "all filters in normalized order" },
  ),
  tool(
    "list_processed_mail",
    {},
    { "GET /api/processed_mail/": NOT_FOUND },
    { label: "endpoint missing" },
  ),
  tool(
    "list_processed_mail",
    { rule: 7 },
    { "GET /api/processed_mail/?rule=7": SERVER_ERROR },
    { label: "500" },
  ),

  {
    name: "read-only mode rejects write tools",
    env: { PAPERLESS_TOOLSETS: "mail", PAPERLESS_READ_ONLY: "true" },
    steps: [
      { method: "tools/call", params: { name: "create_mail_account", arguments: createAccount } },
      { method: "tools/call", params: { name: "process_mail_account", arguments: { id: 3 } } },
      { method: "tools/call", params: { name: "test_mail_account", arguments: createAccount } },
      { method: "tools/call", params: { name: "get_mail_rule", arguments: { id: 7 } } },
    ],
    routes: { "GET /api/mail_rules/7/": J(rule) },
  },
  {
    name: "disabled tool is rejected, others work",
    env: { PAPERLESS_TOOLSETS: "mail", PAPERLESS_DISABLED_TOOLS: "get_mail_account" },
    steps: [
      { method: "tools/call", params: { name: "get_mail_account", arguments: { id: 3 } } },
      { method: "tools/call", params: { name: "get_mail_rule", arguments: { id: 7 } } },
    ],
    routes: { "GET /api/mail_rules/7/": J(rule) },
  },
  {
    name: "mail tools work with a toolset of their own",
    env: { PAPERLESS_TOOLSETS: "mail" },
    steps: [
      { tool: "list_mail_accounts", args: {} },
      { tool: "get_mail_rule", args: { id: 7 } },
    ],
    routes: { "GET /api/mail_accounts/": page([account]), "GET /api/mail_rules/7/": J(rule) },
  },
];

export async function suite(h, module) {
  const own = new Set(TOOLS);
  for (const [name, env] of modes) {
    for (const transport of h.transports) {
      const label = `tools/list: ${name} [${transport}]`;
      if (h.only && !label.includes(h.only)) continue;
      let pair;
      try {
        pair = await h.getPair(env, transport);
      } catch (e) {
        h.record(module, label, "fail", `could not start: ${e.message}`);
        continue;
      }
      const lists = {};
      for (const impl of ["node", "rust"]) {
        const res = await pair[impl].rpc.request("tools/list", {});
        lists[impl] = (res.result?.tools ?? [])
          .filter((t) => own.has(t.name))
          .map(h.stripExecution);
      }
      if (h.same(lists.node, lists.rust)) h.record(module, label, "pass");
      else h.record(module, label, "fail", h.diff(lists.node, lists.rust));
    }
  }
}
