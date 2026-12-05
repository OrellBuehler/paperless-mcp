use paperless_mcp::pdf;
use std::path::PathBuf;

const ENCRYPTED: &str = "Input document to `PDFDocument.load` is encrypted. You can use `PDFDocument.load(..., { ignoreEncryption: true })` if you wish to load the document anyways.";

const EMPTY_PASSWORD: [&str; 17] = [
    "rc4-40",
    "rc4-128",
    "rc4-128-crypt-filter",
    "aes-128",
    "aes-128-clear-metadata",
    "aes-256",
    "aes-256-r5",
    "rc4-128-object-streams",
    "aes-128-object-streams",
    "aes-256-object-streams",
    "inline-rc4-128",
    "inline-aes-128",
    "inline-aes-256",
    "inline-aes-256-deflate",
    "inline-rc4-128-xref-stream",
    "inline-aes-128-xref-stream",
    "inline-aes-256-xref-stream",
];

const NEEDS_PASSWORD: [&str; 4] = [
    "rc4-128-user-password",
    "aes-256-user-password",
    "inline-aes-256-user-password",
    "inline-rc4-128-xref-stream-user-password",
];

fn fixture(name: &str) -> Vec<u8> {
    let path: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "tests",
        "fixtures",
        "pdf",
        &format!("{name}.pdf"),
    ]
    .iter()
    .collect();
    std::fs::read(path).unwrap()
}

fn texts(bytes: &[u8]) -> Vec<String> {
    pdf::page_texts(bytes)
        .unwrap()
        .iter()
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

#[test]
fn extracts_text_from_every_encryption_kind_with_an_empty_user_password() {
    let plain = texts(&fixture("plain"));
    assert_eq!(plain, ["alpha one", "beta two", "gamma three"]);
    for name in EMPTY_PASSWORD {
        let bytes = fixture(&format!("encrypted-{name}"));
        assert_eq!(texts(&bytes), plain, "{name}");
    }
}

#[test]
fn files_that_need_a_real_password_fail_like_pdfjs() {
    for name in NEEDS_PASSWORD {
        let err = pdf::page_texts(&fixture(&format!("encrypted-{name}"))).unwrap_err();
        assert_eq!(
            err.to_string(),
            "PasswordException: No password given",
            "{name}"
        );
    }
}

#[test]
fn page_count_and_copy_pages_refuse_encrypted_input_like_pdf_lib() {
    assert_eq!(pdf::page_count(&fixture("plain")).unwrap(), 3);
    for name in EMPTY_PASSWORD.into_iter().chain(NEEDS_PASSWORD) {
        let bytes = fixture(&format!("encrypted-{name}"));
        let count = pdf::page_count(&bytes).unwrap_err();
        assert_eq!(count.to_string(), format!("Error: {ENCRYPTED}"), "{name}");
        let copy = pdf::copy_pages(&bytes, &[0]).unwrap_err();
        assert_eq!(copy.to_string(), format!("Error: {ENCRYPTED}"), "{name}");
    }
}

#[test]
fn reports_unusable_input_like_pdfjs() {
    assert_eq!(
        pdf::page_texts(b"").unwrap_err().to_string(),
        "InvalidPDFException: The PDF file is empty, i.e. its size is zero bytes."
    );
    assert_eq!(
        pdf::page_texts(b"this is not a pdf")
            .unwrap_err()
            .to_string(),
        "InvalidPDFException: Invalid PDF structure."
    );
    assert_eq!(
        pdf::page_texts(b"%PDF-1.4\n%%EOF\n")
            .unwrap_err()
            .to_string(),
        "InvalidPDFException: Invalid PDF structure."
    );
}

#[test]
fn recovers_text_when_the_cross_reference_offset_is_wrong() {
    let mut bytes = fixture("plain");
    let at = bytes.windows(9).rposition(|w| w == b"startxref").unwrap();
    let tail = "startxref\n12\n%%EOF\n";
    bytes.truncate(at);
    bytes.extend(tail.as_bytes());
    assert_eq!(texts(&bytes), ["alpha one", "beta two", "gamma three"]);
}
