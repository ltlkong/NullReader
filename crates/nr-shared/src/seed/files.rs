//! Seed files read from a directory.

use std::path::Path;

use super::Docs;

/// The text of the file at `path`; `None` when there is no such file.
///
/// # Errors
/// A message naming the file and why, when it is there but cannot be read.
pub fn read_file(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

/// A set's directory read: each of its files by its name, with its text.
///
/// # Errors
/// A message naming the directory and why, when it is not there or cannot be listed, a file's name
/// is not UTF-8, or a file cannot be read.
pub fn read_dir(dir: &Path) -> Result<Docs, String> {
    if !dir.is_dir() {
        return Err(format!("seed directory {} is not there", dir.display()));
    }
    let cannot = |e: std::io::Error| format!("cannot read {}: {e}", dir.display());
    let mut docs = Docs::new();
    for entry in std::fs::read_dir(dir).map_err(cannot)? {
        let path = entry.map_err(cannot)?.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            return Err(format!("{}: a file's name is not UTF-8", dir.display()));
        };
        if name.starts_with('.') {
            continue;
        }
        if let Some(text) = read_file(&path)? {
            docs.insert(name.to_string(), text);
        }
    }
    Ok(docs)
}
