use crate::error::Error;
use std::io;
use std::path::Path;

fn describe(kind: io::ErrorKind, raw: Option<i32>) -> (&'static str, &'static str) {
    match (kind, raw) {
        (io::ErrorKind::NotFound, _) => ("ENOENT", "no such file or directory"),
        (io::ErrorKind::PermissionDenied, _) => ("EACCES", "permission denied"),
        (io::ErrorKind::AlreadyExists, _) => ("EEXIST", "file already exists"),
        (_, Some(21)) => ("EISDIR", "illegal operation on a directory"),
        (_, Some(20)) => ("ENOTDIR", "not a directory"),
        (_, Some(28)) => ("ENOSPC", "no space left on device"),
        (_, Some(30)) => ("EROFS", "read-only file system"),
        (_, Some(24)) => ("EMFILE", "too many open files"),
        (_, Some(36)) => ("ENAMETOOLONG", "name too long"),
        _ => ("EIO", "i/o error"),
    }
}

pub fn node_error(e: &io::Error, syscall: &str, path: &Path) -> Error {
    let (code, text) = describe(e.kind(), e.raw_os_error());
    let target = match syscall {
        "read" => String::new(),
        _ => format!(" '{}'", path.display()),
    };
    Error::new(format!("{code}: {text}, {syscall}{target}"))
}

pub async fn read_file(path: &str) -> Result<Vec<u8>, Error> {
    let p = Path::new(path);
    match tokio::fs::read(p).await {
        Ok(bytes) => Ok(bytes),
        Err(e) => {
            let syscall = if e.raw_os_error() == Some(21) {
                "read"
            } else {
                "open"
            };
            Err(node_error(&e, syscall, p))
        }
    }
}

pub async fn write_file(path: &str, bytes: &[u8]) -> Result<(), Error> {
    let p = Path::new(path);
    tokio::fs::write(p, bytes)
        .await
        .map_err(|e| node_error(&e, "open", p))
}

pub async fn open_for_upload(path: &str) -> Result<(tokio::fs::File, u64), Error> {
    let p = Path::new(path);
    let file = tokio::fs::File::open(p)
        .await
        .map_err(|e| node_error(&e, "open", p))?;
    let meta = file
        .metadata()
        .await
        .map_err(|e| node_error(&e, "read", p))?;
    if meta.is_dir() {
        return Err(Error::new("EISDIR: illegal operation on a directory, read"));
    }
    Ok((file, meta.len()))
}

pub fn file_name(path: &str, fallback: &str) -> String {
    match path.rsplit('/').next() {
        Some(name) if !name.is_empty() => name.to_string(),
        _ => fallback.to_string(),
    }
}
