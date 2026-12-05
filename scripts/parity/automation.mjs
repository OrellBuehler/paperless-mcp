import { J, NOT_FOUND, page, tool } from "./cases.mjs";
import { sortKeysDeep } from "./lib.mjs";

const MIN_ITEMS_ORDER =
  "src/schema.rs emits minItems after type/items for array().min(), zod emits it first (documents of run_workflow); shared schema code";

const triggers = [
  { type: 1, sources: [1, 2], filter_filename: "*.pdf", filter_has_tags: [3] },
  { type: 4, schedule_date_field: "added", schedule_offset_days: -2, schedule_is_recurring: true },
  { type: 5, match: "", b: 1, 2: "two", a: { z: 1, 1: 1 }, big: 12345678901234567890, f: 1.5e-7 },
];
const actions = [
  { type: 1, assign_tags: [5], assign_title: "{{ correspondent }}", assign_owner: 2 },
  { type: 8, ai_suggestion_fields: ["title", "tags"], ai_overwrite_existing: true },
  { type: 3, email: { subject: "s", to: "a@example.org", include_document: true } },
];
const workflow = { id: 4, name: "Tag PDFs", order: 1, enabled: true, triggers, actions };
const bulk = "POST /api/documents/bulk_edit/";

export const cases = [
  tool("list_workflows", {}, { "GET /api/workflows/": page([workflow]) }),
  tool(
    "list_workflows",
    { page: 2, page_size: 5, trigger_type: 5, enabled: false },
    { "GET /api/workflows/?page=2&page_size=5&trigger_type=5&enabled=false": page([]) },
    { label: "all filters" },
  ),
  tool(
    "list_workflows",
    { enabled: true },
    { "GET /api/workflows/?enabled=true": page([workflow]) },
    { label: "enabled only" },
  ),
  tool(
    "list_workflows",
    { trigger_type: 0, page: 0 },
    { "GET /api/workflows/?page=0&trigger_type=0": page([]) },
    { label: "zero values are sent" },
  ),
  tool(
    "list_workflows",
    { page_size: 2.5 },
    { "GET /api/workflows/?page_size=2.5": page([]) },
    { label: "fractional page size" },
  ),
  tool("list_workflows", {}, { "GET /api/workflows/": J([]) }, { label: "array reply" }),
  tool(
    "list_workflows",
    {},
    { "GET /api/workflows/": { status: 403, statusText: "Forbidden", json: { detail: "no" } } },
    { label: "forbidden" },
  ),
  tool(
    "list_workflows",
    {},
    { "GET /api/workflows/": { destroy: true } },
    { label: "connection reset" },
  ),
  tool("get_workflow", { id: 4 }, { "GET /api/workflows/4/": J(workflow) }),
  tool("get_workflow", { id: 99 }, { "GET /api/workflows/99/": NOT_FOUND }, { label: "not found" }),
  tool(
    "get_workflow",
    { id: 4 },
    { "GET /api/workflows/4/": { status: 200, text: "not json" } },
    { label: "non-json reply" },
  ),
  tool(
    "create_workflow",
    { name: "Tag PDFs", order: 1, enabled: true, triggers, actions },
    { "POST /api/workflows/": J(workflow, { status: 201 }) },
  ),
  tool(
    "create_workflow",
    { name: "Minimal" },
    { "POST /api/workflows/": J({ id: 5 }, { status: 201 }) },
    { label: "name only" },
  ),
  tool(
    "create_workflow",
    { actions, enabled: false, name: "Reordered", triggers, order: 0 },
    { "POST /api/workflows/": J({ id: 5 }) },
    { label: "argument order is normalized" },
  ),
  tool(
    "create_workflow",
    { name: "Manual AI", triggers: [{ type: 5, filter_has_tags: [3] }], actions: [] },
    { "POST /api/workflows/": J({ id: 2 }) },
    { label: "empty actions" },
  ),
  tool(
    "create_workflow",
    { name: "Odd", triggers: [{}], actions: [{ nested: { list: [1, "a", null, true, {}] } }] },
    { "POST /api/workflows/": J({ id: 2 }) },
    { label: "odd objects" },
  ),
  tool(
    "create_workflow",
    { name: "x", triggers: [{ type: 1 }] },
    {
      "POST /api/workflows/": {
        status: 400,
        statusText: "Bad Request",
        json: { triggers: [{ sources: ["This field is required."] }] },
      },
    },
    { label: "upstream 400" },
  ),
  tool(
    "create_workflow",
    { name: "x" },
    { "POST /api/workflows/": { status: 400, statusText: "Bad Request", text: "invalid trigger" } },
    { label: "upstream 400 text" },
  ),
  tool(
    "update_workflow",
    { id: 4, name: "Renamed", order: 3, enabled: false, triggers, actions },
    { "PATCH /api/workflows/4/": J(workflow) },
  ),
  tool(
    "update_workflow",
    { id: 4, enabled: false },
    { "PATCH /api/workflows/4/": J({ id: 4, enabled: false }) },
    { label: "enabled only" },
  ),
  tool(
    "update_workflow",
    { id: 4 },
    { "PATCH /api/workflows/4/": J(workflow) },
    { label: "id only" },
  ),
  tool(
    "update_workflow",
    { actions, triggers, enabled: true, id: 4, name: "n" },
    { "PATCH /api/workflows/4/": J(workflow) },
    { label: "argument order is normalized" },
  ),
  tool(
    "update_workflow",
    { id: 4, triggers: [], actions: [] },
    { "PATCH /api/workflows/4/": J(workflow) },
    { label: "clear triggers and actions" },
  ),
  tool(
    "update_workflow",
    { id: 99, name: "x" },
    { "PATCH /api/workflows/99/": NOT_FOUND },
    { label: "not found" },
  ),
  tool(
    "update_workflow",
    { id: 4, name: "x" },
    {
      "PATCH /api/workflows/4/": { status: 500, statusText: "Internal Server Error", text: "boom" },
    },
    { label: "server error" },
  ),
  tool(
    "run_workflow",
    { documents: [1, 2], workflow: 7 },
    { [bulk]: J({ result: "OK", task_id: "abc" }) },
  ),
  tool(
    "run_workflow",
    { documents: [4], workflow: 7, filter_documents: false },
    { [bulk]: J({ result: "OK", task_id: "abc" }) },
    { label: "filter_documents false" },
  ),
  tool(
    "run_workflow",
    { workflow: 7, filter_documents: true, documents: [4] },
    { [bulk]: J({ result: "OK", task_id: "abc" }) },
    { label: "filter_documents true, argument order" },
  ),
  tool(
    "run_workflow",
    { documents: [1], workflow: 9 },
    {
      [bulk]: {
        status: 400,
        statusText: "Bad Request",
        text: '{"parameters":["Workflow does not have a manual trigger"]}',
      },
    },
    { label: "no manual trigger" },
  ),
  tool(
    "run_workflow",
    { documents: [1], workflow: 9 },
    { [bulk]: { status: 404, statusText: "Not Found", json: { detail: "Not found." } } },
    { label: "older server" },
  ),
  tool(
    "run_workflow",
    { documents: [1.5, 2], workflow: 0 },
    { [bulk]: J({ result: "OK" }) },
    { label: "odd numbers" },
  ),
  tool("run_workflow", { documents: [], workflow: 7 }, {}, { label: "validation: no documents" }),
  {
    name: "run_workflow hidden in read-only mode",
    method: "tools/call",
    params: { name: "run_workflow", arguments: { documents: [1], workflow: 2 } },
    env: { PAPERLESS_READ_ONLY: "true" },
  },
  {
    name: "list_workflows disabled",
    method: "tools/call",
    params: { name: "list_workflows", arguments: {} },
    env: { PAPERLESS_DISABLED_TOOLS: "list_workflows,get_workflow" },
  },
];

const MODES = [
  ["automation toolset only", { PAPERLESS_TOOLSETS: "automation" }],
  [
    "automation toolset read-only",
    { PAPERLESS_TOOLSETS: "automation", PAPERLESS_READ_ONLY: "true" },
  ],
  [
    "automation tools disabled",
    { PAPERLESS_TOOLSETS: "automation", PAPERLESS_DISABLED_TOOLS: "run_workflow,get_workflow" },
  ],
  ["all but automation", { PAPERLESS_TOOLSETS: "core,workflow" }],
  ["default", {}],
];

const OWNED = [
  "list_workflows",
  "get_workflow",
  "create_workflow",
  "update_workflow",
  "run_workflow",
];

export async function suite(h, module) {
  for (const [label, env] of MODES) {
    for (const transport of h.transports) {
      const pair = await h.getPair(env, transport);
      const lists = {};
      for (const impl of ["node", "rust"]) {
        const res = await h.perform(pair[impl].rpc, { method: "tools/list", params: {} });
        lists[impl] = res.result?.tools
          ?.filter((t) => OWNED.includes(t.name))
          .map(h.stripExecution);
      }
      const tag = `${label} [${transport}]`;
      if (!lists.node || !lists.rust) h.record(module, tag, "fail", "tools/list failed");
      else if (h.same(lists.node, lists.rust)) h.record(module, tag, "pass");
      else if (h.same(sortKeysDeep(lists.node), sortKeysDeep(lists.rust)))
        h.record(module, tag, "known", MIN_ITEMS_ORDER);
      else h.record(module, tag, "fail", h.diff(lists.node, lists.rust));
    }
  }
}
