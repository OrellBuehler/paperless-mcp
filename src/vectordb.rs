use crate::error::{Error, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Mutex, Once};

static REGISTER: Once = Once::new();

fn register_vec_extension() {
    REGISTER.call_once(|| unsafe {
        rusqlite::ffi::sqlite3_auto_extension(Some(std::mem::transmute::<
            *const (),
            unsafe extern "C" fn(
                *mut rusqlite::ffi::sqlite3,
                *mut *mut std::os::raw::c_char,
                *const rusqlite::ffi::sqlite3_api_routines,
            ) -> std::os::raw::c_int,
        >(
            sqlite_vec::sqlite3_vec_init as *const ()
        )));
    });
}

pub struct SearchResult {
    pub id: i64,
    pub title: String,
    pub distance: f64,
}

pub struct VectorStore {
    dir: PathBuf,
    dimensions: i64,
    db: Mutex<Option<Connection>>,
}

fn sqlite(e: rusqlite::Error) -> Error {
    let message = match &e {
        rusqlite::Error::SqliteFailure(_, Some(m)) => m.clone(),
        rusqlite::Error::SqliteFailure(f, None) => f.to_string(),
        other => other.to_string(),
    };
    Error::named("SqliteError", message)
}

fn blob(embedding: &[f64]) -> Vec<u8> {
    embedding
        .iter()
        .flat_map(|v| (*v as f32).to_le_bytes())
        .collect()
}

impl VectorStore {
    pub fn new(dir: PathBuf, dimensions: i64) -> Self {
        Self {
            dir,
            dimensions,
            db: Mutex::new(None),
        }
    }

    pub fn db_path(&self) -> PathBuf {
        self.dir.join("vectors.db")
    }

    fn open(&self) -> Result<Connection> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| crate::paperless::fsutil::node_error(&e, "mkdir", &self.dir))?;
        register_vec_extension();
        let db = Connection::open(self.db_path()).map_err(sqlite)?;
        let dims = self.dimensions;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS documents (
              id INTEGER PRIMARY KEY,
              title TEXT,
              content_hash TEXT,
              updated_at TEXT
            );
            CREATE TABLE IF NOT EXISTS sync_state (
              key TEXT PRIMARY KEY,
              value TEXT
            );",
        )
        .map_err(sqlite)?;
        let stored: Option<String> = db
            .query_row(
                "SELECT value FROM sync_state WHERE key = 'embedding_dimensions'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(sqlite)?;
        let stored_dims = stored.as_deref().and_then(crate::config::parse_int);
        if let Some(value) = &stored {
            if stored_dims != Some(dims) {
                db.execute_batch("DROP TABLE IF EXISTS vec_documents; DELETE FROM documents;")
                    .map_err(sqlite)?;
                db.execute(
                    "DELETE FROM sync_state WHERE key = 'embedding_dimensions'",
                    [],
                )
                .map_err(sqlite)?;
                eprintln!(
                    "Embedding dimensions changed from {value} to {dims}. Vector index has been reset. Run sync_embeddings to re-index."
                );
            }
        }
        db.execute_batch(&format!(
            "CREATE VIRTUAL TABLE IF NOT EXISTS vec_documents USING vec0(
              embedding float[{dims}]
            )"
        ))
        .map_err(sqlite)?;
        if stored.is_none() || stored_dims != Some(dims) {
            db.execute(
                "INSERT OR REPLACE INTO sync_state (key, value) VALUES ('embedding_dimensions', ?)",
                params![dims.to_string()],
            )
            .map_err(sqlite)?;
        }
        Ok(db)
    }

    fn with<T>(&self, f: impl FnOnce(&mut Connection) -> rusqlite::Result<T>) -> Result<T> {
        let mut guard = self.db.lock().unwrap();
        if guard.is_none() {
            *guard = Some(self.open()?);
        }
        f(guard.as_mut().unwrap()).map_err(sqlite)
    }

    pub fn init(&self) -> Result<()> {
        self.with(|_| Ok(()))
    }

    pub fn upsert_document(
        &self,
        id: i64,
        title: &str,
        content_hash: &str,
        embedding: &[f64],
    ) -> Result<()> {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let buf = blob(embedding);
        self.with(|db| {
            let tx = db.transaction()?;
            let existing: Option<String> = tx
                .query_row(
                    "SELECT content_hash FROM documents WHERE id = ?",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?;
            if existing.is_some() {
                tx.execute(
                    "UPDATE documents SET title = ?, content_hash = ?, updated_at = ? WHERE id = ?",
                    params![title, content_hash, now, id],
                )?;
                tx.execute(
                    "UPDATE vec_documents SET embedding = ? WHERE rowid = ?",
                    params![buf, id],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO documents (id, title, content_hash, updated_at) VALUES (?, ?, ?, ?)",
                    params![id, title, content_hash, now],
                )?;
                tx.execute(
                    "INSERT INTO vec_documents (rowid, embedding) VALUES (?, ?)",
                    params![id, buf],
                )?;
            }
            tx.commit()
        })
    }

    pub fn remove_document(&self, id: i64) -> Result<()> {
        self.with(|db| {
            let tx = db.transaction()?;
            tx.execute("DELETE FROM documents WHERE id = ?", params![id])?;
            tx.execute("DELETE FROM vec_documents WHERE rowid = ?", params![id])?;
            tx.commit()
        })
    }

    pub fn search_similar(&self, embedding: &[f64], limit: f64) -> Result<Vec<SearchResult>> {
        let buf = blob(embedding);
        self.with(|db| {
            let mut stmt = db.prepare(
                "SELECT v.rowid as id, d.title, v.distance
                 FROM vec_documents v
                 JOIN documents d ON d.id = v.rowid
                 WHERE v.embedding MATCH ? AND k = ?
                 ORDER BY v.distance",
            )?;
            let map = |r: &rusqlite::Row| {
                Ok(SearchResult {
                    id: r.get(0)?,
                    title: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    distance: r.get(2)?,
                })
            };
            let rows = if limit.fract() == 0.0 {
                stmt.query_map(params![buf, limit as i64], map)?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            } else {
                stmt.query_map(params![buf, limit], map)?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            };
            Ok(rows)
        })
    }

    pub fn indexed_doc_ids(&self) -> Result<Vec<i64>> {
        self.with(|db| {
            let mut stmt = db.prepare("SELECT id FROM documents")?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            rows.collect()
        })
    }

    pub fn document_hash(&self, id: i64) -> Result<Option<String>> {
        self.with(|db| {
            db.query_row(
                "SELECT content_hash FROM documents WHERE id = ?",
                params![id],
                |r| r.get(0),
            )
            .optional()
        })
    }

    pub fn sync_state(&self, key: &str) -> Result<Option<String>> {
        self.with(|db| {
            db.query_row(
                "SELECT value FROM sync_state WHERE key = ?",
                params![key],
                |r| r.get(0),
            )
            .optional()
        })
    }

    pub fn set_sync_state(&self, key: &str, value: &str) -> Result<()> {
        self.with(|db| {
            db.execute(
                "INSERT OR REPLACE INTO sync_state (key, value) VALUES (?, ?)",
                params![key, value],
            )
            .map(|_| ())
        })
    }

    pub fn stats(&self) -> Result<Value> {
        let count: i64 =
            self.with(|db| db.query_row("SELECT COUNT(*) as c FROM documents", [], |r| r.get(0)))?;
        Ok(json!({
            "indexed_documents": count,
            "db_path": self.db_path().to_string_lossy(),
        }))
    }
}
