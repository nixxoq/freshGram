use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Platform IPC/file handle: file descriptor on Unix, `HANDLE` cast to `isize` on Windows.
pub type Handle = isize;
pub const NO_HANDLE: Handle = -1;

#[cfg(windows)]
pub const HOST_FILE_NAME: &str = "fgpl_plugin_host.exe";
#[cfg(not(windows))]
pub const HOST_FILE_NAME: &str = "fgpl_plugin_host";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub cpu_ms: u64,
    pub rss_bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExitInfo {
    pub signaled: bool,
    pub signal: i32,
    pub code: i32,
}

#[derive(Clone, Debug)]
pub struct SpawnSpec {
    pub path: String,
    pub executable: Handle,
    pub arguments: Vec<String>,
    pub address_space_mb: i32,
    pub cpu_seconds: i32,
    pub send_timeout_ms: i32,
    pub sandboxed: bool,
}

impl Default for SpawnSpec {
    fn default() -> Self {
        Self {
            path: String::new(),
            executable: NO_HANDLE,
            arguments: Vec::new(),
            address_space_mb: 0,
            cpu_seconds: 0,
            send_timeout_ms: 0,
            sandboxed: true,
        }
    }
}

#[must_use]
pub fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

#[must_use]
pub fn sha256_sri(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let digest = sha256_bytes(bytes);
    let mut out = String::from("sha256-");
    let mut i = 0;
    while i < digest.len() {
        let b0 = usize::from(digest[i]);
        let b1 = digest.get(i + 1).copied().map(usize::from);
        let b2 = digest.get(i + 2).copied().map(usize::from);
        out.push(char::from(TABLE[b0 >> 2]));
        out.push(char::from(
            TABLE[((b0 & 0x03) << 4) | (b1.unwrap_or(0) >> 4)],
        ));
        out.push(match b1 {
            Some(v1) => char::from(TABLE[((v1 & 0x0f) << 2) | (b2.unwrap_or(0) >> 6)]),
            None => '=',
        });
        out.push(match b2 {
            Some(v2) => char::from(TABLE[v2 & 0x3f]),
            None => '=',
        });
        i += 3;
    }
    out
}

#[must_use]
pub fn sha256_matches(bytes: &[u8], expected: &str) -> bool {
    if expected.starts_with("sha256-") {
        return sha256_sri(bytes) == expected;
    }
    sha256_hex(bytes) == expected
}

#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = sha256_bytes(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[must_use]
pub fn process_id() -> i32 {
    std::process::id() as i32
}

pub fn random_bytes(out: &mut [u8]) {
    #[cfg(target_os = "linux")]
    {
        let mut pos = 0;
        while pos < out.len() {
            // SAFETY: `getrandom` writes directly into the valid slice `out[pos..]`.
            let n = unsafe {
                libc::getrandom(
                    out.as_mut_ptr().add(pos).cast::<libc::c_void>(),
                    out.len() - pos,
                    0,
                )
            };
            if n > 0 {
                pos += n as usize;
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn arc4random_buf(buf: *mut libc::c_void, nbytes: libc::size_t);
        }
        // SAFETY: `arc4random_buf` fills the provided byte buffer completely.
        unsafe {
            arc4random_buf(out.as_mut_ptr().cast(), out.len());
        }
    }
    #[cfg(windows)]
    {
        // BCryptGenRandom via system PRNG; fallback to SystemFunction036 (RtlGenRandom).
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn SystemFunction036(buf: *mut u8, len: u32) -> u8;
        }
        for chunk in out.chunks_mut(u32::MAX as usize) {
            // SAFETY: `SystemFunction036` writes `chunk.len()` random bytes into `chunk`.
            unsafe {
                SystemFunction036(chunk.as_mut_ptr(), chunk.len() as u32);
            }
        }
    }
}

#[must_use]
pub fn write_durable(file: &Path, bytes: &[u8]) -> bool {
    let Ok(mut f) = fs::File::create(file) else {
        return false;
    };
    if f.write_all(bytes).is_err() {
        return false;
    }
    f.sync_all().is_ok()
}

pub fn sync_directory(directory: &Path) {
    #[cfg(unix)]
    if let Ok(f) = fs::File::open(directory) {
        let _ = f.sync_all();
    }
    #[cfg(not(unix))]
    let _ = directory;
}

pub fn replace_file_atomic(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        fs::rename(from, to)
    }
    #[cfg(windows)]
    {
        for _ in 0..8 {
            match fs::rename(from, to) {
                Ok(()) => return Ok(()),
                Err(_) => {
                    let _ = fs::remove_file(to);
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }
        }
        fs::rename(from, to)
    }
}

pub fn make_executable(file: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(file) {
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o755);
            let _ = fs::set_permissions(file, perms);
        }
    }
    #[cfg(not(unix))]
    let _ = file;
}

#[must_use]
pub fn set_current(root: &Path, name: &str) -> bool {
    let link = root.join("current");
    let _ = fs::remove_file(&link);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(name, &link).is_ok()
    }
    #[cfg(windows)]
    {
        write_durable(&link, name.as_bytes())
    }
}

#[must_use]
pub fn resolve_current(root: &Path) -> PathBuf {
    let link = root.join("current");
    #[cfg(unix)]
    {
        fs::read_link(&link)
            .map(|rel| root.join(rel))
            .unwrap_or_default()
    }
    #[cfg(windows)]
    {
        fs::read_to_string(&link)
            .map(|name| root.join(name.trim()))
            .unwrap_or_default()
    }
}

#[must_use]
pub fn sandbox_violation_signal() -> i32 {
    #[cfg(target_os = "linux")]
    {
        libc::SIGSYS
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

pub fn close_channel(channel: Handle) {
    if channel < 0 {
        return;
    }
    #[cfg(unix)]
    // SAFETY: closing a valid descriptor owned by the caller.
    unsafe {
        libc::close(channel as libc::c_int);
    }
    #[cfg(windows)]
    // SAFETY: closing a valid Win32 handle owned by the caller.
    unsafe {
        windows_sys::Win32::Foundation::CloseHandle(
            channel as windows_sys::Win32::Foundation::HANDLE,
        );
    }
}

pub fn close_executable(handle: Handle) {
    close_channel(handle);
}

pub fn seal_executable(path: &str, expected_hash: &str) -> Result<Handle, String> {
    const MAX_EXEC_BYTES: u64 = 256 << 20;
    let meta = fs::symlink_metadata(path).map_err(|err| format!("cannot open the host: {err}"))?;
    if !meta.file_type().is_file() || meta.len() == 0 || meta.len() > MAX_EXEC_BYTES {
        return Err("the host is not a regular file of a sane size".to_string());
    }
    let data = fs::read(path).map_err(|_| "cannot read the host".to_string())?;
    if !sha256_matches(&data, expected_hash) {
        return Err("the host does not match the signed runtime index".to_string());
    }

    #[cfg(target_os = "linux")]
    {
        use std::ffi::CString;
        let c_path = CString::new(path).map_err(|_| "invalid path".to_string())?;
        // SAFETY: opening host executable read-only without following symlinks.
        let file = unsafe {
            libc::open(
                c_path.as_ptr(),
                libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            )
        };
        if file < 0 {
            return Err(format!(
                "cannot open the host: {}",
                io::Error::last_os_error()
            ));
        }
        let noexec_blocked = fs::read_to_string("/proc/sys/vm/memfd_noexec")
            .ok()
            .is_some_and(|s| s.trim() == "2");
        if noexec_blocked {
            return Ok(file as Handle);
        }
        const MFD_EXEC: libc::c_uint = 0x0010;
        // SAFETY: creating an anonymous sealable memfd for tamper-proof execution.
        let mut sealed = unsafe {
            libc::memfd_create(
                c"fgpl_plugin_host".as_ptr(),
                libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING | MFD_EXEC,
            )
        };
        if sealed < 0 && io::Error::last_os_error().raw_os_error() == Some(libc::EINVAL) {
            // SAFETY: retry without `MFD_EXEC` on older kernels.
            sealed = unsafe {
                libc::memfd_create(
                    c"fgpl_plugin_host".as_ptr(),
                    libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
                )
            };
        }
        if sealed < 0 {
            return Ok(file as Handle);
        }
        let mut offset = 0usize;
        let mut write_ok = true;
        while offset < data.len() {
            // SAFETY: writing `data[offset..]` into `sealed`.
            let n = unsafe {
                libc::write(
                    sealed,
                    data.as_ptr().add(offset).cast::<libc::c_void>(),
                    data.len() - offset,
                )
            };
            if n < 0 {
                if io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                write_ok = false;
                break;
            }
            if n == 0 {
                write_ok = false;
                break;
            }
            offset += n as usize;
        }
        let seals =
            libc::F_SEAL_SEAL | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_WRITE;
        // SAFETY: applying immutable seals on the memfd descriptor.
        let sealed_ok = write_ok && unsafe { libc::fcntl(sealed, libc::F_ADD_SEALS, seals) == 0 };
        if !sealed_ok {
            // SAFETY: closing failed memfd.
            unsafe {
                libc::close(sealed);
            }
            return Ok(file as Handle);
        }
        // SAFETY: closing original file fd now that sealed memfd holds the verified copy.
        unsafe {
            libc::close(file);
        }
        Ok(sealed as Handle)
    }

    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        let c_path = CString::new(path).map_err(|_| "invalid path".to_string())?;
        // SAFETY: opening verified executable read-only with O_CLOEXEC | O_NOFOLLOW.
        let file = unsafe {
            libc::open(
                c_path.as_ptr(),
                libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            )
        };
        if file < 0 {
            return Err(format!(
                "cannot open the host: {}",
                io::Error::last_os_error()
            ));
        }
        Ok(file as Handle)
    }

    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_SHARE_READ, OPEN_EXISTING,
        };
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: opening verified executable with read-only sharing to prevent in-place writes.
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_GENERIC_READ,
                FILE_SHARE_READ,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err("cannot hold the host executable".to_string());
        }
        Ok(handle as Handle)
    }
}

#[must_use]
pub fn process_usage(pid: i32) -> Usage {
    if pid <= 0 {
        return Usage::default();
    }
    #[cfg(target_os = "linux")]
    {
        let mut usage = Usage::default();
        if let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat"))
            && let Some(rparen) = stat.rfind(')')
        {
            let fields: Vec<&str> = stat[rparen + 1..].split_whitespace().collect();
            if fields.len() > 21 {
                let utime: u64 = fields[11].parse().unwrap_or(0);
                let stime: u64 = fields[12].parse().unwrap_or(0);
                let rss_pages: u64 = fields[21].parse().unwrap_or(0);
                // SAFETY: `sysconf` queries constant kernel ticks/page size.
                let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) }.max(1) as u64;
                // SAFETY: `sysconf` queries page size.
                let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64;
                usage.cpu_ms = (utime + stime).saturating_mul(1000) / ticks;
                usage.rss_bytes = rss_pages.saturating_mul(page_size);
            }
        }
        usage
    }
    #[cfg(target_os = "macos")]
    {
        let _ = pid;
        Usage::default()
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
        use windows_sys::Win32::System::ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows_sys::Win32::System::Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        let mut usage = Usage::default();
        // SAFETY: querying limited info on child PID.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid as u32) };
        if handle.is_null() {
            return usage;
        }
        // SAFETY: POD Win32 struct zero-init.
        let mut mem: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
        mem.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        // SAFETY: `handle` is valid and `mem` is sized properly.
        if unsafe { K32GetProcessMemoryInfo(handle, &mut mem, mem.cb) } != 0 {
            usage.rss_bytes = mem.WorkingSetSize as u64;
        }
        let mut create = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut exit = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut kernel = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut user = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        // SAFETY: `handle` is valid and filetime pointers are stack locals.
        if unsafe { GetProcessTimes(handle, &mut create, &mut exit, &mut kernel, &mut user) } != 0 {
            let to_u64 =
                |ft: FILETIME| (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
            usage.cpu_ms = (to_u64(kernel) + to_u64(user)) / 10_000;
        }
        // SAFETY: closing opened process handle.
        unsafe {
            CloseHandle(handle);
        }
        usage
    }
}

/// Live sandboxed host child process.
pub struct Child {
    #[cfg(unix)]
    pid: libc::pid_t,
    #[cfg(windows)]
    process: windows_sys::Win32::Foundation::HANDLE,
    #[cfg(windows)]
    job: windows_sys::Win32::Foundation::HANDLE,
    #[cfg(windows)]
    pid: i32,
}

// SAFETY: `Child` owns its OS process/job handles exclusively; sending across threads is sound.
unsafe impl Send for Child {}

impl Child {
    pub fn spawn(spec: &SpawnSpec) -> Result<(Self, Handle), String> {
        #[cfg(unix)]
        {
            Self::spawn_unix(spec)
        }
        #[cfg(windows)]
        {
            Self::spawn_windows(spec)
        }
    }

    #[cfg(unix)]
    fn spawn_unix(spec: &SpawnSpec) -> Result<(Self, Handle), String> {
        use std::ffi::CString;

        const HOST_FD: libc::c_int = 3;
        let mut pair = [0 as libc::c_int; 2];
        #[cfg(target_os = "linux")]
        // SAFETY: creating a Unix domain socketpair with CLOEXEC.
        let rc = unsafe {
            libc::socketpair(
                libc::AF_UNIX,
                libc::SOCK_STREAM | libc::SOCK_CLOEXEC,
                0,
                pair.as_mut_ptr(),
            )
        };
        #[cfg(not(target_os = "linux"))]
        // SAFETY: creating a Unix domain socketpair and setting CLOEXEC.
        let rc = unsafe {
            let r = libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, pair.as_mut_ptr());
            if r == 0 {
                libc::fcntl(pair[0], libc::F_SETFD, libc::FD_CLOEXEC);
                libc::fcntl(pair[1], libc::F_SETFD, libc::FD_CLOEXEC);
            }
            r
        };
        if rc != 0 {
            return Err(io::Error::last_os_error().to_string());
        }

        // SAFETY: ignoring SIGPIPE so broken IPC pipes return EPIPE instead of killing the app.
        unsafe {
            libc::signal(libc::SIGPIPE, libc::SIG_IGN);
        }

        if spec.send_timeout_ms > 0 {
            let tv = libc::timeval {
                tv_sec: (spec.send_timeout_ms / 1000) as libc::time_t,
                tv_usec: ((spec.send_timeout_ms % 1000) * 1000) as libc::suseconds_t,
            };
            // SAFETY: setting SO_SNDTIMEO on the parent end of the socketpair.
            unsafe {
                libc::setsockopt(
                    pair[0],
                    libc::SOL_SOCKET,
                    libc::SO_SNDTIMEO,
                    (&raw const tv).cast::<libc::c_void>(),
                    std::mem::size_of::<libc::timeval>() as libc::socklen_t,
                );
            }
        }

        let mut argv_strings = Vec::with_capacity(spec.arguments.len() + 2);
        let program_path = if spec.executable >= 0 {
            #[cfg(target_os = "linux")]
            {
                format!("/proc/self/fd/{}", spec.executable)
            }
            #[cfg(not(target_os = "linux"))]
            {
                spec.path.clone()
            }
        } else {
            spec.path.clone()
        };
        argv_strings.push(
            CString::new(program_path.clone()).map_err(|_| "invalid program path".to_string())?,
        );
        argv_strings.push(
            CString::new(format!("--ipc-fd={HOST_FD}")).map_err(|_| "invalid arg".to_string())?,
        );
        for arg in &spec.arguments {
            argv_strings
                .push(CString::new(arg.as_str()).map_err(|_| "invalid argument".to_string())?);
        }
        let mut argv_ptrs: Vec<*mut libc::c_char> =
            argv_strings.iter().map(|s| s.as_ptr().cast_mut()).collect();
        argv_ptrs.push(std::ptr::null_mut());
        let empty_env: [*mut libc::c_char; 1] = [std::ptr::null_mut()];

        // SAFETY: `posix_spawn_file_actions_t` and `posix_spawnattr_t` are initialized and destroyed cleanly.
        let pid = unsafe {
            let mut actions: libc::posix_spawn_file_actions_t = std::mem::zeroed();
            libc::posix_spawn_file_actions_init(&mut actions);
            let mut attr: libc::posix_spawnattr_t = std::mem::zeroed();
            libc::posix_spawnattr_init(&mut attr);

            libc::posix_spawn_file_actions_adddup2(&mut actions, pair[1], HOST_FD);
            for fd in [0, 1, 2] {
                libc::posix_spawn_file_actions_addopen(
                    &mut actions,
                    fd,
                    c"/dev/null".as_ptr(),
                    libc::O_RDWR,
                    0,
                );
            }

            let mut child_pid: libc::pid_t = -1;
            let spawn_rc = libc::posix_spawn(
                &mut child_pid,
                argv_strings[0].as_ptr(),
                &actions,
                &attr,
                argv_ptrs.as_ptr(),
                empty_env.as_ptr(),
            );
            libc::posix_spawn_file_actions_destroy(&mut actions);
            libc::posix_spawnattr_destroy(&mut attr);
            libc::close(pair[1]);
            if spawn_rc != 0 {
                libc::close(pair[0]);
                return Err(io::Error::from_raw_os_error(spawn_rc).to_string());
            }
            child_pid
        };

        Ok((Self { pid }, pair[0] as Handle))
    }

    #[cfg(windows)]
    fn spawn_windows(spec: &SpawnSpec) -> Result<(Self, Handle), String> {
        use windows_sys::Win32::Foundation::{
            CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation,
        };
        use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
            JOB_OBJECT_LIMIT_PROCESS_TIME, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        use windows_sys::Win32::System::Pipes::CreatePipe;
        use windows_sys::Win32::System::Threading::{
            CREATE_NO_WINDOW, CREATE_SUSPENDED, CreateProcessW, PROCESS_INFORMATION, ResumeThread,
            STARTUPINFOW,
        };

        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: 1,
        };
        let mut parent_read: HANDLE = std::ptr::null_mut();
        let mut child_write: HANDLE = std::ptr::null_mut();
        // SAFETY: creating an anonymous pipe with inheritable child end.
        if unsafe { CreatePipe(&mut parent_read, &mut child_write, &sa, 0) } == 0 {
            return Err("CreatePipe failed".to_string());
        }
        // SAFETY: marking parent end non-inheritable.
        unsafe {
            SetHandleInformation(parent_read, HANDLE_FLAG_INHERIT, 0);
        }

        let mut cmd = format!("\"{}\" --ipc-fd={}", spec.path, child_write as isize);
        for arg in &spec.arguments {
            cmd.push(' ');
            cmd.push_str(arg);
        }
        let mut cmd_wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        let app_wide: Vec<u16> = spec.path.encode_utf16().chain(std::iter::once(0)).collect();

        // SAFETY: POD zero-init for Win32 startup/process structs.
        let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };

        // SAFETY: spawning child suspended to assign to Job Object before execution.
        let ok = unsafe {
            CreateProcessW(
                app_wide.as_ptr(),
                cmd_wide.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
                CREATE_NO_WINDOW | CREATE_SUSPENDED,
                std::ptr::null(),
                std::ptr::null(),
                &si,
                &mut pi,
            )
        };
        // SAFETY: closing child pipe handle in parent process.
        unsafe {
            CloseHandle(child_write);
        }
        if ok == 0 {
            // SAFETY: closing parent end on failure.
            unsafe {
                CloseHandle(parent_read);
            }
            return Err("CreateProcessW failed".to_string());
        }

        // SAFETY: creating and configuring Job Object limits.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if !job.is_null() {
            // SAFETY: POD zero-init.
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            limits.BasicLimitInformation.ActiveProcessLimit = 1;
            limits.BasicLimitInformation.LimitFlags =
                JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if spec.address_space_mb > 0 {
                limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
                limits.ProcessMemoryLimit = (spec.address_space_mb as usize) << 20;
            }
            if spec.cpu_seconds > 0 {
                limits.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_TIME;
                limits.BasicLimitInformation.PerProcessUserTimeLimit =
                    i64::from(spec.cpu_seconds) * 10_000_000;
            }
            // SAFETY: assigning job limits and attaching suspended child process.
            unsafe {
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                AssignProcessToJobObject(job, pi.hProcess);
            }
        }
        // SAFETY: resuming child thread and closing thread handle.
        unsafe {
            ResumeThread(pi.hThread);
            CloseHandle(pi.hThread);
        }

        Ok((
            Self {
                process: pi.hProcess,
                job,
                pid: pi.dwProcessId as i32,
            },
            parent_read as Handle,
        ))
    }

    #[must_use]
    pub fn id(&self) -> i32 {
        self.pid
    }

    pub fn terminate(&self) {
        #[cfg(unix)]
        if self.pid > 0 {
            // SAFETY: sending SIGKILL to our spawned child process.
            unsafe {
                libc::kill(self.pid, libc::SIGKILL);
            }
        }
        #[cfg(windows)]
        // SAFETY: terminating our owned process handle.
        unsafe {
            windows_sys::Win32::System::Threading::TerminateProcess(self.process, 1);
        }
    }

    pub fn try_wait(&self) -> Option<ExitInfo> {
        #[cfg(unix)]
        {
            let mut status: libc::c_int = 0;
            // SAFETY: non-blocking waitpid on child pid.
            let rc = unsafe { libc::waitpid(self.pid, &mut status, libc::WNOHANG) };
            if rc == self.pid {
                Some(unix_exit_info(status))
            } else {
                None
            }
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
            use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
            // SAFETY: non-blocking check on process handle.
            if unsafe { WaitForSingleObject(self.process, 0) } == WAIT_OBJECT_0 {
                let mut code = 0u32;
                // SAFETY: reading exit code of terminated child process.
                unsafe {
                    GetExitCodeProcess(self.process, &mut code);
                }
                Some(ExitInfo {
                    signaled: code >= 0x8000_0000,
                    signal: if code >= 0x8000_0000 { code as i32 } else { 0 },
                    code: code as i32,
                })
            } else {
                None
            }
        }
    }

    pub fn wait(&self) -> ExitInfo {
        #[cfg(unix)]
        {
            let mut status: libc::c_int = 0;
            loop {
                // SAFETY: blocking waitpid on child pid.
                let rc = unsafe { libc::waitpid(self.pid, &mut status, 0) };
                if rc < 0 && io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                    continue;
                }
                return if rc == self.pid {
                    unix_exit_info(status)
                } else {
                    ExitInfo::default()
                };
            }
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{
                GetExitCodeProcess, INFINITE, WaitForSingleObject,
            };
            // SAFETY: waiting on child process handle.
            unsafe {
                WaitForSingleObject(self.process, INFINITE);
            }
            let mut code = 0u32;
            // SAFETY: reading exit code of terminated child.
            unsafe {
                GetExitCodeProcess(self.process, &mut code);
            }
            ExitInfo {
                signaled: code >= 0x8000_0000,
                signal: if code >= 0x8000_0000 { code as i32 } else { 0 },
                code: code as i32,
            }
        }
    }
}

#[cfg(windows)]
impl Drop for Child {
    fn drop(&mut self) {
        // SAFETY: closing owned Win32 handles on drop.
        unsafe {
            if !self.job.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(self.job);
            }
            if !self.process.is_null() {
                windows_sys::Win32::Foundation::CloseHandle(self.process);
            }
        }
    }
}

#[cfg(unix)]
fn unix_exit_info(status: libc::c_int) -> ExitInfo {
    if libc::WIFSIGNALED(status) {
        ExitInfo {
            signaled: true,
            signal: libc::WTERMSIG(status),
            code: 0,
        }
    } else if libc::WIFEXITED(status) {
        ExitInfo {
            signaled: false,
            signal: 0,
            code: libc::WEXITSTATUS(status),
        }
    } else {
        ExitInfo::default()
    }
}
