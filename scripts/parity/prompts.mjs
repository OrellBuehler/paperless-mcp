import { prompt } from "./cases.mjs";

const NULL_AS_ABSENT =
  "rmcp deserialises an explicit null for an optional field as absent before any handler runs; the TypeScript SDK rejects it with a zod issue list";

export const cases = [
  prompt("triage_inbox", undefined),
  prompt("triage_inbox", {}, { label: "empty arguments" }),
  prompt("triage_inbox", { extra: "x" }, { label: "unknown argument" }),
  prompt("cleanup_tags", undefined),
  prompt("tax_prep", { year: "2025" }),
  prompt("tax_prep", { year: "0999" }, { label: "leading zeros" }),
  prompt("tax_prep", { year: "25" }, { label: "invalid year" }),
  prompt("tax_prep", { year: "2025\n" }, { label: "trailing newline is rejected" }),
  prompt("tax_prep", { year: "２０２５" }, { label: "fullwidth digits are rejected" }),
  prompt("tax_prep", {}, { label: "missing year" }),
  prompt("tax_prep", undefined, { label: "no arguments" }),
  prompt("tax_prep", { year: 2025 }, { label: "number instead of string" }),
  prompt("monthly_review", { month: "2025-03" }),
  prompt("monthly_review", { month: "2025-12" }, { label: "december" }),
  prompt("monthly_review", { month: "2025-01" }, { label: "january" }),
  prompt("monthly_review", { month: "2025-13" }, { label: "invalid month" }),
  prompt("monthly_review", { month: "2025-00" }, { label: "month zero" }),
  prompt("monthly_review", { month: "" }, { label: "empty month" }),
  prompt("monthly_review", {}, { label: "default is the previous month" }),
  prompt("monthly_review", undefined, { label: "no arguments" }),
  prompt("find_document", { description: "the lease for the flat in Zürich" }),
  prompt(
    "find_document",
    { description: '${x} `ticks` {braces} "quotes"' },
    { label: "special characters" },
  ),
  prompt("find_document", {}, { label: "missing description" }),
  prompt("find_document", { description: 5 }, { label: "number description" }),
  prompt("does_not_exist", {}, { label: "unknown prompt" }),
  {
    name: "prompts/list with a numeric cursor",
    method: "prompts/list",
    params: { cursor: 5 },
    known:
      "rmcp ignores a non-string cursor in its typed list params; the TypeScript SDK rejects it with a zod issue list",
  },
  {
    name: "prompts/list pagination cursor ignored",
    method: "prompts/list",
    params: { cursor: "x" },
  },
  {
    name: "prompts/get without name",
    method: "prompts/get",
    params: {},
  },
  {
    name: "prompts/get with null arguments",
    method: "prompts/get",
    params: { name: "tax_prep", arguments: null },
    known: NULL_AS_ABSENT,
  },
  {
    name: "prompts/get with array arguments",
    method: "prompts/get",
    params: { name: "tax_prep", arguments: [] },
  },
  {
    name: "prompts/get with non-string argument",
    method: "prompts/get",
    params: { name: "find_document", arguments: { description: ["a"] } },
  },
];
