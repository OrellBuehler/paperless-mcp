import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { parseYaml } from "./yaml.mjs";

describe("parseYaml", () => {
  it("reads nested mappings, sequences and scalar types", () => {
    const doc = parseYaml(`# comment
info:
  title: "Quoted: # not a comment"   # trailing
  version: 6.0.0 (9)
  n: -12
  f: 1.5e3
  on: true
  nothing:
  tilde: ~
  single: 'it''s'
list:
- a
- b: 1
  c: [1, 2, "x, y", {k: v}]
- - nested
nested:
  - name: x
    items:
      - 1
      - 2
empty: []
`);
    assert.deepEqual(doc, {
      info: {
        title: "Quoted: # not a comment",
        version: "6.0.0 (9)",
        n: -12,
        f: 1500,
        on: true,
        nothing: null,
        tilde: null,
        single: "it's",
      },
      list: ["a", { b: 1, c: [1, 2, "x, y", { k: "v" }] }, ["nested"]],
      nested: [{ name: "x", items: [1, 2] }],
      empty: [],
    });
  });

  it("reads block and multi-line scalars", () => {
    const doc = parseYaml(`a: |
  keep
    this
b: >-
  folded
  text

  para
c: plain
  continued
d: "one
  two"
e: end
`);
    assert.deepEqual(doc, {
      a: "keep\n  this\n",
      b: "folded text\npara",
      c: "plain continued",
      d: "one two",
      e: "end",
    });
  });

  it("rejects anchors", () => {
    assert.throws(() => parseYaml("a: &x 1\n"), /anchors/);
  });
});
