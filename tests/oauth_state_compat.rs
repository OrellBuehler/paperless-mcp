use paperless_mcp::oauth_state::{create_state_store, StateStore};
use serde_json::json;

const SECRET: &str = "fixture-secret-0123456789";
const FIXTURE: &str = r#"{"v":1,"alg":"aes-256-gcm","kdf":"scrypt","iv":"5SlihLByqD9v+elI","tag":"RqoN3JyxtMEZhPvyWS6ABg==","data":"9ynbyl5bWexuQKvI75yNS4tcJVgF0yYCu3jciDzgckiZLyHmjpxg8AEBFWMclbKY5ok6gVosaQ5FTcL9/1nC0w=="}"#;

#[test]
fn reads_a_state_file_written_by_aes_gcm_0_10_and_scrypt_0_11() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("oauth-state.json"), FIXTURE).unwrap();
    let store = create_state_store(dir.path().to_path_buf(), SECRET).unwrap();
    assert_eq!(
        store.read().unwrap().unwrap(),
        json!({"clients": {"c1": {"redirect": "https://example.test/cb"}}, "n": 42})
    );
    assert!(std::fs::read_dir(dir.path()).unwrap().all(|e| !e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .contains(".bak-")));
}

#[test]
fn round_trips_a_state_file() {
    let dir = tempfile::tempdir().unwrap();
    let store = create_state_store(dir.path().to_path_buf(), SECRET).unwrap();
    let state = json!({"a": [1, 2, 3], "b": "text"});
    store.write(&state).unwrap();
    assert_eq!(store.read().unwrap().unwrap(), state);
}
