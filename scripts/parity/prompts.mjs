import { prompt } from "./cases.mjs";

const SDK_REQUEST_VALIDATION =
  "malformed request params: the TypeScript SDK validates them with its zod request schemas and answers -32603 with the raw issue list, rmcp deserialises typed params and answers -32601/-32602 with other text";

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
  prompt(
    "tax_prep",
    { year: 2025 },
    { label: "number instead of string", known: SDK_REQUEST_VALIDATION },
  ),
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
  prompt(
    "find_document",
    { description: 5 },
    { label: "number description", known: SDK_REQUEST_VALIDATION },
  ),
  prompt("does_not_exist", {}, { label: "unknown prompt" }),
  {
    name: "prompts/list pagination cursor ignored",
    method: "prompts/list",
    params: { cursor: "x" },
  },
  {
    name: "prompts/get without name",
    method: "prompts/get",
    params: {},
    known: SDK_REQUEST_VALIDATION,
  },
  {
    name: "prompts/get with null arguments",
    method: "prompts/get",
    params: { name: "tax_prep", arguments: null },
    known: SDK_REQUEST_VALIDATION,
  },
  {
    name: "prompts/get with array arguments",
    method: "prompts/get",
    params: { name: "tax_prep", arguments: [] },
    known: SDK_REQUEST_VALIDATION,
  },
  {
    name: "prompts/get with non-string argument",
    method: "prompts/get",
    params: { name: "find_document", arguments: { description: ["a"] } },
    known: SDK_REQUEST_VALIDATION,
  },
];
