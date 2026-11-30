import { describe, it, expect, beforeAll, afterAll, vi } from "vitest";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { PDFDocument, StandardFonts } from "pdf-lib";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { InMemoryTransport } from "@modelcontextprotocol/sdk/inMemory.js";

const url = process.env.PAPERLESS_LIVE_URL;
const token = process.env.PAPERLESS_LIVE_TOKEN;
const run = `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
const external = new Set(["get_remote_version"]);

describe.skipIf(!url || !token)("live Paperless-ngx instance", () => {
  let client: Client;
  let dir: string;
  const ids: Record<string, number> = {};

  async function call(name: string, args: Record<string, unknown> = {}): Promise<any> {
    const res: any = await client.callTool({ name, arguments: args });
    const text = res.content
      .map((c: any) => (c.type === "text" ? c.text : `[${c.type} ${c.mimeType}]`))
      .join("\n");
    if (res.isError) throw new Error(`${name} failed: ${text}`);
    try {
      return JSON.parse(text);
    } catch {
      return text;
    }
  }

  beforeAll(async () => {
    vi.stubEnv("PAPERLESS_URL", url!);
    vi.stubEnv("PAPERLESS_TOKEN", token!);
    vi.stubEnv("MCP_TRANSPORT", "stdio");
    vi.stubEnv("PAPERLESS_TOOLSETS", "");
    vi.stubEnv("PAPERLESS_READ_ONLY", "");
    vi.stubEnv("PAPERLESS_DISABLED_TOOLS", "");
    vi.stubEnv("EMBEDDINGS_ENABLED", "");
    const { createServer } = await import("../server.js");
    const { adminClient } = await import("../config.js");
    const server = await createServer(adminClient);
    const [clientTransport, serverTransport] = InMemoryTransport.createLinkedPair();
    await server.connect(serverTransport);
    client = new Client({ name: "live", version: "0" });
    await client.connect(clientTransport);
    dir = mkdtempSync(join(tmpdir(), "paperless-mcp-live-"));
  });

  afterAll(() => {
    if (dir) rmSync(dir, { recursive: true, force: true });
    vi.unstubAllEnvs();
  });

  it("creates, updates and reads organization objects", async () => {
    const tag = await call("create_tag", { name: `tag-${run}`, color: "#ff0000" });
    ids.tag = tag.id;
    expect((await call("update_tag", { id: tag.id, color: "#00ff00" })).color).toBe("#00ff00");
    expect((await call("get_tag", { id: tag.id })).name).toBe(`tag-${run}`);

    const correspondent = await call("create_correspondent", { name: `corr-${run}` });
    ids.correspondent = correspondent.id;
    const renamed = await call("update_correspondent", {
      id: correspondent.id,
      name: `corr2-${run}`,
    });
    expect(renamed.name).toBe(`corr2-${run}`);
    expect((await call("get_correspondent", { id: correspondent.id })).id).toBe(correspondent.id);

    const type = await call("create_document_type", { name: `type-${run}` });
    ids.type = type.id;
    expect((await call("get_document_type", { id: type.id })).name).toBe(`type-${run}`);

    const path = await call("create_storage_path", {
      name: `path-${run}`,
      path: "{{ created_year }}/{{ title }}",
    });
    ids.path = path.id;
    expect((await call("get_storage_path", { id: path.id })).name).toBe(`path-${run}`);

    const field = await call("create_custom_field", { name: `field-${run}`, data_type: "string" });
    ids.field = field.id;
    expect((await call("get_custom_field", { id: field.id })).data_type).toBe("string");

    const group = await call("create_group", { name: `group-${run}` });
    expect((await call("get_group", { id: group.id })).name).toBe(`group-${run}`);

    const account = await call("create_mail_account", {
      name: `mail-${run}`,
      imap_server: "imap.example.invalid",
      imap_port: 993,
      username: "smoke",
      password: "smoke",
    });
    expect((await call("get_mail_account", { id: account.id })).name).toBe(`mail-${run}`);
    const rule = await call("create_mail_rule", { name: `rule-${run}`, account: account.id });
    expect((await call("get_mail_rule", { id: rule.id })).account).toBe(account.id);

    const view = await call("create_saved_view", {
      name: `view-${run}`,
      filter_rules: [{ rule_type: 0, value: "invoice" }],
      show_on_dashboard: true,
      show_in_sidebar: false,
    });
    expect(view.show_on_dashboard).toBe(true);
    const updated = await call("update_saved_view", { id: view.id, show_in_sidebar: true });
    expect(updated.show_in_sidebar).toBe(true);
    expect((await call("get_saved_view", { id: view.id })).name).toBe(`view-${run}`);
  });

  it("uploads a document and runs it through the document tools", async () => {
    const pdf = await PDFDocument.create();
    const font = await pdf.embedFont(StandardFonts.Helvetica);
    pdf
      .addPage([595, 842])
      .drawText("Invoice for the paperless live smoke test", { x: 50, y: 760, size: 18, font });
    const file = join(dir, `smoke-${run}.pdf`);
    writeFileSync(file, await pdf.save());

    const task = await call("upload_document", {
      file_path: file,
      title: `smoke-${run}`,
      tags: [ids.tag],
      correspondent: ids.correspondent,
    });
    expect(typeof task).toBe("string");

    const deadline = Date.now() + 240_000;
    let status = "";
    while (Date.now() < deadline) {
      const res = await call("list_tasks", { task_id: task });
      const entry = (Array.isArray(res) ? res : res.results)[0];
      status = String(entry?.status ?? "").toLowerCase();
      if (status === "success") break;
      if (status === "failure") throw new Error(`consumption failed: ${JSON.stringify(entry)}`);
      await new Promise((r) => setTimeout(r, 3000));
    }
    expect(status).toBe("success");

    const listed = await call("list_documents", {
      title__icontains: `smoke-${run}`,
      tags__id__all: [ids.tag],
    });
    expect(listed.count).toBe(1);
    const id: number = listed.results[0].id;

    const doc = await call("get_document", { id });
    expect(doc.correspondent).toBe(ids.correspondent);
    expect(doc.content.toLowerCase()).toContain("invoice");

    const edited = await call("update_document", {
      id,
      title: `smoke2-${run}`,
      document_type: ids.type,
      storage_path: ids.path,
      custom_fields: [{ field: ids.field, value: "hello" }],
    });
    expect(edited.title).toBe(`smoke2-${run}`);
    expect(edited.document_type).toBe(ids.type);

    await call("add_document_note", { id, note: "live note" });
    const notes = await call("get_document_notes", { id });
    expect(notes).toHaveLength(1);
    await call("delete_document_note", { id, note_id: notes[0].id });
    expect(await call("get_document_notes", { id })).toHaveLength(0);

    const followUps: [string, Record<string, unknown>][] = [
      ["get_document_metadata", { id }],
      ["get_document_suggestions", { id }],
      ["get_document_history", { id }],
      ["get_document_root", { id }],
      ["get_document_content", { id }],
      ["get_document_thumbnail", { id }],
      ["get_document_share_links", { id }],
      ["get_documents", { ids: [id] }],
      ["get_selection_data", { documents: [id] }],
      ["test_storage_path", { path: "{{ title }}", document: id }],
      ["download_document", { id }],
      ["download_document", { id, as_file: true }],
      ["find_document_pages", { id, query: "invoice" }],
      ["search_documents", { query: "invoice" }],
      ["search_autocomplete", { term: "inv" }],
      ["create_share_link", { document: id }],
      [
        "bulk_edit_documents",
        { documents: [id], method: "remove_tag", parameters: { tag: ids.tag } },
      ],
    ];
    const failures: string[] = [];
    for (const [name, args] of followUps) {
      await call(name, args).catch((e) => failures.push(String(e)));
    }
    expect(failures).toEqual([]);

    await call("delete_document", { id });
    const trash = await call("list_trash");
    expect(trash.results.map((d: any) => d.id)).toContain(id);
    await call("empty_trash", { documents: [id] });
  }, 300_000);

  it("answers every read-only tool that needs no arguments", async () => {
    const { tools } = await client.listTools();
    const sweep = tools.filter(
      (t) =>
        t.annotations?.readOnlyHint &&
        !(t.inputSchema.required ?? []).length &&
        !external.has(t.name),
    );
    expect(sweep.length).toBeGreaterThan(20);
    const failures: string[] = [];
    for (const tool of sweep) {
      await call(tool.name).catch((e) => failures.push(String(e)));
    }
    expect(failures).toEqual([]);
  }, 120_000);

  it("serves every static resource", async () => {
    const { resources } = await client.listResources();
    expect(resources.length).toBeGreaterThan(0);
    for (const resource of resources) {
      const res = await client.readResource({ uri: resource.uri });
      expect(res.contents.length).toBeGreaterThan(0);
    }
  });
});
