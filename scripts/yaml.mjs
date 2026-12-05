const FLOAT = /^[-+]?(\.[0-9]+|[0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?$/;

function fail(message, line) {
  throw new Error(`yaml: ${message}${line === undefined ? "" : ` (line ${line + 1})`}`);
}

function plain(text) {
  if (text === "" || text === "~" || /^(null|Null|NULL)$/.test(text)) return null;
  if (/^(true|True|TRUE)$/.test(text)) return true;
  if (/^(false|False|FALSE)$/.test(text)) return false;
  if (/^[-+]?[0-9]+$/.test(text)) return Number(text);
  if (/^0o[0-7]+$/.test(text)) return parseInt(text.slice(2), 8);
  if (/^0x[0-9a-fA-F]+$/.test(text)) return parseInt(text.slice(2), 16);
  if (FLOAT.test(text)) return Number(text);
  if (/^[-+]?\.(inf|Inf|INF)$/.test(text)) return text[0] === "-" ? -Infinity : Infinity;
  if (/^\.(nan|NaN|NAN)$/.test(text)) return NaN;
  return text;
}

const ESCAPES = {
  0: "\0",
  a: "\x07",
  b: "\b",
  t: "\t",
  n: "\n",
  v: "\v",
  f: "\f",
  r: "\r",
  e: "\x1b",
  " ": " ",
  '"': '"',
  "/": "/",
  "\\": "\\",
  N: "\x85",
  _: "\xa0",
  L: " ",
  P: " ",
};

function unescape(body, line) {
  return body.replace(/\\(x[0-9a-fA-F]{2}|u[0-9a-fA-F]{4}|U[0-9a-fA-F]{8}|.)/g, (_, c) => {
    if (c.length > 1) return String.fromCodePoint(parseInt(c.slice(1), 16));
    if (!(c in ESCAPES)) fail(`unsupported escape \\${c}`, line);
    return ESCAPES[c];
  });
}

function quotedEnd(text, quote) {
  for (let i = 1; i < text.length; i++) {
    if (quote === '"' && text[i] === "\\") i++;
    else if (text[i] === quote) {
      if (quote === "'" && text[i + 1] === "'") i++;
      else return i;
    }
  }
  return -1;
}

function stripComment(text) {
  let quote = "";
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (quote) {
      if (quote === '"' && c === "\\") i++;
      else if (c === quote) quote = "";
    } else if ((c === '"' || c === "'") && (i === 0 || /[\s[{,:]/.test(text[i - 1]))) quote = c;
    else if (c === "#" && (i === 0 || /\s/.test(text[i - 1]))) return text.slice(0, i).trimEnd();
  }
  return text.trimEnd();
}

function fold(parts) {
  let out = "";
  let blank = 0;
  for (const part of parts) {
    if (part === "") {
      blank++;
      continue;
    }
    out += out === "" ? "" : blank ? "\n".repeat(blank) : " ";
    out += part;
    blank = 0;
  }
  return out;
}

function flow(text, line) {
  let i = 0;
  const skip = () => {
    while (i < text.length && /\s/.test(text[i])) i++;
  };
  const scalar = (stops) => {
    skip();
    if (text[i] === '"' || text[i] === "'") {
      const quote = text[i];
      const end = quotedEnd(text.slice(i), quote);
      if (end < 0) fail("unterminated string", line);
      const body = text.slice(i + 1, i + end);
      i += end + 1;
      return quote === '"' ? unescape(body, line) : body.replace(/''/g, "'");
    }
    const start = i;
    while (i < text.length && !stops.includes(text[i])) i++;
    return plain(text.slice(start, i).trim());
  };
  const value = () => {
    skip();
    if (text[i] === "[") {
      i++;
      const out = [];
      skip();
      while (text[i] !== "]") {
        out.push(value());
        skip();
        if (text[i] === ",") i++;
        else if (text[i] !== "]") fail("bad flow sequence", line);
        skip();
      }
      i++;
      return out;
    }
    if (text[i] === "{") {
      i++;
      const out = {};
      skip();
      while (text[i] !== "}") {
        const key = scalar([":", ",", "}"]);
        skip();
        if (text[i] !== ":") fail("bad flow mapping", line);
        i++;
        out[key] = value();
        skip();
        if (text[i] === ",") i++;
        else if (text[i] !== "}") fail("bad flow mapping", line);
        skip();
      }
      i++;
      return out;
    }
    return scalar([",", "]", "}"]);
  };
  const result = value();
  skip();
  if (i < text.length) fail("trailing text after flow collection", line);
  return result;
}

export function parseYaml(source) {
  const lines = source.replace(/\r\n?/g, "\n").split("\n");
  let pos = 0;

  const indentOf = (l) => l.length - l.trimStart().length;
  const blank = (l) => l.trim() === "" || l.trimStart().startsWith("#");
  const skipBlank = () => {
    while (pos < lines.length && blank(lines[pos])) pos++;
  };

  const blockScalar = (header, parent, line) => {
    const style = header[0];
    const chomp = header.includes("-") ? "strip" : header.includes("+") ? "keep" : "clip";
    const explicit = /[1-9]/.exec(header);
    const body = [];
    let indent = explicit ? parent + Number(explicit[0]) : -1;
    while (pos < lines.length) {
      const l = lines[pos];
      if (l.trim() === "") {
        body.push("");
        pos++;
        continue;
      }
      const n = indentOf(l);
      if (n <= parent) break;
      if (indent < 0) indent = n;
      if (n < indent) break;
      body.push(l.slice(indent));
      pos++;
    }
    let trailing = 0;
    while (body.length && body[body.length - 1] === "") {
      body.pop();
      trailing++;
    }
    let text;
    if (style === "|") text = body.join("\n");
    else {
      text = "";
      for (let k = 0; k < body.length; k++) {
        const cur = body[k];
        if (k === 0) text = cur;
        else if (cur === "") text += "\n";
        else if (body[k - 1] === "" || cur.startsWith(" ") || body[k - 1].startsWith(" "))
          text += (body[k - 1] === "" ? "" : "\n") + cur;
        else text += " " + cur;
      }
    }
    if (body.length === 0) return chomp === "keep" ? "\n".repeat(trailing) : "";
    if (chomp === "strip") return text;
    if (chomp === "keep") return text + "\n" + "\n".repeat(trailing);
    return text + "\n";
  };

  const scalarValue = (rest, parent, line) => {
    const first = rest[0];
    if (first === "|" || first === ">") {
      if (!/^[|>][-+1-9]*$/.test(rest)) fail("bad block scalar header", line);
      return blockScalar(rest, parent, line);
    }
    if (first === "[" || first === "{") {
      let text = rest;
      let depth = 0;
      const count = (t) => {
        let q = "";
        for (let i = 0; i < t.length; i++) {
          const c = t[i];
          if (q) {
            if (q === '"' && c === "\\") i++;
            else if (c === q) q = "";
          } else if (c === '"' || c === "'") q = c;
          else if (c === "[" || c === "{") depth++;
          else if (c === "]" || c === "}") depth--;
        }
      };
      count(text);
      while (depth > 0 && pos < lines.length) {
        const next = stripComment(lines[pos++]).trim();
        text += " " + next;
        count(next);
      }
      return flow(text, line);
    }
    if (first === '"' || first === "'") {
      let text = rest;
      let end = quotedEnd(text, first);
      const parts = [];
      while (end < 0) {
        if (pos >= lines.length) fail("unterminated string", line);
        parts.push(text);
        text = lines[pos++].trim();
        end = quotedEnd(text, first);
        if (end >= 0) {
          parts.push(text);
          text = parts.join("\u0000");
          end = text.length;
          break;
        }
      }
      if (parts.length) {
        const joined = fold(
          parts
            .join("\u0000")
            .split("\u0000")
            .map((p) => p.trim()),
        );
        const close = quotedEnd(joined, first);
        if (close < 0) fail("unterminated string", line);
        const body = joined.slice(1, close);
        return first === '"' ? unescape(body, line) : body.replace(/''/g, "'");
      }
      const tail = text.slice(end + 1).trim();
      if (tail && !tail.startsWith("#")) fail("unexpected text after string", line);
      const body = text.slice(1, end);
      return first === '"' ? unescape(body, line) : body.replace(/''/g, "'");
    }
    if (first === "&" || first === "*" || first === "!")
      fail("anchors and tags are not supported", line);
    const parts = [rest];
    while (pos < lines.length) {
      const l = lines[pos];
      if (l.trim() === "") {
        let k = pos;
        while (k < lines.length && lines[k].trim() === "") k++;
        if (k < lines.length && indentOf(lines[k]) > parent && !blank(lines[k])) {
          for (; pos < k; pos++) parts.push("");
          continue;
        }
        break;
      }
      if (indentOf(l) <= parent || l.trimStart().startsWith("#")) break;
      parts.push(stripComment(l.trim()));
      pos++;
    }
    return plain(fold(parts));
  };

  const keyOf = (text, line) => {
    if (text[0] === '"' || text[0] === "'") {
      const end = quotedEnd(text, text[0]);
      if (end < 0) fail("unterminated key", line);
      const rest = text.slice(end + 1);
      if (!/^\s*:(\s|$)/.test(rest)) return undefined;
      const body = text.slice(1, end);
      return {
        key: text[0] === '"' ? unescape(body, line) : body.replace(/''/g, "'"),
        rest: rest.replace(/^\s*:\s*/, ""),
      };
    }
    const m = /^(.*?):(\s+|$)/.exec(text);
    if (!m || /^[[{]/.test(text)) return undefined;
    return { key: String(plain(m[1].trim())), rest: text.slice(m[0].length) };
  };

  const node = (indent) => {
    skipBlank();
    if (pos >= lines.length) return null;
    const l = lines[pos];
    const here = indentOf(l);
    if (here < indent) return null;
    const text = stripComment(l.trim());
    if (text === "-" || text.startsWith("- ")) return sequence(here);
    if (keyOf(text, pos)) return mapping(here);
    const line = pos;
    pos++;
    return scalarValue(text, here - 1, line);
  };

  const child = (parent, allowSameIndent) => {
    skipBlank();
    if (pos >= lines.length) return null;
    const n = indentOf(lines[pos]);
    const text = lines[pos].trim();
    if (n > parent) return node(n);
    if (allowSameIndent && n === parent && (text === "-" || text.startsWith("- ")))
      return sequence(n);
    return null;
  };

  const mapping = (indent) => {
    const out = {};
    for (;;) {
      skipBlank();
      if (pos >= lines.length || indentOf(lines[pos]) !== indent) break;
      const text = stripComment(lines[pos].trim());
      if (text === "-" || text.startsWith("- ")) break;
      const parsed = keyOf(text, pos);
      if (!parsed) fail("expected a mapping key", pos);
      const line = pos;
      pos++;
      if (parsed.rest === "") out[parsed.key] = child(indent, true);
      else out[parsed.key] = scalarValue(parsed.rest, indent, line);
    }
    return out;
  };

  const sequence = (indent) => {
    const out = [];
    for (;;) {
      skipBlank();
      if (pos >= lines.length || indentOf(lines[pos]) !== indent) break;
      const text = stripComment(lines[pos].trim());
      if (text !== "-" && !text.startsWith("- ")) break;
      if (text === "-") {
        pos++;
        out.push(child(indent, false));
        continue;
      }
      const inner = text.slice(2).trimStart();
      const offset =
        indent + (lines[pos].trim().length - lines[pos].trim().slice(1).trimStart().length);
      if (inner.startsWith("- ") || keyOf(inner, pos)) {
        lines[pos] = " ".repeat(offset) + inner;
        out.push(node(offset));
      } else {
        const line = pos;
        pos++;
        out.push(scalarValue(inner, indent, line));
      }
    }
    return out;
  };

  skipBlank();
  if (/^---\s*$/.test(lines[pos] ?? "")) pos++;
  const result = node(0);
  skipBlank();
  if (pos < lines.length) fail("unexpected content", pos);
  return result;
}
