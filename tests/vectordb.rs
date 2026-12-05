use paperless_mcp::vectordb::VectorStore;
use rusqlite::Connection;

fn store(dir: &tempfile::TempDir, dims: i64) -> VectorStore {
    VectorStore::new(dir.path().to_path_buf(), dims)
}

fn table_names(dir: &tempfile::TempDir) -> Vec<String> {
    let db = Connection::open(dir.path().join("vectors.db")).unwrap();
    let mut stmt = db
        .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
        .unwrap();
    let rows = stmt.query_map([], |r| r.get::<_, String>(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

#[test]
fn initializes_database_and_creates_tables() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, 4);
    s.init().unwrap();
    assert!(dir.path().join("vectors.db").exists());
    let names = table_names(&dir);
    assert!(names.contains(&"documents".to_string()));
    assert!(names.contains(&"sync_state".to_string()));
    assert!(names.contains(&"vec_documents".to_string()));
}

#[test]
fn returns_same_db_instance_on_subsequent_calls() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, 4);
    s.init().unwrap();
    s.upsert_document(1, "Doc", "h1", &[0.1, 0.2, 0.3, 0.4])
        .unwrap();
    s.init().unwrap();
    assert_eq!(s.indexed_doc_ids().unwrap(), vec![1]);
}

#[test]
fn upserts_and_retrieves_document_hash() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, 4);
    s.upsert_document(1, "Test Doc", "abc123", &[0.1, 0.2, 0.3, 0.4])
        .unwrap();
    assert_eq!(s.document_hash(1).unwrap().as_deref(), Some("abc123"));
}

#[test]
fn returns_undefined_hash_for_non_existent_document() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, 4);
    assert_eq!(s.document_hash(999).unwrap(), None);
}

#[test]
fn updates_existing_document_on_upsert() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, 4);
    s.upsert_document(1, "Original", "hash1", &[0.1, 0.2, 0.3, 0.4])
        .unwrap();
    s.upsert_document(1, "Updated", "hash2", &[0.5, 0.6, 0.7, 0.8])
        .unwrap();
    assert_eq!(s.document_hash(1).unwrap().as_deref(), Some("hash2"));
    assert_eq!(s.indexed_doc_ids().unwrap(), vec![1]);
    let hits = s.search_similar(&[0.5, 0.6, 0.7, 0.8], 5.0).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "Updated");
    assert!(hits[0].distance < 1e-4);
}

#[test]
fn tracks_indexed_document_ids() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, 4);
    assert_eq!(s.indexed_doc_ids().unwrap(), Vec::<i64>::new());
    s.upsert_document(1, "Doc 1", "h1", &[0.1, 0.2, 0.3, 0.4])
        .unwrap();
    s.upsert_document(2, "Doc 2", "h2", &[0.5, 0.6, 0.7, 0.8])
        .unwrap();
    let ids = s.indexed_doc_ids().unwrap();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&1));
    assert!(ids.contains(&2));
}

#[test]
fn removes_document_from_index() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, 4);
    s.upsert_document(1, "Doc 1", "h1", &[0.1, 0.2, 0.3, 0.4])
        .unwrap();
    s.upsert_document(2, "Doc 2", "h2", &[0.5, 0.6, 0.7, 0.8])
        .unwrap();
    s.remove_document(1).unwrap();
    assert_eq!(s.indexed_doc_ids().unwrap(), vec![2]);
    assert_eq!(s.document_hash(1).unwrap(), None);
    let hits = s.search_similar(&[0.1, 0.2, 0.3, 0.4], 5.0).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, 2);
}

#[test]
fn searches_similar_documents_by_vector_distance() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, 4);
    s.upsert_document(1, "Cat Document", "h1", &[1.0, 0.0, 0.0, 0.0])
        .unwrap();
    s.upsert_document(2, "Dog Document", "h2", &[0.0, 1.0, 0.0, 0.0])
        .unwrap();
    s.upsert_document(3, "Another Cat", "h3", &[0.9, 0.1, 0.0, 0.0])
        .unwrap();
    let results = s.search_similar(&[1.0, 0.0, 0.0, 0.0], 2.0).unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].id, 1);
    assert_eq!(results[0].title, "Cat Document");
    assert!(results[0].distance.abs() < 1e-6);
    assert_eq!(results[1].id, 3);
    assert!((results[1].distance - 0.02f64.sqrt()).abs() < 1e-5);
}

#[test]
fn respects_search_limit() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, 4);
    s.upsert_document(1, "A", "h1", &[0.1, 0.2, 0.3, 0.4])
        .unwrap();
    s.upsert_document(2, "B", "h2", &[0.5, 0.6, 0.7, 0.8])
        .unwrap();
    s.upsert_document(3, "C", "h3", &[0.9, 0.1, 0.2, 0.3])
        .unwrap();
    let results = s.search_similar(&[0.1, 0.2, 0.3, 0.4], 1.0).unwrap();
    assert_eq!(results.len(), 1);
}

#[test]
fn manages_sync_state() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, 4);
    assert_eq!(s.sync_state("last_sync").unwrap(), None);
    s.set_sync_state("last_sync", "2024-01-01").unwrap();
    assert_eq!(
        s.sync_state("last_sync").unwrap().as_deref(),
        Some("2024-01-01")
    );
    s.set_sync_state("last_sync", "2024-06-15").unwrap();
    assert_eq!(
        s.sync_state("last_sync").unwrap().as_deref(),
        Some("2024-06-15")
    );
}

#[test]
fn returns_stats() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, 4);
    let stats0 = s.stats().unwrap();
    assert_eq!(stats0["indexed_documents"], 0);
    assert!(stats0["db_path"].as_str().unwrap().contains("vectors.db"));
    s.upsert_document(1, "Doc", "h1", &[0.1, 0.2, 0.3, 0.4])
        .unwrap();
    let stats1 = s.stats().unwrap();
    assert_eq!(stats1["indexed_documents"], 1);
}

#[test]
fn stores_embedding_dimensions_in_sync_state() {
    let dir = tempfile::tempdir().unwrap();
    let s = store(&dir, 4);
    s.init().unwrap();
    assert_eq!(
        s.sync_state("embedding_dimensions").unwrap().as_deref(),
        Some("4")
    );
}

#[test]
fn resets_index_when_dimensions_change() {
    let dir = tempfile::tempdir().unwrap();
    {
        let s = store(&dir, 4);
        s.upsert_document(1, "Doc", "h1", &[0.1, 0.2, 0.3, 0.4])
            .unwrap();
        assert_eq!(s.indexed_doc_ids().unwrap(), vec![1]);
    }
    let s2 = store(&dir, 8);
    s2.init().unwrap();
    assert_eq!(s2.indexed_doc_ids().unwrap(), Vec::<i64>::new());
    assert_eq!(
        s2.sync_state("embedding_dimensions").unwrap().as_deref(),
        Some("8")
    );
    s2.upsert_document(1, "Doc", "h1", &[0.1; 8]).unwrap();
    assert_eq!(s2.indexed_doc_ids().unwrap(), vec![1]);
}
