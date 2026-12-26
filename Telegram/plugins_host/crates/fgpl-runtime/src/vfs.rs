use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VfsError {
    BadPath,
    NotFound,
    NotDir,
    IsDir,
    ReadOnly,
    TooManyHandles,
    BadHandle,
}

#[derive(Clone, Debug)]
enum Node {
    Dir {
        ino: u64,
        entries: BTreeMap<String, usize>,
    },
    File {
        ino: u64,
        data: Arc<[u8]>,
    },
}

/// Immutable read-only in-memory filesystem exposed to WASI guests.
#[derive(Clone, Debug)]
pub struct Vfs {
    nodes: Vec<Node>,
}

/// Builder constructing an immutable [`Vfs`].
#[derive(Default)]
pub struct VfsBuilder {
    nodes: Vec<Node>,
}

impl VfsBuilder {
    #[must_use]
    pub fn new() -> Self {
        Self {
            nodes: vec![Node::Dir {
                ino: 1,
                entries: BTreeMap::new(),
            }],
        }
    }

    pub fn add_file(&mut self, path: &str, data: Vec<u8>) -> Result<(), VfsError> {
        let parts = normalize_parts(path)?;
        if parts.is_empty() {
            return Err(VfsError::BadPath);
        }
        let mut cur = 0usize;
        for part in &parts[..parts.len() - 1] {
            cur = self.ensure_dir(cur, part)?;
        }
        let leaf = &parts[parts.len() - 1];
        let existing = match &self.nodes[cur] {
            Node::Dir { entries, .. } => entries.get(leaf).copied(),
            Node::File { .. } => return Err(VfsError::NotDir),
        };
        if let Some(existing_idx) = existing
            && matches!(self.nodes[existing_idx], Node::Dir { .. })
        {
            return Err(VfsError::IsDir);
        }
        let ino = (self.nodes.len() + 1) as u64;
        let idx = self.nodes.len();
        if let Node::Dir { entries, .. } = &mut self.nodes[cur] {
            entries.insert(leaf.clone(), idx);
        }
        self.nodes.push(Node::File {
            ino,
            data: Arc::from(data),
        });
        Ok(())
    }

    fn ensure_dir(&mut self, parent: usize, name: &str) -> Result<usize, VfsError> {
        let existing = match &self.nodes[parent] {
            Node::Dir { entries, .. } => entries.get(name).copied(),
            Node::File { .. } => return Err(VfsError::NotDir),
        };
        if let Some(idx) = existing {
            return match self.nodes[idx] {
                Node::Dir { .. } => Ok(idx),
                Node::File { .. } => Err(VfsError::NotDir),
            };
        }
        let idx = self.nodes.len();
        let ino = (idx + 1) as u64;
        self.nodes.push(Node::Dir {
            ino,
            entries: BTreeMap::new(),
        });
        if let Node::Dir { entries, .. } = &mut self.nodes[parent] {
            entries.insert(name.to_string(), idx);
        }
        Ok(idx)
    }

    #[must_use]
    pub fn finish(self) -> Arc<Vfs> {
        Arc::new(Vfs { nodes: self.nodes })
    }
}

impl Default for Vfs {
    fn default() -> Self {
        Self {
            nodes: vec![Node::Dir {
                ino: 1,
                entries: BTreeMap::new(),
            }],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stat {
    pub ino: u64,
    pub is_dir: bool,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct DirEntry {
    pub ino: u64,
    pub is_dir: bool,
    pub name: String,
}

struct OpenNode {
    node: usize,
    offset: usize,
}

/// Per-instance open handle table over an immutable [`Vfs`].
pub struct VfsSession {
    vfs: Arc<Vfs>,
    handles: HashMap<u32, OpenNode>,
    next_handle: u32,
    max_handles: usize,
}

impl VfsSession {
    #[must_use]
    pub fn new(vfs: Arc<Vfs>, max_handles: usize) -> Self {
        Self {
            vfs,
            handles: HashMap::new(),
            next_handle: 1,
            max_handles,
        }
    }

    pub fn open_root(&mut self) -> Result<u32, VfsError> {
        self.allocate(0)
    }

    pub fn open_relative(&mut self, base: u32, path: &str) -> Result<u32, VfsError> {
        let node = self.resolve(base, path)?;
        self.allocate(node)
    }

    pub fn stat_relative(&self, base: u32, path: &str) -> Result<Stat, VfsError> {
        let node = self.resolve(base, path)?;
        Ok(self.stat_node(node))
    }

    pub fn stat(&self, handle: u32) -> Result<Stat, VfsError> {
        let open = self.handles.get(&handle).ok_or(VfsError::BadHandle)?;
        Ok(self.stat_node(open.node))
    }

    pub fn read(&mut self, handle: u32, out: &mut [u8]) -> Result<usize, VfsError> {
        let open = self.handles.get_mut(&handle).ok_or(VfsError::BadHandle)?;
        let Node::File { data, .. } = &self.vfs.nodes[open.node] else {
            return Err(VfsError::IsDir);
        };
        let avail = data.len().saturating_sub(open.offset);
        let n = avail.min(out.len());
        out[..n].copy_from_slice(&data[open.offset..open.offset + n]);
        open.offset += n;
        Ok(n)
    }

    pub fn pread(&self, handle: u32, offset: u64, out: &mut [u8]) -> Result<usize, VfsError> {
        let open = self.handles.get(&handle).ok_or(VfsError::BadHandle)?;
        let Node::File { data, .. } = &self.vfs.nodes[open.node] else {
            return Err(VfsError::IsDir);
        };
        let off = usize::try_from(offset).unwrap_or(usize::MAX);
        let avail = data.len().saturating_sub(off);
        let n = avail.min(out.len());
        if n > 0 {
            out[..n].copy_from_slice(&data[off..off + n]);
        }
        Ok(n)
    }

    pub fn seek(&mut self, handle: u32, delta: i64, whence: u8) -> Result<u64, VfsError> {
        let open = self.handles.get_mut(&handle).ok_or(VfsError::BadHandle)?;
        let len = match &self.vfs.nodes[open.node] {
            Node::File { data, .. } => data.len() as i64,
            Node::Dir { .. } => return Err(VfsError::IsDir),
        };
        let base = match whence {
            0 => 0i64,
            1 => open.offset as i64,
            2 => len,
            _ => return Err(VfsError::BadPath),
        };
        let next = base.checked_add(delta).ok_or(VfsError::BadPath)?;
        if next < 0 {
            return Err(VfsError::BadPath);
        }
        open.offset = next as usize;
        Ok(open.offset as u64)
    }

    pub fn tell(&self, handle: u32) -> Result<u64, VfsError> {
        let open = self.handles.get(&handle).ok_or(VfsError::BadHandle)?;
        Ok(open.offset as u64)
    }

    pub fn readdir(&self, handle: u32) -> Result<Vec<DirEntry>, VfsError> {
        let open = self.handles.get(&handle).ok_or(VfsError::BadHandle)?;
        let Node::Dir { entries, .. } = &self.vfs.nodes[open.node] else {
            return Err(VfsError::NotDir);
        };
        let mut list = Vec::with_capacity(entries.len());
        for (name, &child_idx) in entries {
            let st = self.stat_node(child_idx);
            list.push(DirEntry {
                ino: st.ino,
                is_dir: st.is_dir,
                name: name.clone(),
            });
        }
        Ok(list)
    }

    pub fn close(&mut self, handle: u32) -> Result<(), VfsError> {
        self.handles
            .remove(&handle)
            .map(|_| ())
            .ok_or(VfsError::BadHandle)
    }

    fn allocate(&mut self, node: usize) -> Result<u32, VfsError> {
        if self.handles.len() >= self.max_handles {
            return Err(VfsError::TooManyHandles);
        }
        let id = self.next_handle;
        self.next_handle = self.next_handle.wrapping_add(1).max(1);
        self.handles.insert(id, OpenNode { node, offset: 0 });
        Ok(id)
    }

    fn resolve(&self, base: u32, path: &str) -> Result<usize, VfsError> {
        let open = self.handles.get(&base).ok_or(VfsError::BadHandle)?;
        let mut cur = open.node;
        let parts = normalize_parts(path)?;
        for part in parts {
            match &self.vfs.nodes[cur] {
                Node::Dir { entries, .. } => {
                    cur = *entries.get(&part).ok_or(VfsError::NotFound)?;
                }
                Node::File { .. } => return Err(VfsError::NotDir),
            }
        }
        Ok(cur)
    }

    fn stat_node(&self, idx: usize) -> Stat {
        match &self.vfs.nodes[idx] {
            Node::Dir { ino, .. } => Stat {
                ino: *ino,
                is_dir: true,
                size: 0,
            },
            Node::File { ino, data } => Stat {
                ino: *ino,
                is_dir: false,
                size: data.len() as u64,
            },
        }
    }
}

fn normalize_parts(path: &str) -> Result<Vec<String>, VfsError> {
    if path.contains('\0') {
        return Err(VfsError::BadPath);
    }
    let mut parts = Vec::new();
    for raw in path.split('/') {
        if raw.is_empty() || raw == "." {
            continue;
        }
        if raw == ".." {
            return Err(VfsError::BadPath);
        }
        parts.push(raw.to_string());
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_reads_virtual_files() {
        let mut builder = VfsBuilder::new();
        builder
            .add_file("app/main.py", b"print(1)".to_vec())
            .unwrap();
        let vfs = builder.finish();
        let mut session = VfsSession::new(vfs, 16);
        let root = session.open_root().unwrap();
        assert_eq!(
            session.open_relative(root, "../etc/passwd"),
            Err(VfsError::BadPath)
        );
        let fh = session.open_relative(root, "app/main.py").unwrap();
        let mut buf = [0u8; 16];
        let n = session.read(fh, &mut buf).unwrap();
        assert_eq!(&buf[..n], b"print(1)");
    }
}
