//! Safe plugin folder filesystem operations blocking path traversal and symlink escapes.

use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderEntry {
    pub name: String,
    pub dir: bool,
    pub size: i64,
    pub modified: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderList {
    pub entries: Vec<FolderEntry>,
    pub more: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderError {
    Invalid,
    Denied,
    NotFound,
    Exists,
    TooLarge,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteMode {
    Replace,
    Create,
    Append,
}

/// Validates that `candidate` is not equal to, inside, or an ancestor of any private app folder.
#[must_use]
pub fn folder_allowed(candidate: &Path, private_folders: &[PathBuf]) -> bool {
    let Ok(canon) = fs::canonicalize(candidate) else {
        return false;
    };
    if !canon.is_dir() {
        return false;
    }
    for private in private_folders {
        if let Ok(p) = fs::canonicalize(private)
            && (canon.starts_with(&p) || p.starts_with(&canon))
        {
            return false;
        }
    }
    true
}

fn resolve_safe(root: &Path, rel: &str, must_exist: bool) -> Result<PathBuf, FolderError> {
    if rel.contains('\0') || rel.starts_with('/') || rel.starts_with('\\') {
        return Err(FolderError::Invalid);
    }
    let root_canon = fs::canonicalize(root).map_err(|_| FolderError::NotFound)?;
    let mut current = root_canon.clone();
    for component in Path::new(rel).components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => {
                let next = current.join(part);
                if let Ok(meta) = fs::symlink_metadata(&next) {
                    if meta.file_type().is_symlink() {
                        return Err(FolderError::Denied);
                    }
                } else if must_exist {
                    return Err(FolderError::NotFound);
                }
                current = next;
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(FolderError::Invalid);
            }
        }
    }
    if must_exist {
        let canon = fs::canonicalize(&current).map_err(|_| FolderError::NotFound)?;
        if !canon.starts_with(&root_canon) {
            return Err(FolderError::Denied);
        }
    }
    Ok(current)
}

pub fn list(
    root: &Path,
    rel: &str,
    offset: usize,
    limit: usize,
) -> Result<FolderList, FolderError> {
    let target = resolve_safe(root, rel, true)?;
    let read_dir = fs::read_dir(&target).map_err(|_| FolderError::NotFound)?;
    let mut all = Vec::new();
    for item in read_dir.flatten() {
        let Ok(meta) = fs::symlink_metadata(item.path()) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        all.push(FolderEntry {
            name: item.file_name().to_string_lossy().into_owned(),
            dir: meta.is_dir(),
            size: if meta.is_file() { meta.len() as i64 } else { 0 },
            modified,
        });
    }
    all.sort_by(|a, b| a.name.cmp(&b.name));
    let total = all.len();
    let start = offset.min(total);
    let end = start.saturating_add(limit).min(total);
    Ok(FolderList {
        entries: all[start..end].to_vec(),
        more: end < total,
    })
}

pub fn stat(root: &Path, rel: &str) -> Result<FolderEntry, FolderError> {
    let target = resolve_safe(root, rel, true)?;
    let meta = fs::symlink_metadata(&target).map_err(|_| FolderError::NotFound)?;
    if meta.file_type().is_symlink() {
        return Err(FolderError::Denied);
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    Ok(FolderEntry {
        name: target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        dir: meta.is_dir(),
        size: if meta.is_file() { meta.len() as i64 } else { 0 },
        modified,
    })
}

pub fn read(root: &Path, rel: &str, offset: u64, max_len: usize) -> Result<Vec<u8>, FolderError> {
    let target = resolve_safe(root, rel, true)?;
    let meta = fs::symlink_metadata(&target).map_err(|_| FolderError::NotFound)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(FolderError::Invalid);
    }
    let mut file = fs::File::open(&target).map_err(|_| FolderError::Failed)?;
    file.seek(SeekFrom::Start(offset))
        .map_err(|_| FolderError::Failed)?;
    let mut buf = Vec::new();
    file.take(max_len as u64)
        .read_to_end(&mut buf)
        .map_err(|_| FolderError::Failed)?;
    Ok(buf)
}

pub fn write(root: &Path, rel: &str, data: &[u8], mode: WriteMode) -> Result<(), FolderError> {
    let target = resolve_safe(root, rel, false)?;
    if let Ok(meta) = fs::symlink_metadata(&target)
        && meta.file_type().is_symlink()
    {
        return Err(FolderError::Denied);
    }
    let mut opts = fs::OpenOptions::new();
    match mode {
        WriteMode::Replace => {
            opts.write(true).create(true).truncate(true);
        }
        WriteMode::Create => {
            opts.write(true).create_new(true);
        }
        WriteMode::Append => {
            opts.write(true).create(true).append(true);
        }
    }
    let mut file = opts.open(&target).map_err(|err| match err.kind() {
        std::io::ErrorKind::AlreadyExists => FolderError::Exists,
        std::io::ErrorKind::NotFound => FolderError::NotFound,
        _ => FolderError::Failed,
    })?;
    file.write_all(data).map_err(|_| FolderError::Failed)
}

pub fn mkdir(root: &Path, rel: &str) -> Result<(), FolderError> {
    let target = resolve_safe(root, rel, false)?;
    fs::create_dir(&target).map_err(|err| match err.kind() {
        std::io::ErrorKind::AlreadyExists => FolderError::Exists,
        std::io::ErrorKind::NotFound => FolderError::NotFound,
        _ => FolderError::Failed,
    })
}

pub fn remove(root: &Path, rel: &str) -> Result<(), FolderError> {
    if rel.is_empty() {
        return Err(FolderError::Invalid);
    }
    let target = resolve_safe(root, rel, true)?;
    let meta = fs::symlink_metadata(&target).map_err(|_| FolderError::NotFound)?;
    if meta.is_dir() {
        fs::remove_dir(&target).map_err(|_| FolderError::Failed)
    } else {
        fs::remove_file(&target).map_err(|_| FolderError::Failed)
    }
}

pub fn rename(root: &Path, from: &str, to: &str) -> Result<(), FolderError> {
    let src = resolve_safe(root, from, true)?;
    let dst = resolve_safe(root, to, false)?;
    fs::rename(src, dst).map_err(|_| FolderError::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal_and_reads_writes() {
        let dir = std::env::temp_dir().join(format!("fgpl_folder_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        assert_eq!(
            read(&dir, "../etc/passwd", 0, 64),
            Err(FolderError::Invalid)
        );
        write(&dir, "note.txt", b"hello", WriteMode::Create).unwrap();
        assert_eq!(
            write(&dir, "note.txt", b"dup", WriteMode::Create),
            Err(FolderError::Exists)
        );
        assert_eq!(read(&dir, "note.txt", 0, 64).unwrap(), b"hello");
        let listing = list(&dir, "", 0, 10).unwrap();
        assert_eq!(listing.entries.len(), 1);
        assert_eq!(listing.entries[0].name, "note.txt");
        remove(&dir, "note.txt").unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
