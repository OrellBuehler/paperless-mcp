use crate::error::{Error, Result};
use lopdf::{Dictionary, Document, Object, ObjectId};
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

fn load(bytes: &[u8]) -> Result<Document> {
    if !bytes.windows(5).any(|w| w == b"%PDF-") {
        return Err(no_header(bytes));
    }
    let doc = Document::load_mem(bytes)
        .map_err(|e| Error::new(format!("Failed to parse PDF document: {e}")))?;
    if doc.trailer.has(b"Encrypt") {
        return Err(Error::new(ENCRYPTED));
    }
    Ok(doc)
}

pub fn page_count(bytes: &[u8]) -> Result<usize> {
    Ok(load(bytes)?.get_pages().len())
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
    let mut doc = load(bytes)?;
    let map = doc.get_pages();
    let total = map.len();
    let mut ids = Vec::with_capacity(pages.len());
    for p in pages {
        let id = *map
            .get(&(*p as u32 + 1))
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

pub fn page_texts(bytes: &[u8]) -> Result<Vec<String>> {
    if bytes.is_empty() {
        return Err(Error::new(
            "The PDF file is empty, i.e. its size is zero bytes.",
        ));
    }
    let doc =
        Document::load_mem(bytes).map_err(|e| Error::new(format!("Invalid PDF structure: {e}")))?;
    if doc.trailer.has(b"Encrypt") {
        return Err(Error::new(
            "Encrypted PDFs are not supported for text extraction",
        ));
    }
    let count = doc.get_pages().len();
    let items = pdf_inspector::extractor::extract_text_with_positions_mem(bytes)
        .map_err(|e| Error::new(format!("Invalid PDF structure: {e}")))?;
    let mut pages = vec![String::new(); count];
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
