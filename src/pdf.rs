use crate::error::{Error, Result};
use lopdf::{Dictionary, Document, Object, ObjectId};
use pdf_inspector::PdfError;
use std::collections::HashSet;

const INHERITED: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];

const ENCRYPTED: &str = "Input document to `PDFDocument.load` is encrypted. You can use `PDFDocument.load(..., { ignoreEncryption: true })` if you wish to load the document anyways.";

fn no_header(bytes: &[u8]) -> Error {
    let mut line = 0usize;
    let mut col = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                line += 2;
                col = 0;
            }
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => {}
            b'\r' => {
                line += 2;
                col = 0;
            }
            _ => col += 2,
        }
        i += 1;
    }
    Error::new(format!(
        "Failed to parse PDF document (line:{line} col:{col} offset={}): No PDF header found",
        bytes.len()
    ))
}

fn type_is(obj: &Object, name: &[u8]) -> bool {
    obj.as_dict()
        .and_then(|d| d.get(b"Type"))
        .and_then(Object::as_name)
        .is_ok_and(|n| n == name)
}

fn pdf_lib_name(obj: Option<&Object>) -> &'static str {
    match obj {
        None | Some(Object::Null) => "undefined",
        Some(Object::Boolean(_)) => "PDFBool",
        Some(Object::Integer(_) | Object::Real(_)) => "PDFNumber",
        Some(Object::Name(_)) => "PDFName",
        Some(Object::String(_, lopdf::StringFormat::Hexadecimal)) => "PDFHexString",
        Some(Object::String(..)) => "PDFString",
        Some(Object::Array(_)) => "PDFArray",
        Some(Object::Dictionary(_)) => "PDFDict",
        Some(Object::Stream(_)) => "PDFRawStream",
        Some(Object::Reference(_)) => "PDFRef",
    }
}

fn unexpected(expected: &str, actual: Option<&Object>) -> Error {
    Error::new(format!(
        "Expected instance of {expected}, but got instance of {}",
        pdf_lib_name(actual)
    ))
}

fn recover_root(doc: &mut Document) {
    let valid = doc
        .trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .and_then(|id| doc.get_object(id))
        .is_ok_and(|o| type_is(o, b"Catalog"));
    if valid {
        return;
    }
    let found = doc
        .objects
        .iter()
        .rev()
        .find(|(_, o)| type_is(o, b"Catalog"))
        .map(|(id, _)| *id);
    if let Some(id) = found {
        doc.trailer.set("Root", Object::Reference(id));
    }
}

fn resolve<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a Object> {
    match obj {
        Object::Reference(id) => doc.get_object(*id).ok(),
        other => Some(other),
    }
}

fn walk(
    doc: &Document,
    node: ObjectId,
    depth: usize,
    out: &mut Vec<ObjectId>,
    dangling: &mut bool,
) -> Result<()> {
    if depth > 400 {
        return Err(Error::named(
            "RangeError",
            "Maximum call stack size exceeded",
        ));
    }
    let dict = doc
        .get_dictionary(node)
        .map_err(|e| Error::new(e.to_string()))?;
    let kids = dict.get(b"Kids").ok().and_then(|k| resolve(doc, k));
    let Some(Object::Array(kids)) = kids else {
        return Err(unexpected("PDFArray", kids));
    };
    for kid in kids {
        let Object::Reference(id) = kid else { continue };
        match doc.get_object(*id) {
            Ok(o) if type_is(o, b"Pages") => walk(doc, *id, depth + 1, out, dangling)?,
            Ok(o) if type_is(o, b"Page") => out.push(*id),
            Ok(_) => {}
            Err(_) => *dangling = true,
        }
    }
    Ok(())
}

fn pages_like_pdf_lib(doc: &Document) -> Result<(Vec<ObjectId>, bool)> {
    let catalog = doc
        .trailer
        .get(b"Root")
        .ok()
        .and_then(|r| resolve(doc, r))
        .filter(|o| !matches!(o, Object::Null));
    let Some(catalog) = catalog else {
        return Err(Error::named(
            "TypeError",
            "Cannot read properties of undefined (reading 'Pages')",
        ));
    };
    if !type_is(catalog, b"Catalog") {
        return Err(Error::named(
            "TypeError",
            "_this.catalog.Pages is not a function",
        ));
    }
    let entry = catalog
        .as_dict()
        .ok()
        .and_then(|c| c.get(b"Pages").ok())
        .and_then(|p| resolve(doc, p));
    let mut pages = Vec::new();
    let mut dangling = false;
    match entry {
        Some(o) if type_is(o, b"Pages") => {
            if let Ok(Object::Reference(id)) = catalog.as_dict().and_then(|c| c.get(b"Pages")) {
                walk(doc, *id, 0, &mut pages, &mut dangling)?;
            }
        }
        Some(Object::Dictionary(_)) => {
            return Err(Error::named(
                "TypeError",
                "_this.catalog.Pages(...).traverse is not a function",
            ))
        }
        other => return Err(unexpected("PDFDict", other)),
    }
    Ok((pages, dangling))
}

struct Candidate {
    doc: Document,
    pages: Vec<ObjectId>,
    doubtful: bool,
}

fn assess(mut doc: Document) -> Result<Candidate> {
    let encrypt_present = doc
        .trailer
        .get(b"Encrypt")
        .ok()
        .and_then(|e| resolve(&doc, e))
        .is_some_and(|o| !matches!(o, Object::Null));
    if encrypt_present || doc.was_encrypted() {
        return Err(Error::new(ENCRYPTED));
    }
    recover_root(&mut doc);
    let (pages, dangling) = pages_like_pdf_lib(&doc)?;
    let doubtful = dangling || doc.xref_recovery.is_some();
    Ok(Candidate {
        doc,
        pages,
        doubtful,
    })
}

fn objects_after_last_eof(bytes: &[u8]) -> bool {
    bytes
        .windows(5)
        .rposition(|w| w == b"%%EOF")
        .is_some_and(|at| has_objects(&bytes[at + 5..]))
}

fn has_objects(bytes: &[u8]) -> bool {
    bytes.windows(3).enumerate().any(|(i, w)| {
        w == b"obj"
            && i > 0
            && bytes[i - 1].is_ascii_whitespace()
            && !bytes[..i].ends_with(b"end")
            && bytes[..i - 1]
                .iter()
                .rev()
                .find(|b| !b.is_ascii_whitespace())
                .is_some_and(u8::is_ascii_digit)
    })
}

fn find(bytes: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    bytes
        .get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

fn fix_stream_lengths(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    let mut copied = 0;
    let mut at = 0;
    let mut prev = 0;
    while let Some(kw) = find(bytes, b"stream", at) {
        at = kw + 6;
        if kw >= 3 && &bytes[kw - 3..kw] == b"end" {
            continue;
        }
        let mut start = kw + 6;
        if bytes.get(start) == Some(&b'\r') {
            start += 1;
        }
        if bytes.get(start) == Some(&b'\n') {
            start += 1;
        } else if start == kw + 6 {
            continue;
        }
        let Some(end_kw) = find(bytes, b"endstream", start) else {
            break;
        };
        at = end_kw + 9;
        let mut end = end_kw;
        if end > start && bytes[end - 1] == b'\n' {
            end -= 1;
        }
        if end > start && bytes[end - 1] == b'\r' {
            end -= 1;
        }
        let region = &bytes[prev..kw];
        let head_from = prev
            + region
                .windows(3)
                .rposition(|w| w == b"obj")
                .map_or(0, |p| p + 3);
        let head = &bytes[head_from..kw];
        prev = at;
        let Some(len_at) = head.windows(7).rposition(|w| w == b"/Length") else {
            continue;
        };
        let num_start = head_from + len_at + 7;
        let digits_from = bytes[num_start..kw]
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .map_or(num_start, |p| p + num_start);
        let digits_to = bytes[digits_from..kw]
            .iter()
            .position(|b| !b.is_ascii_digit())
            .map_or(kw, |p| p + digits_from);
        if digits_to == digits_from {
            continue;
        }
        let after = bytes[digits_to..kw]
            .iter()
            .find(|b| !b.is_ascii_whitespace())
            .copied();
        if after.is_some_and(|b| b.is_ascii_digit()) {
            continue;
        }
        let declared: usize = std::str::from_utf8(&bytes[digits_from..digits_to])
            .ok()?
            .parse()
            .ok()?;
        let consistent = start
            .checked_add(declared)
            .and_then(|e| bytes.get(e..))
            .is_some_and(|rest| {
                rest.iter()
                    .skip_while(|b| b.is_ascii_whitespace())
                    .take(9)
                    .copied()
                    .eq(b"endstream".iter().copied())
            });
        if consistent {
            continue;
        }
        out.extend(&bytes[copied..digits_from]);
        out.extend((end - start).to_string().as_bytes());
        copied = digits_to;
    }
    if copied == 0 {
        return None;
    }
    out.extend(&bytes[copied..]);
    Some(out)
}

fn load(bytes: &[u8]) -> Result<(Document, Vec<ObjectId>)> {
    if !bytes.windows(5).any(|w| w == b"%PDF-") {
        return Err(no_header(bytes));
    }
    let parse_error = |e: lopdf::Error| Error::new(format!("Failed to parse PDF document: {e}"));
    let patched = fix_stream_lengths(bytes);
    let source = patched.as_deref().unwrap_or(bytes);
    let first = Document::load_mem(source)
        .map_err(parse_error)
        .and_then(assess);
    let first = match first {
        Err(e) if e.message == ENCRYPTED => return Err(e),
        other => other,
    };
    let appended = patched.is_some() || objects_after_last_eof(bytes);
    let first = match first {
        Ok(c) if !c.doubtful && !appended => return Ok((c.doc, c.pages)),
        other => other,
    };
    let options = lopdf::LoadOptions {
        force_reconstruct: true,
        ..Default::default()
    };
    let second = Document::load_mem_with_options(source, options)
        .map_err(parse_error)
        .and_then(assess);
    match (first, second) {
        (Ok(a), Ok(b)) => {
            let best = if appended || b.pages.len() > a.pages.len() {
                b
            } else {
                a
            };
            Ok((best.doc, best.pages))
        }
        (Ok(c), Err(_)) | (Err(_), Ok(c)) => Ok((c.doc, c.pages)),
        (Err(e), Err(second)) => {
            if e.message == ENCRYPTED || second.message == ENCRYPTED {
                return Err(Error::new(ENCRYPTED));
            }
            if has_objects(bytes) {
                Err(e)
            } else {
                Err(Error::named(
                    "TypeError",
                    "Cannot read properties of undefined (reading 'Pages')",
                ))
            }
        }
    }
}

pub fn page_count(bytes: &[u8]) -> Result<usize> {
    Ok(load(bytes)?.1.len())
}

fn inherited(doc: &Document, page: ObjectId, key: &[u8]) -> Option<Object> {
    let mut id = page;
    for _ in 0..64 {
        let dict = doc.get_dictionary(id).ok()?;
        if let Ok(v) = dict.get(key) {
            return Some(v.clone());
        }
        id = dict.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

pub fn copy_pages(bytes: &[u8], pages: &[usize]) -> Result<Vec<u8>> {
    let (mut doc, all) = load(bytes)?;
    let total = all.len();
    let mut ids = Vec::with_capacity(pages.len());
    for p in pages {
        let id = *all
            .get(*p)
            .ok_or_else(|| Error::new(format!("Index out of bounds: {p} of {total}")))?;
        ids.push(id);
    }
    let catalog_pages = doc
        .catalog()
        .and_then(|c| c.get(b"Pages"))
        .and_then(|p| p.as_reference())
        .map_err(|e| Error::new(e.to_string()))?;
    let mut used = HashSet::new();
    let mut kids = Vec::with_capacity(ids.len());
    for id in ids {
        let mut dict: Dictionary = doc
            .get_dictionary(id)
            .map_err(|e| Error::new(e.to_string()))?
            .clone();
        for key in INHERITED {
            if !dict.has(key) {
                if let Some(v) = inherited(&doc, id, key) {
                    dict.set(key.to_vec(), v);
                }
            }
        }
        dict.set("Parent", Object::Reference(catalog_pages));
        let target = if used.insert(id) {
            doc.objects.insert(id, Object::Dictionary(dict));
            id
        } else {
            doc.add_object(Object::Dictionary(dict))
        };
        kids.push(Object::Reference(target));
    }
    let count = kids.len() as i64;
    let root = doc
        .get_dictionary_mut(catalog_pages)
        .map_err(|e| Error::new(e.to_string()))?;
    root.set("Kids", Object::Array(kids));
    root.set("Count", Object::Integer(count));
    for key in INHERITED {
        root.remove(key);
    }
    doc.prune_objects();
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| Error::new(e.to_string()))?;
    Ok(out)
}

fn invalid_structure() -> Error {
    Error::named("InvalidPDFException", "Invalid PDF structure.")
}

fn password_required() -> Error {
    Error::named("PasswordException", "No password given")
}

fn put(obj: &Object, out: &mut Vec<u8>) {
    match obj {
        Object::Null | Object::Stream(_) => out.extend(b"null"),
        Object::Boolean(b) => out.extend(b.to_string().as_bytes()),
        Object::Integer(i) => out.extend(i.to_string().as_bytes()),
        Object::Real(f) => out.extend(f.to_string().as_bytes()),
        Object::Name(name) => {
            out.push(b'/');
            for b in name {
                if (33..=126).contains(b) && !b"()<>[]{}/%#".contains(b) {
                    out.push(*b);
                } else {
                    out.extend(format!("#{b:02X}").as_bytes());
                }
            }
        }
        Object::String(bytes, _) => {
            out.push(b'<');
            for b in bytes {
                out.extend(format!("{b:02X}").as_bytes());
            }
            out.push(b'>');
        }
        Object::Array(items) => {
            out.push(b'[');
            for item in items {
                put(item, out);
                out.push(b' ');
            }
            out.push(b']');
        }
        Object::Dictionary(dict) => put_dict(dict, out, &[]),
        Object::Reference((n, g)) => out.extend(format!("{n} {g} R").as_bytes()),
    }
}

fn put_dict(dict: &Dictionary, out: &mut Vec<u8>, skip: &[&[u8]]) {
    out.extend(b"<<");
    for (key, value) in dict.iter() {
        if skip.contains(&key.as_slice()) {
            continue;
        }
        put(&Object::Name(key.clone()), out);
        out.push(b' ');
        put(value, out);
        out.push(b' ');
    }
    out.extend(b">>");
}

enum Unlocked {
    Plain,
    NeedsPassword,
    Decrypted(Vec<u8>, usize),
}

fn unlock_inline_dictionary(doc: &Document, bytes: &[u8]) -> Unlocked {
    let Ok(Object::Dictionary(encrypt)) = doc.trailer.get(b"Encrypt") else {
        return Unlocked::Plain;
    };
    let header = bytes.windows(5).position(|w| w == b"%PDF-").unwrap_or(0);
    let Some(prev) = bytes
        .windows(9)
        .rposition(|w| w == b"startxref")
        .and_then(|at| {
            let digits: String = bytes[at + 9..]
                .iter()
                .skip_while(|b| b.is_ascii_whitespace())
                .take_while(|b| b.is_ascii_digit())
                .map(|b| *b as char)
                .collect();
            digits.parse::<usize>().ok()
        })
    else {
        return Unlocked::NeedsPassword;
    };
    let size = doc
        .trailer
        .get(b"Size")
        .ok()
        .and_then(|s| s.as_i64().ok())
        .unwrap_or(0)
        .max(i64::from(doc.max_id) + 1) as usize;
    let mut out = bytes.to_vec();
    out.push(b'\n');
    let object_at = out.len() - header;
    out.extend(format!("{size} 0 obj\n").as_bytes());
    put_dict(encrypt, &mut out, &[]);
    out.extend(b"\nendobj\n");
    let xref_at = out.len() - header;
    out.extend(format!("xref\n{size} 1\n{object_at:010} 00000 n \ntrailer\n").as_bytes());
    let mut trailer = doc.trailer.clone();
    for key in [
        &b"Encrypt"[..],
        b"Size",
        b"Prev",
        b"XRefStm",
        b"Type",
        b"W",
        b"Index",
        b"Filter",
        b"DecodeParms",
        b"Length",
    ] {
        trailer.remove(key);
    }
    trailer.set("Encrypt", Object::Reference((size as u32, 0)));
    trailer.set("Size", Object::Integer(size as i64 + 1));
    trailer.set("Prev", Object::Integer(prev as i64));
    put_dict(&trailer, &mut out, &[]);
    out.extend(format!("\nstartxref\n{xref_at}\n%%EOF\n").as_bytes());
    let Ok(mut unlocked) = Document::load_mem(&out) else {
        return Unlocked::NeedsPassword;
    };
    if unlocked.is_encrypted() || unlocked.get_pages().is_empty() {
        return Unlocked::NeedsPassword;
    }
    let count = unlocked.get_pages().len();
    let mut plain = Vec::new();
    match unlocked.save_to(&mut plain) {
        Ok(()) => Unlocked::Decrypted(plain, count),
        Err(_) => Unlocked::NeedsPassword,
    }
}

fn extract_items(bytes: &[u8]) -> std::result::Result<Vec<pdf_inspector::TextItem>, PdfError> {
    match pdf_inspector::extractor::extract_text_with_positions_mem(bytes) {
        Err(PdfError::Parse(_) | PdfError::InvalidStructure) => {
            let Some(rebuilt) = rebuild(bytes) else {
                return Err(PdfError::InvalidStructure);
            };
            pdf_inspector::extractor::extract_text_with_positions_mem(&rebuilt)
        }
        other => other,
    }
}

fn rebuild(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut doc = Document::load_mem(bytes).ok()?;
    if doc.get_pages().is_empty() || doc.is_encrypted() {
        return None;
    }
    let mut out = Vec::new();
    doc.save_to(&mut out).ok()?;
    Some(out)
}

pub fn page_texts(bytes: &[u8]) -> Result<Vec<String>> {
    if bytes.is_empty() {
        return Err(Error::named(
            "InvalidPDFException",
            "The PDF file is empty, i.e. its size is zero bytes.",
        ));
    }
    let loaded = Document::load_mem(bytes).ok();
    if loaded
        .as_ref()
        .is_some_and(|d| d.trailer.get(b"Root").is_err())
    {
        return Err(Error::named(
            "InvalidPDFException",
            "Invalid Root reference.",
        ));
    }
    let decrypted;
    let (source, counted) = match loaded.as_ref().map(|d| unlock_inline_dictionary(d, bytes)) {
        Some(Unlocked::Decrypted(plain, count)) => {
            decrypted = plain;
            (decrypted.as_slice(), count)
        }
        Some(Unlocked::NeedsPassword) => return Err(password_required()),
        _ => (bytes, loaded.map_or(0, |d| d.get_pages().len())),
    };
    let items = extract_items(source).map_err(|e| match e {
        PdfError::Encrypted => password_required(),
        _ => invalid_structure(),
    })?;
    let seen = items.iter().map(|i| i.page as usize).max().unwrap_or(0);
    let mut pages = vec![String::new(); counted.max(seen)];
    let mut last: Option<(usize, f32)> = None;
    for item in items {
        if !matches!(item.item_type, pdf_inspector::types::ItemType::Text) {
            continue;
        }
        let idx = (item.page as usize).saturating_sub(1);
        if idx >= pages.len() {
            continue;
        }
        let page = &mut pages[idx];
        if let Some((p, y)) = last {
            if p == idx && (y - item.y).abs() > item.height.max(1.0) * 0.5 {
                page.push('\n');
            } else if p == idx && !page.ends_with(' ') && !item.text.starts_with(' ') {
                page.push(' ');
            }
        }
        page.push_str(&item.text);
        last = Some((idx, item.y));
    }
    Ok(pages)
}
