use paperless_mcp::pdf;

fn build(objs: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (n, body) in objs {
        offsets.push(out.len());
        out.extend(format!("{n} 0 obj\n").as_bytes());
        out.extend(body);
        out.extend(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn stream(text: &str) -> Vec<u8> {
    let content = format!("BT /F1 18 Tf 72 700 Td ({text}) Tj ET");
    format!(
        "<< /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    )
    .into_bytes()
}

fn flat(words: &[&str]) -> Vec<u8> {
    let n = words.len() as u32;
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + i * 2)).collect();
    let mut objs = vec![
        (1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()),
        (
            2,
            format!(
                "<< /Type /Pages /Kids [{}] /Count {n} /MediaBox [0 0 595 842] >>",
                kids.join(" ")
            )
            .into_bytes(),
        ),
        (
            3,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        ),
    ];
    for (i, w) in words.iter().enumerate() {
        let page = 4 + i as u32 * 2;
        objs.push((
            page,
            format!(
                "<< /Type /Page /Parent 2 0 R /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>",
                page + 1
            )
            .into_bytes(),
        ));
        objs.push((page + 1, stream(w)));
    }
    build(&objs)
}

fn texts(bytes: &[u8]) -> Vec<String> {
    pdf::page_texts(bytes)
        .unwrap()
        .iter()
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

#[test]
fn counts_pages() {
    let pdf = flat(&["alpha", "beta", "gamma"]);
    assert_eq!(pdf::page_count(&pdf).unwrap(), 3);
}

#[test]
fn extracts_text_per_page() {
    let pdf = flat(&["alpha one", "beta two", "gamma three"]);
    assert_eq!(texts(&pdf), ["alpha one", "beta two", "gamma three"]);
}

#[test]
fn copies_pages_in_the_given_order_and_duplicates() {
    let pdf = flat(&["alpha", "beta", "gamma"]);
    let out = pdf::copy_pages(&pdf, &[2, 0, 0]).unwrap();
    assert_eq!(pdf::page_count(&out).unwrap(), 3);
    assert_eq!(texts(&out), ["gamma", "alpha", "alpha"]);
}

#[test]
fn copy_rejects_out_of_range_pages() {
    let pdf = flat(&["alpha", "beta"]);
    assert!(pdf::copy_pages(&pdf, &[5]).is_err());
}

fn inherited() -> Vec<u8> {
    build(&[
        (1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()),
        (
            2,
            b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 595 842] /Resources << /Font << /F1 5 0 R >> >> /Rotate 90 >>".to_vec(),
        ),
        (3, b"<< /Type /Page /Parent 2 0 R /Contents 6 0 R >>".to_vec()),
        (
            4,
            b"<< /Type /Page /Parent 2 0 R /Contents 7 0 R /Rotate 0 >>".to_vec(),
        ),
        (
            5,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        ),
        (6, stream("page one")),
        (7, stream("page two")),
    ])
}

#[test]
fn copy_keeps_inherited_attributes() {
    let out = pdf::copy_pages(&inherited(), &[1, 0]).unwrap();
    assert_eq!(texts(&out), ["page two", "page one"]);
    let doc = lopdf::Document::load_mem(&out).unwrap();
    let pages: Vec<_> = doc.get_pages().into_values().collect();
    let dict = |id| doc.get_dictionary(id).unwrap().clone();
    assert!(dict(pages[0]).has(b"MediaBox"));
    assert!(dict(pages[0]).has(b"Resources"));
    assert_eq!(dict(pages[0]).get(b"Rotate").unwrap().as_i64().unwrap(), 0);
    assert_eq!(dict(pages[1]).get(b"Rotate").unwrap().as_i64().unwrap(), 90);
}

#[test]
fn copy_handles_nested_page_trees() {
    let pdf = build(&[
        (1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()),
        (
            2,
            b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 3 /MediaBox [0 0 400 400] >>".to_vec(),
        ),
        (
            3,
            b"<< /Type /Pages /Parent 2 0 R /Kids [5 0 R 6 0 R] /Count 2 /Resources << /Font << /F1 7 0 R >> >> >>".to_vec(),
        ),
        (
            4,
            b"<< /Type /Page /Parent 2 0 R /Contents 8 0 R /Resources << /Font << /F1 7 0 R >> >> >>".to_vec(),
        ),
        (5, b"<< /Type /Page /Parent 3 0 R /Contents 9 0 R >>".to_vec()),
        (6, b"<< /Type /Page /Parent 3 0 R /Contents 10 0 R >>".to_vec()),
        (
            7,
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman >>".to_vec(),
        ),
        (8, stream("LEAF-FOUR")),
        (9, stream("LEAF-FIVE")),
        (10, stream("LEAF-SIX")),
    ]);
    assert_eq!(texts(&pdf), ["LEAF-FIVE", "LEAF-SIX", "LEAF-FOUR"]);
    let out = pdf::copy_pages(&pdf, &[2, 0]).unwrap();
    assert_eq!(texts(&out), ["LEAF-FOUR", "LEAF-FIVE"]);
}

#[test]
fn rejects_input_without_a_pdf_header_like_pdf_lib() {
    let err = |b: &[u8]| pdf::page_count(b).unwrap_err().message;
    assert_eq!(
        err(b""),
        "Failed to parse PDF document (line:0 col:0 offset=0): No PDF header found"
    );
    assert_eq!(
        err(b"hello world, not a pdf"),
        "Failed to parse PDF document (line:0 col:44 offset=22): No PDF header found"
    );
    assert_eq!(
        err(b"a\nb\nccc"),
        "Failed to parse PDF document (line:4 col:6 offset=7): No PDF header found"
    );
    assert_eq!(
        err("héllo wörld".as_bytes()),
        "Failed to parse PDF document (line:0 col:26 offset=13): No PDF header found"
    );
}

#[test]
fn text_extraction_of_an_empty_file_matches_unpdf() {
    assert_eq!(
        pdf::page_texts(b"").unwrap_err().message,
        "The PDF file is empty, i.e. its size is zero bytes."
    );
}
