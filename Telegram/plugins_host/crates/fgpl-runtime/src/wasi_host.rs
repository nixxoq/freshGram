//! Minimal, hardened WASI preview1 implementation backed by in-memory [`VfsSession`].

use crate::runtime::StoreData;
use crate::vfs::{Vfs, VfsError, VfsSession};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use wasmtime::{Caller, Linker, Memory};

const ESUCCESS: i32 = 0;
const EACCES: i32 = 2;
const EBADF: i32 = 8;
const EFAULT: i32 = 21;
const EINVAL: i32 = 28;
const EISDIR: i32 = 31;
const EMFILE: i32 = 33;
const ENOENT: i32 = 44;
const ENOSYS: i32 = 52;
const ENOTDIR: i32 = 54;
const EROFS: i32 = 69;

const FILETYPE_CHARACTER_DEVICE: u8 = 2;
const FILETYPE_DIRECTORY: u8 = 3;
const FILETYPE_REGULAR_FILE: u8 = 4;

#[derive(Clone, Debug)]
enum FdKind {
    Free,
    Stdio,
    Preopen { handle: u32, name: String },
    Node { handle: u32 },
}

pub(crate) struct WasiState {
    session: VfsSession,
    fds: Vec<FdKind>,
    args: Vec<String>,
    env: Vec<String>,
    max_io_bytes: usize,
    stdin_buf: Vec<u8>,
    stdin_pos: usize,
    stdin_eof: bool,
    pub(crate) exit_code: Option<i32>,
}

impl WasiState {
    pub(crate) fn new(vfs: Arc<Vfs>, args: Vec<String>, env: Vec<String>) -> Self {
        let mut session = VfsSession::new(vfs, 512);
        let mut fds = vec![FdKind::Stdio, FdKind::Stdio, FdKind::Stdio];
        if let Ok(root) = session.open_root() {
            fds.push(FdKind::Preopen {
                handle: root,
                name: "/".to_string(),
            });
        }
        Self {
            session,
            fds,
            args,
            env,
            max_io_bytes: 1 << 20,
            stdin_buf: Vec::new(),
            stdin_pos: 0,
            stdin_eof: false,
            exit_code: None,
        }
    }

    fn alloc_fd(&mut self, handle: u32) -> Result<i32, i32> {
        for (idx, slot) in self.fds.iter_mut().enumerate().skip(3) {
            if matches!(slot, FdKind::Free) {
                *slot = FdKind::Node { handle };
                return Ok(idx as i32);
            }
        }
        if self.fds.len() >= 512 {
            let _ = self.session.close(handle);
            return Err(EMFILE);
        }
        let idx = self.fds.len() as i32;
        self.fds.push(FdKind::Node { handle });
        Ok(idx)
    }

    fn handle_of(&self, fd: i32) -> Option<u32> {
        match self.fds.get(usize::try_from(fd).ok()?)? {
            FdKind::Preopen { handle, .. } | FdKind::Node { handle } => Some(*handle),
            FdKind::Free | FdKind::Stdio => None,
        }
    }
}

fn map_vfs_err(err: VfsError) -> i32 {
    match err {
        VfsError::BadPath => EINVAL,
        VfsError::NotFound => ENOENT,
        VfsError::NotDir => ENOTDIR,
        VfsError::IsDir => EISDIR,
        VfsError::ReadOnly => EROFS,
        VfsError::TooManyHandles => EMFILE,
        VfsError::BadHandle => EBADF,
    }
}

fn guest_mem(caller: &mut Caller<'_, StoreData>) -> Option<Memory> {
    caller.get_export("memory").and_then(|e| e.into_memory())
}

fn write_u32(
    mem: &Memory,
    caller: &mut Caller<'_, StoreData>,
    ptr: i32,
    val: u32,
) -> Result<(), i32> {
    let offset = usize::try_from(ptr).map_err(|_| EFAULT)?;
    mem.write(caller, offset, &val.to_le_bytes())
        .map_err(|_| EFAULT)
}

fn write_u64(
    mem: &Memory,
    caller: &mut Caller<'_, StoreData>,
    ptr: i32,
    val: u64,
) -> Result<(), i32> {
    let offset = usize::try_from(ptr).map_err(|_| EFAULT)?;
    mem.write(caller, offset, &val.to_le_bytes())
        .map_err(|_| EFAULT)
}

fn read_u32(mem: &Memory, caller: &Caller<'_, StoreData>, ptr: i32) -> Result<u32, i32> {
    let offset = usize::try_from(ptr).map_err(|_| EFAULT)?;
    let mut buf = [0u8; 4];
    mem.read(caller, offset, &mut buf).map_err(|_| EFAULT)?;
    Ok(u32::from_le_bytes(buf))
}

fn read_bytes(
    mem: &Memory,
    caller: &Caller<'_, StoreData>,
    ptr: i32,
    len: i32,
) -> Result<Vec<u8>, i32> {
    let offset = usize::try_from(ptr).map_err(|_| EFAULT)?;
    let size = usize::try_from(len).map_err(|_| EFAULT)?;
    let mut out = vec![0u8; size];
    mem.read(caller, offset, &mut out).map_err(|_| EFAULT)?;
    Ok(out)
}

pub(crate) fn link_wasi(linker: &mut Linker<StoreData>) -> Result<(), String> {
    const M: &str = "wasi_snapshot_preview1";

    let map_err = |err: wasmtime::Error| err.to_string();

    linker
        .func_wrap(
            M,
            "args_sizes_get",
            |mut caller: Caller<'_, StoreData>, argc_ptr: i32, buf_ptr: i32| -> i32 {
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let count = caller.data().wasi.args.len() as u32;
                let bytes: u32 = caller
                    .data()
                    .wasi
                    .args
                    .iter()
                    .map(|a| a.len() as u32 + 1)
                    .sum();
                if write_u32(&mem, &mut caller, argc_ptr, count).is_err()
                    || write_u32(&mem, &mut caller, buf_ptr, bytes).is_err()
                {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "args_get",
            |mut caller: Caller<'_, StoreData>, mut argv: i32, mut buf: i32| -> i32 {
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let args = caller.data().wasi.args.clone();
                for arg in args {
                    if write_u32(&mem, &mut caller, argv, buf as u32).is_err() {
                        return EFAULT;
                    }
                    argv += 4;
                    let mut bytes = arg.into_bytes();
                    bytes.push(0);
                    if mem.write(&mut caller, buf as usize, &bytes).is_err() {
                        return EFAULT;
                    }
                    buf += bytes.len() as i32;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "environ_sizes_get",
            |mut caller: Caller<'_, StoreData>, count_ptr: i32, buf_ptr: i32| -> i32 {
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let count = caller.data().wasi.env.len() as u32;
                let bytes: u32 = caller
                    .data()
                    .wasi
                    .env
                    .iter()
                    .map(|e| e.len() as u32 + 1)
                    .sum();
                if write_u32(&mem, &mut caller, count_ptr, count).is_err()
                    || write_u32(&mem, &mut caller, buf_ptr, bytes).is_err()
                {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "environ_get",
            |mut caller: Caller<'_, StoreData>, mut envp: i32, mut buf: i32| -> i32 {
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let env = caller.data().wasi.env.clone();
                for item in env {
                    if write_u32(&mem, &mut caller, envp, buf as u32).is_err() {
                        return EFAULT;
                    }
                    envp += 4;
                    let mut bytes = item.into_bytes();
                    bytes.push(0);
                    if mem.write(&mut caller, buf as usize, &bytes).is_err() {
                        return EFAULT;
                    }
                    buf += bytes.len() as i32;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "clock_res_get",
            |mut caller: Caller<'_, StoreData>, id: i32, out_ptr: i32| -> i32 {
                if id != 0 && id != 1 {
                    return EINVAL;
                }
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                if write_u64(&mem, &mut caller, out_ptr, 1_000_000).is_err() {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "clock_time_get",
            |mut caller: Caller<'_, StoreData>, id: i32, _prec: i64, out_ptr: i32| -> i32 {
                if id != 0 && id != 1 {
                    return EINVAL;
                }
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let nanos = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0);
                if write_u64(&mem, &mut caller, out_ptr, nanos).is_err() {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "random_get",
            |mut caller: Caller<'_, StoreData>, ptr: i32, len: i32| -> i32 {
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let Ok(size) = usize::try_from(len) else {
                    return EINVAL;
                };
                if size > 65_536 {
                    return EINVAL;
                }
                let mut buf = vec![0u8; size];
                fgpl_sys::process::random_bytes(&mut buf);
                if mem.write(&mut caller, ptr as usize, &buf).is_err() {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(M, "sched_yield", || -> i32 { ESUCCESS })
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "proc_exit",
            |mut caller: Caller<'_, StoreData>, code: i32| -> Result<(), wasmtime::Error> {
                caller.data_mut().wasi.exit_code = Some(code);
                Err(wasmtime::Error::msg(format!("proc_exit({code})")))
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(M, "proc_raise", |_sig: i32| -> i32 { ENOSYS })
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "fd_prestat_get",
            |mut caller: Caller<'_, StoreData>, fd: i32, out_ptr: i32| -> i32 {
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let name_len = match usize::try_from(fd)
                    .ok()
                    .and_then(|i| caller.data().wasi.fds.get(i))
                {
                    Some(FdKind::Preopen { name, .. }) => name.len() as u32,
                    _ => return EBADF,
                };
                let mut buf = [0u8; 8];
                buf[0] = 0; // PREOPENTYPE_DIR
                buf[4..8].copy_from_slice(&name_len.to_le_bytes());
                if mem.write(&mut caller, out_ptr as usize, &buf).is_err() {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "fd_prestat_dir_name",
            |mut caller: Caller<'_, StoreData>, fd: i32, path_ptr: i32, path_len: i32| -> i32 {
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let name = match usize::try_from(fd)
                    .ok()
                    .and_then(|i| caller.data().wasi.fds.get(i))
                {
                    Some(FdKind::Preopen { name, .. }) => name.clone(),
                    _ => return EBADF,
                };
                let Ok(max_len) = usize::try_from(path_len) else {
                    return EINVAL;
                };
                if name.len() > max_len {
                    return EINVAL;
                }
                if mem
                    .write(&mut caller, path_ptr as usize, name.as_bytes())
                    .is_err()
                {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "fd_fdstat_get",
            |mut caller: Caller<'_, StoreData>, fd: i32, out_ptr: i32| -> i32 {
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let filetype = match usize::try_from(fd)
                    .ok()
                    .and_then(|i| caller.data().wasi.fds.get(i))
                {
                    Some(FdKind::Stdio) => FILETYPE_CHARACTER_DEVICE,
                    Some(FdKind::Preopen { .. }) => FILETYPE_DIRECTORY,
                    Some(FdKind::Node { handle }) => {
                        let h = *handle;
                        match caller.data().wasi.session.stat(h) {
                            Ok(st) if st.is_dir => FILETYPE_DIRECTORY,
                            Ok(_) => FILETYPE_REGULAR_FILE,
                            Err(e) => return map_vfs_err(e),
                        }
                    }
                    _ => return EBADF,
                };
                let mut buf = [0u8; 24];
                buf[0] = filetype;
                buf[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
                buf[16..24].copy_from_slice(&u64::MAX.to_le_bytes());
                if mem.write(&mut caller, out_ptr as usize, &buf).is_err() {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "fd_filestat_get",
            |mut caller: Caller<'_, StoreData>, fd: i32, out_ptr: i32| -> i32 {
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let mut buf = [0u8; 64];
                match usize::try_from(fd)
                    .ok()
                    .and_then(|i| caller.data().wasi.fds.get(i))
                {
                    Some(FdKind::Stdio) => {
                        buf[16] = FILETYPE_CHARACTER_DEVICE;
                    }
                    Some(FdKind::Preopen { handle, .. } | FdKind::Node { handle }) => {
                        let h = *handle;
                        let st = match caller.data().wasi.session.stat(h) {
                            Ok(s) => s,
                            Err(e) => return map_vfs_err(e),
                        };
                        buf[8..16].copy_from_slice(&st.ino.to_le_bytes());
                        buf[16] = if st.is_dir {
                            FILETYPE_DIRECTORY
                        } else {
                            FILETYPE_REGULAR_FILE
                        };
                        buf[24..32].copy_from_slice(&1u64.to_le_bytes());
                        buf[32..40].copy_from_slice(&st.size.to_le_bytes());
                    }
                    _ => return EBADF,
                }
                if mem.write(&mut caller, out_ptr as usize, &buf).is_err() {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "fd_close",
            |mut caller: Caller<'_, StoreData>, fd: i32| -> i32 {
                let Ok(idx) = usize::try_from(fd) else {
                    return EBADF;
                };
                if idx < 3 {
                    return ESUCCESS;
                }
                let Some(slot) = caller.data_mut().wasi.fds.get_mut(idx) else {
                    return EBADF;
                };
                match std::mem::replace(slot, FdKind::Free) {
                    FdKind::Node { handle } | FdKind::Preopen { handle, .. } => {
                        let _ = caller.data_mut().wasi.session.close(handle);
                        ESUCCESS
                    }
                    FdKind::Free | FdKind::Stdio => EBADF,
                }
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "fd_read",
            |mut caller: Caller<'_, StoreData>,
             fd: i32,
             iovs: i32,
             iovs_len: i32,
             nread_ptr: i32|
             -> i32 {
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let Ok(count) = usize::try_from(iovs_len) else {
                    return EINVAL;
                };
                if count > 1024 {
                    return EINVAL;
                }
                let max_io = caller.data().wasi.max_io_bytes;
                let mut total = 0usize;
                for i in 0..count {
                    let entry = iovs + (i as i32) * 8;
                    let Ok(buf_ptr) = read_u32(&mem, &caller, entry) else {
                        return EFAULT;
                    };
                    let Ok(buf_len) = read_u32(&mem, &caller, entry + 4) else {
                        return EFAULT;
                    };
                    let want = (buf_len as usize).min(max_io.saturating_sub(total));
                    if want == 0 {
                        continue;
                    }
                    let mut tmp = vec![0u8; want];
                    let got = if fd == 0 {
                        read_command_stdin(&mut caller, &mut tmp)
                    } else if let Some(handle) = caller.data().wasi.handle_of(fd) {
                        match caller.data_mut().wasi.session.read(handle, &mut tmp) {
                            Ok(n) => n,
                            Err(e) => return map_vfs_err(e),
                        }
                    } else {
                        return EBADF;
                    };
                    if got > 0
                        && mem
                            .write(&mut caller, buf_ptr as usize, &tmp[..got])
                            .is_err()
                    {
                        return EFAULT;
                    }
                    total += got;
                    if got < want {
                        break;
                    }
                }
                if write_u32(&mem, &mut caller, nread_ptr, total as u32).is_err() {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "fd_pread",
            |mut caller: Caller<'_, StoreData>,
             fd: i32,
             iovs: i32,
             iovs_len: i32,
             offset: i64,
             nread_ptr: i32|
             -> i32 {
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let Some(handle) = caller.data().wasi.handle_of(fd) else {
                    return EBADF;
                };
                let Ok(mut cur_off) = u64::try_from(offset) else {
                    return EINVAL;
                };
                let Ok(count) = usize::try_from(iovs_len) else {
                    return EINVAL;
                };
                if count > 1024 {
                    return EINVAL;
                }
                let max_io = caller.data().wasi.max_io_bytes;
                let mut total = 0usize;
                for i in 0..count {
                    let entry = iovs + (i as i32) * 8;
                    let Ok(buf_ptr) = read_u32(&mem, &caller, entry) else {
                        return EFAULT;
                    };
                    let Ok(buf_len) = read_u32(&mem, &caller, entry + 4) else {
                        return EFAULT;
                    };
                    let want = (buf_len as usize).min(max_io.saturating_sub(total));
                    let mut tmp = vec![0u8; want];
                    let got = match caller.data().wasi.session.pread(handle, cur_off, &mut tmp) {
                        Ok(n) => n,
                        Err(e) => return map_vfs_err(e),
                    };
                    if got > 0
                        && mem
                            .write(&mut caller, buf_ptr as usize, &tmp[..got])
                            .is_err()
                    {
                        return EFAULT;
                    }
                    cur_off = cur_off.saturating_add(got as u64);
                    total += got;
                    if got < want {
                        break;
                    }
                }
                if write_u32(&mem, &mut caller, nread_ptr, total as u32).is_err() {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "fd_write",
            |mut caller: Caller<'_, StoreData>,
             fd: i32,
             iovs: i32,
             iovs_len: i32,
             nwritten_ptr: i32|
             -> i32 {
                if fd != 1 && fd != 2 {
                    return if caller.data().wasi.handle_of(fd).is_some() {
                        EROFS
                    } else {
                        EBADF
                    };
                }
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let Ok(count) = usize::try_from(iovs_len) else {
                    return EINVAL;
                };
                if count > 1024 {
                    return EINVAL;
                }
                let mut combined = Vec::new();
                for i in 0..count {
                    let entry = iovs + (i as i32) * 8;
                    let Ok(buf_ptr) = read_u32(&mem, &caller, entry) else {
                        return EFAULT;
                    };
                    let Ok(buf_len) = read_u32(&mem, &caller, entry + 4) else {
                        return EFAULT;
                    };
                    let Ok(chunk) = read_bytes(&mem, &caller, buf_ptr as i32, buf_len as i32)
                    else {
                        return EFAULT;
                    };
                    combined.extend_from_slice(&chunk);
                }
                let written = combined.len() as u32;
                caller.data_mut().handle_stdio_output(fd, &combined);
                if write_u32(&mem, &mut caller, nwritten_ptr, written).is_err() {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "fd_seek",
            |mut caller: Caller<'_, StoreData>,
             fd: i32,
             delta: i64,
             whence: i32,
             newoffset_ptr: i32|
             -> i32 {
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let Some(handle) = caller.data().wasi.handle_of(fd) else {
                    return EBADF;
                };
                let pos = match caller
                    .data_mut()
                    .wasi
                    .session
                    .seek(handle, delta, whence as u8)
                {
                    Ok(p) => p,
                    Err(e) => return map_vfs_err(e),
                };
                if write_u64(&mem, &mut caller, newoffset_ptr, pos).is_err() {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "fd_tell",
            |mut caller: Caller<'_, StoreData>, fd: i32, out_ptr: i32| -> i32 {
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let Some(handle) = caller.data().wasi.handle_of(fd) else {
                    return EBADF;
                };
                let pos = match caller.data().wasi.session.tell(handle) {
                    Ok(p) => p,
                    Err(e) => return map_vfs_err(e),
                };
                if write_u64(&mem, &mut caller, out_ptr, pos).is_err() {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "fd_readdir",
            |mut caller: Caller<'_, StoreData>,
             fd: i32,
             buf_ptr: i32,
             buf_len: i32,
             cookie: i64,
             used_ptr: i32|
             -> i32 {
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let Some(handle) = caller.data().wasi.handle_of(fd) else {
                    return EBADF;
                };
                let entries = match caller.data().wasi.session.readdir(handle) {
                    Ok(list) => list,
                    Err(e) => return map_vfs_err(e),
                };
                let Ok(cap) = usize::try_from(buf_len) else {
                    return EINVAL;
                };
                let start = usize::try_from(cookie).unwrap_or(entries.len());
                let mut out = Vec::new();
                for (idx, entry) in entries.iter().enumerate().skip(start) {
                    let mut hdr = [0u8; 24];
                    hdr[0..8].copy_from_slice(&((idx + 1) as u64).to_le_bytes());
                    hdr[8..16].copy_from_slice(&entry.ino.to_le_bytes());
                    hdr[16..20].copy_from_slice(&(entry.name.len() as u32).to_le_bytes());
                    hdr[20] = if entry.is_dir {
                        FILETYPE_DIRECTORY
                    } else {
                        FILETYPE_REGULAR_FILE
                    };
                    let avail = cap.saturating_sub(out.len());
                    if avail == 0 {
                        break;
                    }
                    let take_hdr = avail.min(hdr.len());
                    out.extend_from_slice(&hdr[..take_hdr]);
                    let avail2 = cap.saturating_sub(out.len());
                    if avail2 == 0 {
                        break;
                    }
                    let take_name = avail2.min(entry.name.len());
                    out.extend_from_slice(&entry.name.as_bytes()[..take_name]);
                }
                if mem.write(&mut caller, buf_ptr as usize, &out).is_err()
                    || write_u32(&mem, &mut caller, used_ptr, out.len() as u32).is_err()
                {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "path_open",
            |mut caller: Caller<'_, StoreData>,
             dirfd: i32,
             _dirflags: i32,
             path_ptr: i32,
             path_len: i32,
             oflags: i32,
             _rights_base: i64,
             _rights_inheriting: i64,
             _fdflags: i32,
             opened_fd_ptr: i32|
             -> i32 {
                // Reject create/trunc flags on read-only VFS (O_CREAT = 1, O_TRUNC = 8).
                if (oflags & (1 | 8)) != 0 {
                    return EROFS;
                }
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let Some(base) = caller.data().wasi.handle_of(dirfd) else {
                    return EBADF;
                };
                let Ok(raw_path) = read_bytes(&mem, &caller, path_ptr, path_len) else {
                    return EFAULT;
                };
                let Ok(path) = std::str::from_utf8(&raw_path) else {
                    return EINVAL;
                };
                let handle = match caller.data_mut().wasi.session.open_relative(base, path) {
                    Ok(h) => h,
                    Err(e) => return map_vfs_err(e),
                };
                // If O_DIRECTORY (2) is set, verify target is a directory.
                if (oflags & 2) != 0
                    && !caller
                        .data()
                        .wasi
                        .session
                        .stat(handle)
                        .is_ok_and(|st| st.is_dir)
                {
                    let _ = caller.data_mut().wasi.session.close(handle);
                    return ENOTDIR;
                }
                let new_fd = match caller.data_mut().wasi.alloc_fd(handle) {
                    Ok(f) => f,
                    Err(e) => return e,
                };
                if write_u32(&mem, &mut caller, opened_fd_ptr, new_fd as u32).is_err() {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    linker
        .func_wrap(
            M,
            "path_filestat_get",
            |mut caller: Caller<'_, StoreData>,
             dirfd: i32,
             _flags: i32,
             path_ptr: i32,
             path_len: i32,
             out_ptr: i32|
             -> i32 {
                let Some(mem) = guest_mem(&mut caller) else {
                    return EFAULT;
                };
                let Some(base) = caller.data().wasi.handle_of(dirfd) else {
                    return EBADF;
                };
                let Ok(raw_path) = read_bytes(&mem, &caller, path_ptr, path_len) else {
                    return EFAULT;
                };
                let Ok(path) = std::str::from_utf8(&raw_path) else {
                    return EINVAL;
                };
                let st = match caller.data().wasi.session.stat_relative(base, path) {
                    Ok(s) => s,
                    Err(e) => return map_vfs_err(e),
                };
                let mut buf = [0u8; 64];
                buf[8..16].copy_from_slice(&st.ino.to_le_bytes());
                buf[16] = if st.is_dir {
                    FILETYPE_DIRECTORY
                } else {
                    FILETYPE_REGULAR_FILE
                };
                buf[24..32].copy_from_slice(&1u64.to_le_bytes());
                buf[32..40].copy_from_slice(&st.size.to_le_bytes());
                if mem.write(&mut caller, out_ptr as usize, &buf).is_err() {
                    return EFAULT;
                }
                ESUCCESS
            },
        )
        .map_err(map_err)?;

    // Remaining permitted WASI preview1 syscalls: read-only/sandbox refusals or no-ops.
    linker
        .func_wrap(M, "fd_advise", |_: i32, _: i64, _: i64, _: i32| -> i32 {
            ESUCCESS
        })
        .map_err(map_err)?;
    linker
        .func_wrap(M, "fd_allocate", |_: i32, _: i64, _: i64| -> i32 { EROFS })
        .map_err(map_err)?;
    linker
        .func_wrap(M, "fd_datasync", |_: i32| -> i32 { ESUCCESS })
        .map_err(map_err)?;
    linker
        .func_wrap(M, "fd_sync", |_: i32| -> i32 { ESUCCESS })
        .map_err(map_err)?;
    linker
        .func_wrap(M, "fd_fdstat_set_flags", |_: i32, _: i32| -> i32 { EROFS })
        .map_err(map_err)?;
    linker
        .func_wrap(M, "fd_fdstat_set_rights", |_: i32, _: i64, _: i64| -> i32 {
            ESUCCESS
        })
        .map_err(map_err)?;
    linker
        .func_wrap(M, "fd_filestat_set_size", |_: i32, _: i64| -> i32 { EROFS })
        .map_err(map_err)?;
    linker
        .func_wrap(
            M,
            "fd_filestat_set_times",
            |_: i32, _: i64, _: i64, _: i32| -> i32 { EROFS },
        )
        .map_err(map_err)?;
    linker
        .func_wrap(
            M,
            "fd_pwrite",
            |_: i32, _: i32, _: i32, _: i64, _: i32| -> i32 { EROFS },
        )
        .map_err(map_err)?;
    linker
        .func_wrap(M, "fd_renumber", |_: i32, _: i32| -> i32 { ENOSYS })
        .map_err(map_err)?;
    linker
        .func_wrap(
            M,
            "path_create_directory",
            |_: i32, _: i32, _: i32| -> i32 { EROFS },
        )
        .map_err(map_err)?;
    linker
        .func_wrap(
            M,
            "path_filestat_set_times",
            |_: i32, _: i32, _: i32, _: i32, _: i64, _: i64, _: i32| -> i32 { EROFS },
        )
        .map_err(map_err)?;
    linker
        .func_wrap(
            M,
            "path_link",
            |_: i32, _: i32, _: i32, _: i32, _: i32, _: i32, _: i32| -> i32 { EROFS },
        )
        .map_err(map_err)?;
    linker
        .func_wrap(
            M,
            "path_readlink",
            |_: i32, _: i32, _: i32, _: i32, _: i32, _: i32| -> i32 { EINVAL },
        )
        .map_err(map_err)?;
    linker
        .func_wrap(
            M,
            "path_remove_directory",
            |_: i32, _: i32, _: i32| -> i32 { EROFS },
        )
        .map_err(map_err)?;
    linker
        .func_wrap(
            M,
            "path_rename",
            |_: i32, _: i32, _: i32, _: i32, _: i32, _: i32| -> i32 { EROFS },
        )
        .map_err(map_err)?;
    linker
        .func_wrap(
            M,
            "path_symlink",
            |_: i32, _: i32, _: i32, _: i32, _: i32| -> i32 { EROFS },
        )
        .map_err(map_err)?;
    linker
        .func_wrap(M, "path_unlink_file", |_: i32, _: i32, _: i32| -> i32 {
            EROFS
        })
        .map_err(map_err)?;
    linker
        .func_wrap(M, "poll_oneoff", |_: i32, _: i32, _: i32, _: i32| -> i32 {
            ENOSYS
        })
        .map_err(map_err)?;
    linker
        .func_wrap(M, "sock_accept", |_: i32, _: i32, _: i32| -> i32 { EACCES })
        .map_err(map_err)?;
    linker
        .func_wrap(
            M,
            "sock_recv",
            |_: i32, _: i32, _: i32, _: i32, _: i32, _: i32| -> i32 { EACCES },
        )
        .map_err(map_err)?;
    linker
        .func_wrap(
            M,
            "sock_send",
            |_: i32, _: i32, _: i32, _: i32, _: i32| -> i32 { EACCES },
        )
        .map_err(map_err)?;
    linker
        .func_wrap(M, "sock_shutdown", |_: i32, _: i32| -> i32 { EACCES })
        .map_err(map_err)?;

    Ok(())
}

fn read_command_stdin(caller: &mut Caller<'_, StoreData>, out: &mut [u8]) -> usize {
    if caller.data().wasi.stdin_pos >= caller.data().wasi.stdin_buf.len() {
        if caller.data().wasi.stdin_eof {
            return 0;
        }
        match caller.data_mut().next_command_input() {
            Some(bytes) => {
                let wasi = &mut caller.data_mut().wasi;
                wasi.stdin_buf = bytes;
                wasi.stdin_pos = 0;
            }
            None => {
                caller.data_mut().wasi.stdin_eof = true;
                return 0;
            }
        }
    }
    let wasi = &mut caller.data_mut().wasi;
    let avail = wasi.stdin_buf.len().saturating_sub(wasi.stdin_pos);
    let n = avail.min(out.len());
    out[..n].copy_from_slice(&wasi.stdin_buf[wasi.stdin_pos..wasi.stdin_pos + n]);
    wasi.stdin_pos += n;
    n
}
