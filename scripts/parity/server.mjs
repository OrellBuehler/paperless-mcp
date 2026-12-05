import { listAll, sortKeysDeep, startPair, stopPair, stripExecution } from "./lib.mjs";

const EXECUTION_NOTE =
  "tools/list: Node's SDK adds execution:{taskSupport:'forbidden'} to every tool; rmcp's Tool type has no such field";

const MODES = [
  { name: "default", env: {} },
  { name: "embeddings", env: { EMBEDDINGS_ENABLED: "true" } },
  { name: "read-only", env: { PAPERLESS_READ_ONLY: "true" } },
  {
    name: "read-only + embeddings",
    env: { PAPERLESS_READ_ONLY: "true", EMBEDDINGS_ENABLED: "true" },
  },
  {
    name: "toolsets core,search + embeddings",
    env: { PAPERLESS_TOOLSETS: "core,search", EMBEDDINGS_ENABLED: "true" },
  },
  { name: "toolsets helpers", env: { PAPERLESS_TOOLSETS: "helpers" } },
  {
    name: "toolsets helpers,core (order is fixed)",
    env: { PAPERLESS_TOOLSETS: " helpers , core " },
  },
  { name: "toolsets search without embeddings", env: { PAPERLESS_TOOLSETS: "core,search" } },
  { name: "disabled tools", env: { PAPERLESS_DISABLED_TOOLS: "delete_document, get_status,nope" } },
  {
    name: "read-only + disabled",
    env: { PAPERLESS_READ_ONLY: "1", PAPERLESS_DISABLED_TOOLS: "list_tags" },
  },
  { name: "api version none", env: { PAPERLESS_API_VERSION: "none" } },
  {
    name: "non-admin user",
    env: { EMBEDDINGS_ENABLED: "true" },
    token: "user-token",
    transports: ["http"],
  },
  {
    name: "non-admin user read-only",
    env: { PAPERLESS_READ_ONLY: "true" },
    token: "user-token",
    transports: ["http"],
  },
];

export async function suite(h, module) {
  for (const mode of MODES) {
    for (const transport of h.transports) {
      if (mode.transports && !mode.transports.includes(transport)) continue;
      const label = `${mode.name} [${transport}]`;
      let pair;
      try {
        pair = await h.getPair(mode.env, transport, mode.token);
      } catch (e) {
        h.record(module, label, "fail", `could not start: ${e.message}`);
        continue;
      }
      const lists = { node: await listAll(pair.node.rpc), rust: await listAll(pair.rust.rpc) };
      const problems = [];
      const nodeInit = pair.node.init.result;
      const rustInit = pair.rust.init.result;
      if (!h.same(sortKeysDeep(h.normalize(nodeInit)), sortKeysDeep(h.normalize(rustInit))))
        problems.push(`initialize differs\n${h.diff(nodeInit, rustInit)}`);

      const nodeTools = lists.node["tools/list"].tools;
      const rustTools = lists.rust["tools/list"].tools;
      if (!nodeTools || !rustTools) {
        h.record(
          module,
          label,
          "fail",
          `tools/list failed\n${h.diff(lists.node["tools/list"], lists.rust["tools/list"])}`,
        );
        continue;
      }
      const rustNames = new Set(rustTools.map((t) => t.name));
      const nodeNames = new Set(nodeTools.map((t) => t.name));
      const extra = rustTools.filter((t) => !nodeNames.has(t.name)).map((t) => t.name);
      if (extra.length) problems.push(`rust registers tools node does not: ${extra.join(", ")}`);
      const common = nodeTools.filter((t) => rustNames.has(t.name));
      const nodeCommon = common.map(stripExecution);
      const rustCommon = rustTools.filter((t) => nodeNames.has(t.name)).map(stripExecution);
      if (!h.same(nodeCommon, rustCommon))
        problems.push(`tools/list differs\n${h.diff(nodeCommon, rustCommon)}`);
      for (const method of ["prompts/list", "resources/list", "resources/templates/list"]) {
        const a = h.normalize(lists.node[method]);
        const b = h.normalize(lists.rust[method]);
        const sort = (x) =>
          JSON.parse(
            JSON.stringify(x, (k, v) =>
              v && typeof v === "object" && !Array.isArray(v)
                ? Object.fromEntries(Object.entries(v).sort())
                : v,
            ),
          );
        if (!h.same(sort(a), sort(b)))
          problems.push(`${method} differs\n${h.diff(sort(a), sort(b))}`);
      }
      const absent = nodeTools.filter((t) => !rustNames.has(t.name)).map((t) => t.name);
      if (problems.length) h.record(module, label, "fail", problems.join("\n"));
      else h.record(module, label, "pass");
      if (absent.length)
        h.record(
          module,
          `${label}: ${absent.length} of ${nodeTools.length} tools not ported`,
          "missing",
          absent.join(", "),
        );
    }
  }

  h.record(module, "tools/list execution field", "known", EXECUTION_NOTE);

  for (const [label, version] of [
    ["protocol 2025-03-26", "2025-03-26"],
    ["protocol 2024-11-05", "2024-11-05"],
    ["protocol 2025-11-25", "2025-11-25"],
    ["protocol unknown", "1999-01-01"],
  ]) {
    const pair = await startPair({ PAPERLESS_URL: h.mock.url }, "stdio", "admin", version);
    const a = sortKeysDeep(h.normalize(pair.node.init.result));
    const b = sortKeysDeep(h.normalize(pair.rust.init.result));
    if (h.same(a, b)) h.record(module, `initialize ${label}`, "pass");
    else h.record(module, `initialize ${label}`, "fail", h.diff(a, b));
    await stopPair(pair);
  }

  const pair = await h.getPair({}, "stdio");
  const probes = [
    ["ping", { method: "ping" }],
    ["unknown method", { method: "nope/nothing", params: {} }],
    ["tools/call unknown tool", { tool: "nope", args: {} }],

    ["logging/setLevel", { method: "logging/setLevel", params: { level: "debug" } }],
    [
      "completion/complete",
      {
        method: "completion/complete",
        params: {
          ref: { type: "ref/prompt", name: "tax_prep" },
          argument: { name: "year", value: "20" },
        },
      },
    ],
    ["resources/subscribe", { method: "resources/subscribe", params: { uri: "paperless://tags" } }],
    ["tools/call without name", { method: "tools/call", params: {} }],
    ["tools/call numeric name", { method: "tools/call", params: { name: 5 } }],
    ["tools/call without params", { method: "tools/call" }],
    [
      "tools/call numeric arguments",
      { method: "tools/call", params: { name: "get_status", arguments: 5 } },
    ],
    [
      "tools/call array arguments",
      { method: "tools/call", params: { name: "get_status", arguments: [] } },
    ],
    ["prompts/get without params", { method: "prompts/get" }],
    ["resources/subscribe without uri", { method: "resources/subscribe", params: {} }],
    ["resources/unsubscribe numeric uri", { method: "resources/unsubscribe", params: { uri: 1 } }],
  ];
  for (const [label, step] of probes) {
    const a = h.normalize(await h.perform(pair.node.rpc, step));
    const b = h.normalize(await h.perform(pair.rust.rpc, step));
    const normalize = (x) => JSON.parse(JSON.stringify(x));
    if (h.same(normalize(a), normalize(b))) h.record(module, `protocol: ${label}`, "pass");
    else h.record(module, `protocol: ${label}`, "fail", h.diff(a, b));
  }
}
