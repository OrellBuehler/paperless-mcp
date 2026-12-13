use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

const VERSION: u64 = 1;
const SALT: &str = "paperless-mcp/oauth-state/v1";
const AAD: &str = "paperless-mcp oauth-state v1";
const MIN_SECRET_LENGTH: usize = 16;

pub trait StateStore: Send + Sync {
    fn path(&self) -> String;
    fn read(&self) -> Result<Option<Value>, String>;
    fn write(&self, state: &Value) -> Result<(), String>;
}

pub struct FileStore {
    dir: PathBuf,
    path: PathBuf,
    key: [u8; 32],
    secured: AtomicBool,
}

fn derive_key(secret: &str) -> [u8; 32] {
    let params = scrypt::Params::new(15, 8, 1).expect("scrypt params");
    let mut key = [0u8; 32];
    scrypt::scrypt(secret.as_bytes(), SALT.as_bytes(), &params, &mut key).expect("scrypt");
    key
}

pub fn create_state_store(dir: PathBuf, secret: &str) -> Result<FileStore, String> {
    if crate::js::utf16_len(secret) < MIN_SECRET_LENGTH {
        return Err(format!(
            "MCP_OAUTH_STATE_KEY must be at least {MIN_SECRET_LENGTH} characters"
        ));
    }
    Ok(FileStore {
        path: dir.join("oauth-state.json"),
        dir,
        key: derive_key(secret),
        secured: AtomicBool::new(false),
    })
}

pub fn state_store_from_lookup(
    get: impl Fn(&str) -> Option<String>,
) -> Result<Option<FileStore>, String> {
    let secret = get("MCP_OAUTH_STATE_KEY").unwrap_or_default();
    if secret.is_empty() {
        eprintln!("OAuth state is kept in memory only; set MCP_OAUTH_STATE_KEY to keep client registrations and sign-ins across restarts");
        return Ok(None);
    }
    create_state_store(crate::config::data_dir(get), &secret).map(Some)
}

impl FileStore {
    fn secure_dir(&self) {
        if self.secured.swap(true, Ordering::SeqCst) {
            return;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            match fs::metadata(&self.dir) {
                Ok(meta) => {
                    if meta.permissions().mode() & 0o077 != 0 {
                        if let Err(e) =
                            fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700))
                        {
                            self.warn_dir(&e);
                        }
                    }
                }
                Err(e) => self.warn_dir(&e),
            }
        }
    }

    #[cfg(unix)]
    fn warn_dir(&self, e: &std::io::Error) {
        eprintln!(
            "Warning: could not restrict {} to mode 0700: {}",
            self.dir.display(),
            crate::paperless::fsutil::node_error(e, "stat", &self.dir).message
        );
    }

    fn decrypt(&self, raw: &str) -> Result<Value, String> {
        let file: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
        if file.get("v").and_then(Value::as_u64) != Some(VERSION) {
            return Err("unsupported version".into());
        }
        let field = |name: &str| -> Result<Vec<u8>, String> {
            STANDARD
                .decode(
                    file.get(name)
                        .and_then(Value::as_str)
                        .ok_or("missing field")?,
                )
                .map_err(|e| e.to_string())
        };
        let iv = field("iv")?;
        let tag = field("tag")?;
        let mut data = field("data")?;
        if iv.len() != 12 || tag.len() != 16 {
            return Err("bad iv or tag".into());
        }
        data.extend_from_slice(&tag);
        let cipher = Aes256Gcm::new_from_slice(&self.key).map_err(|e| e.to_string())?;
        let plain = cipher
            .decrypt(
                &Nonce::try_from(iv.as_slice()).map_err(|_| "bad iv or tag".to_string())?,
                Payload {
                    msg: &data,
                    aad: AAD.as_bytes(),
                },
            )
            .map_err(|e| e.to_string())?;
        serde_json::from_slice(&plain).map_err(|e| e.to_string())
    }
}

impl StateStore for FileStore {
    fn path(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }

    fn read(&self) -> Result<Option<Value>, String> {
        let raw = match fs::read(&self.path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(crate::paperless::fsutil::node_error(&e, "open", &self.path).message)
            }
        };
        match self.decrypt(&raw) {
            Ok(v) => Ok(Some(v)),
            Err(_) => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                let aside = format!("{}.bak-{now}", self.path.display());
                fs::rename(&self.path, &aside).map_err(|e| {
                    crate::paperless::fsutil::node_error(&e, "rename", &self.path).message
                })?;
                eprintln!(
                    "Warning: cannot read {} (wrong MCP_OAUTH_STATE_KEY or corrupt file); moved it to {aside} and starting with empty OAuth state",
                    self.path.display()
                );
                Ok(None)
            }
        }
    }

    fn write(&self, state: &Value) -> Result<(), String> {
        let io = |e: std::io::Error, call: &str, p: &std::path::Path| {
            crate::paperless::fsutil::node_error(&e, call, p).message
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&self.dir)
                .map_err(|e| io(e, "mkdir", &self.dir))?;
        }
        #[cfg(not(unix))]
        fs::create_dir_all(&self.dir).map_err(|e| io(e, "mkdir", &self.dir))?;
        self.secure_dir();
        let iv: [u8; 12] = rand::random();
        let cipher = Aes256Gcm::new_from_slice(&self.key).map_err(|e| e.to_string())?;
        let plain = crate::js::stringify(state);
        let mut sealed = cipher
            .encrypt(
                &Nonce::from(iv),
                Payload {
                    msg: plain.as_bytes(),
                    aad: AAD.as_bytes(),
                },
            )
            .map_err(|e| e.to_string())?;
        let tag = sealed.split_off(sealed.len() - 16);
        let body = crate::js::stringify(&json!({
            "v": VERSION,
            "alg": "aes-256-gcm",
            "kdf": "scrypt",
            "iv": STANDARD.encode(iv),
            "tag": STANDARD.encode(tag),
            "data": STANDARD.encode(sealed),
        }));
        let tmp = PathBuf::from(format!("{}.tmp", self.path.display()));
        let _ = fs::remove_file(&tmp);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp).map_err(|e| io(e, "open", &tmp))?;
        file.write_all(body.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|e| io(e, "write", &tmp))?;
        drop(file);
        fs::rename(&tmp, &self.path).map_err(|e| io(e, "rename", &tmp))?;
        #[cfg(unix)]
        if let Ok(dir) = fs::File::open(&self.dir) {
            let _ = dir.sync_all();
        }
        Ok(())
    }
}
