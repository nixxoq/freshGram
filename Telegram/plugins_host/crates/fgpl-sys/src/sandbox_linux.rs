use crate::sandbox::{LAYER_LANDLOCK, LAYER_RLIMITS, LAYER_SECCOMP, Options, Report};
use std::io;

const FS_MASK_V1: u64 = 0x1fff;
const FS_REFER: u64 = 1 << 13;
const FS_TRUNCATE: u64 = 1 << 14;
const FS_IOCTL_DEV: u64 = 1 << 15;
const NET_MASK: u64 = 3;
const SCOPE_MASK: u64 = 3;
const CREATE_RULESET_VERSION: u32 = 1;

const SYS_LANDLOCK_CREATE_RULESET: libc::c_long = 444;
const SYS_LANDLOCK_RESTRICT_SELF: libc::c_long = 446;

const PR_GET_SPECULATION_CTRL: libc::c_int = 52;
const PR_SET_SPECULATION_CTRL: libc::c_int = 53;
const PR_SPEC_STORE_BYPASS: libc::c_ulong = 0;
const PR_SPEC_INDIRECT_BRANCH: libc::c_ulong = 1;
const PR_SPEC_PRCTL: libc::c_int = 1 << 0;
const PR_SPEC_DISABLE: libc::c_int = 1 << 2;
const PR_SPEC_FORCE_DISABLE: libc::c_int = 1 << 3;

const SECCOMP_SET_MODE_FILTER: libc::c_ulong = 1;
const SECCOMP_FILTER_FLAG_TSYNC: libc::c_ulong = 1;
const SECCOMP_RET_KILL_PROCESS: u32 = 0x8000_0000;
const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;

const BPF_LD: u16 = 0x00;
const BPF_W: u16 = 0x00;
const BPF_ABS: u16 = 0x20;
const BPF_ALU: u16 = 0x04;
const BPF_AND: u16 = 0x50;
const BPF_K: u16 = 0x00;
const BPF_JMP: u16 = 0x05;
const BPF_JEQ: u16 = 0x10;
const BPF_JGE: u16 = 0x30;
const BPF_RET: u16 = 0x06;

#[cfg(target_arch = "x86_64")]
const AUDIT_ARCH: u32 = 0xc000_003e;
#[cfg(target_arch = "aarch64")]
const AUDIT_ARCH: u32 = 0xc000_00b7;

#[repr(C)]
struct RulesetAttr {
    handled_fs: u64,
    handled_net: u64,
    scoped: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SockFilter {
    code: u16,
    jt: u8,
    jf: u8,
    k: u32,
}

#[repr(C)]
struct SockFprog {
    len: u16,
    filter: *const SockFilter,
}

struct PendingJump {
    index: usize,
    yes: usize,
    no: usize,
}

struct BpfProgram {
    code: Vec<SockFilter>,
    positions: Vec<usize>,
    pending: Vec<PendingJump>,
}

impl BpfProgram {
    fn new() -> Self {
        Self {
            code: Vec::new(),
            positions: Vec::new(),
            pending: Vec::new(),
        }
    }

    fn label(&mut self) -> usize {
        self.positions.push(usize::MAX);
        self.positions.len() - 1
    }

    fn bind(&mut self, label: usize) {
        self.positions[label] = self.code.len();
    }

    fn load(&mut self, offset: u32) {
        self.code.push(SockFilter {
            code: BPF_LD | BPF_W | BPF_ABS,
            jt: 0,
            jf: 0,
            k: offset,
        });
    }

    fn mask(&mut self, value: u32) {
        self.code.push(SockFilter {
            code: BPF_ALU | BPF_AND | BPF_K,
            jt: 0,
            jf: 0,
            k: value,
        });
    }

    fn ret(&mut self, action: u32) {
        self.code.push(SockFilter {
            code: BPF_RET | BPF_K,
            jt: 0,
            jf: 0,
            k: action,
        });
    }

    fn equal(&mut self, value: u32, if_true: usize, if_false: usize) {
        self.pending.push(PendingJump {
            index: self.code.len(),
            yes: if_true,
            no: if_false,
        });
        self.code.push(SockFilter {
            code: BPF_JMP | BPF_JEQ | BPF_K,
            jt: 0,
            jf: 0,
            k: value,
        });
    }

    fn at_least(&mut self, value: u32, if_true: usize, if_false: usize) {
        self.pending.push(PendingJump {
            index: self.code.len(),
            yes: if_true,
            no: if_false,
        });
        self.code.push(SockFilter {
            code: BPF_JMP | BPF_JGE | BPF_K,
            jt: 0,
            jf: 0,
            k: value,
        });
    }

    fn finish(mut self) -> Result<Vec<SockFilter>, String> {
        for jump in self.pending {
            let yes = self.positions[jump.yes].saturating_sub(jump.index + 1);
            let no = self.positions[jump.no].saturating_sub(jump.index + 1);
            if yes > 255 || no > 255 {
                return Err("the seccomp program is too long for relative jumps".to_string());
            }
            self.code[jump.index].jt = yes as u8;
            self.code[jump.index].jf = no as u8;
        }
        Ok(self.code)
    }
}

fn plain_syscalls() -> Vec<u32> {
    let mut list = vec![
        libc::SYS_mmap as u32,
        libc::SYS_munmap as u32,
        libc::SYS_mprotect as u32,
        libc::SYS_madvise as u32,
        libc::SYS_mremap as u32,
        libc::SYS_brk as u32,
        libc::SYS_close as u32,
        libc::SYS_rt_sigreturn as u32,
        libc::SYS_rt_sigaction as u32,
        libc::SYS_rt_sigprocmask as u32,
        libc::SYS_sigaltstack as u32,
        libc::SYS_sched_yield as u32,
        libc::SYS_clock_gettime as u32,
        libc::SYS_clock_nanosleep as u32,
        libc::SYS_getrandom as u32,
        libc::SYS_exit as u32,
        libc::SYS_exit_group as u32,
        libc::SYS_gettid as u32,
        libc::SYS_getpid as u32,
        libc::SYS_clock_getres as u32,
    ];
    #[cfg(target_arch = "x86_64")]
    {
        list.push(libc::SYS_nanosleep as u32);
        list.push(libc::SYS_gettimeofday as u32);
    }
    list
}

fn build_filter(options: &Options) -> Result<Vec<SockFilter>, String> {
    // seccomp_data layout: nr (0..4), arch (4..8), ip (8..16), args[6] (16..64).
    const NR_OFFSET: u32 = 0;
    const ARCH_OFFSET: u32 = 4;
    let arg_low = |index: u32| 16 + 8 * index;
    let arg_high = |index: u32| 16 + 8 * index + 4;

    let mut prog = BpfProgram::new();
    let allow = prog.label();
    let kill = prog.label();
    let start = prog.label();

    prog.load(ARCH_OFFSET);
    prog.equal(AUDIT_ARCH, start, kill);
    prog.bind(start);
    prog.load(NR_OFFSET);
    {
        let native = prog.label();
        prog.at_least(0x4000_0000, kill, native);
        prog.bind(native);
    }
    for number in plain_syscalls() {
        let next = prog.label();
        prog.equal(number, allow, next);
        prog.bind(next);
    }

    let add_fd_filter = |prog: &mut BpfProgram, nr: u32, fds: &[u32]| {
        let mine = prog.label();
        let next = prog.label();
        prog.load(NR_OFFSET);
        prog.equal(nr, mine, next);
        prog.bind(mine);
        prog.load(arg_low(0));
        for &fd in fds {
            let n = prog.label();
            prog.equal(fd, allow, n);
            prog.bind(n);
        }
        prog.ret(SECCOMP_RET_KILL_PROCESS);
        prog.bind(next);
    };

    let ipc_fd = options.ipc_fd as u32;
    let mut writable = vec![ipc_fd];
    if options.allow_stderr {
        writable.push(2);
    }
    add_fd_filter(&mut prog, libc::SYS_read as u32, &[ipc_fd]);
    add_fd_filter(&mut prog, libc::SYS_write as u32, &writable);

    // tgkill(pid == self)
    {
        let mine = prog.label();
        let next = prog.label();
        prog.load(NR_OFFSET);
        prog.equal(libc::SYS_tgkill as u32, mine, next);
        prog.bind(mine);
        prog.load(arg_low(0));
        // SAFETY: `getpid` is always safe.
        let pid = unsafe { libc::getpid() } as u32;
        prog.equal(pid, allow, kill);
        prog.bind(next);
    }

    // prlimit64 read-only (new_limit == NULL)
    {
        let mine = prog.label();
        let next = prog.label();
        prog.load(NR_OFFSET);
        prog.equal(libc::SYS_prlimit64 as u32, mine, next);
        prog.bind(mine);
        let low_zero = prog.label();
        prog.load(arg_low(2));
        prog.equal(0, low_zero, kill);
        prog.bind(low_zero);
        prog.load(arg_high(2));
        prog.equal(0, allow, kill);
        prog.bind(next);
    }

    // futex wait/wake/wait_bitset/wake_bitset
    {
        let mine = prog.label();
        let next = prog.label();
        prog.load(NR_OFFSET);
        prog.equal(libc::SYS_futex as u32, mine, next);
        prog.bind(mine);
        prog.load(arg_low(1));
        prog.mask(0xffff_fe7f);
        for op in [0u32, 1, 9, 10] {
            let n = prog.label();
            prog.equal(op, allow, n);
            prog.bind(n);
        }
        prog.ret(SECCOMP_RET_KILL_PROCESS);
        prog.bind(next);
    }

    #[cfg(target_arch = "aarch64")]
    {
        const MEMBARRIER_SYNC_CORE: u32 = 1 << 5;
        const MEMBARRIER_REGISTER_SYNC_CORE: u32 = 1 << 6;
        let mine = prog.label();
        let next = prog.label();
        prog.load(NR_OFFSET);
        prog.equal(libc::SYS_membarrier as u32, mine, next);
        prog.bind(mine);
        prog.load(arg_low(0));
        for cmd in [MEMBARRIER_SYNC_CORE, MEMBARRIER_REGISTER_SYNC_CORE] {
            let n = prog.label();
            prog.equal(cmd, allow, n);
            prog.bind(n);
        }
        prog.ret(SECCOMP_RET_KILL_PROCESS);
        prog.bind(next);
    }

    prog.bind(kill);
    prog.ret(SECCOMP_RET_KILL_PROCESS);
    prog.bind(allow);
    prog.ret(SECCOMP_RET_ALLOW);

    prog.finish()
}

fn errno_msg(what: &str) -> String {
    format!("{what}: {}", io::Error::last_os_error())
}

fn fs_mask_for(abi: i32) -> u64 {
    let mut mask = FS_MASK_V1;
    if abi >= 2 {
        mask |= FS_REFER;
    }
    if abi >= 3 {
        mask |= FS_TRUNCATE;
    }
    if abi >= 5 {
        mask |= FS_IOCTL_DEV;
    }
    mask
}

fn close_extra_descriptors(keep: libc::c_int) -> bool {
    if keep < 3 {
        return false;
    }
    // Try close_range (Linux 5.9+); fall back to looping up to 4096.
    const SYS_CLOSE_RANGE: libc::c_long = 436;
    if keep > 3 {
        // SAFETY: syscall `close_range` closes fds in `[3, keep - 1]`.
        let r = unsafe { libc::syscall(SYS_CLOSE_RANGE, 3u32, (keep - 1) as u32, 0u32) };
        if r != 0 {
            let err = io::Error::last_os_error().raw_os_error().unwrap_or(0);
            if err == libc::ENOSYS {
                for fd in 3..4096 {
                    if fd != keep {
                        // SAFETY: closing unused fds.
                        unsafe {
                            libc::close(fd);
                        }
                    }
                }
                return true;
            }
            return false;
        }
    }
    // SAFETY: syscall `close_range` closes all fds above `keep`.
    let r = unsafe { libc::syscall(SYS_CLOSE_RANGE, (keep + 1) as u32, u32::MAX, 0u32) };
    if r != 0 {
        let err = io::Error::last_os_error().raw_os_error().unwrap_or(0);
        if err == libc::ENOSYS {
            for fd in 3..4096 {
                if fd != keep {
                    // SAFETY: closing unused fds.
                    unsafe {
                        libc::close(fd);
                    }
                }
            }
            return true;
        }
        return false;
    }
    true
}

fn set_limit(resource: libc::__rlimit_resource_t, value: u64) -> bool {
    let limit = libc::rlimit {
        rlim_cur: value,
        rlim_max: value,
    };
    // SAFETY: `limit` is initialized and valid for `setrlimit`.
    unsafe { libc::setrlimit(resource, &limit) == 0 }
}

fn restrict_speculation() -> bool {
    for which in [PR_SPEC_STORE_BYPASS, PR_SPEC_INDIRECT_BRANCH] {
        // SAFETY: `prctl(PR_SET_SPECULATION_CTRL, ...)` only updates process mitigation flags.
        unsafe {
            libc::prctl(
                PR_SET_SPECULATION_CTRL,
                which,
                PR_SPEC_FORCE_DISABLE as libc::c_ulong,
                0,
                0,
            );
        }
        // SAFETY: querying process speculation state is safe.
        let state = unsafe { libc::prctl(PR_GET_SPECULATION_CTRL, which, 0, 0, 0) };
        if state < 0 {
            let err = io::Error::last_os_error().raw_os_error().unwrap_or(0);
            if err == libc::ENODEV || err == libc::EINVAL {
                continue;
            }
            return false;
        }
        if (state & PR_SPEC_PRCTL) != 0
            && (state & PR_SPEC_FORCE_DISABLE) == 0
            && (state & PR_SPEC_DISABLE) == 0
        {
            return false;
        }
    }
    true
}

pub(crate) fn landlock_abi() -> i32 {
    // SAFETY: `landlock_create_ruleset(NULL, 0, LANDLOCK_CREATE_RULESET_VERSION)` is a read-only ABI probe.
    let abi = unsafe {
        libc::syscall(
            SYS_LANDLOCK_CREATE_RULESET,
            std::ptr::null::<libc::c_void>(),
            0usize,
            CREATE_RULESET_VERSION,
        )
    };
    if abi > 0 { abi as i32 } else { 0 }
}

pub(crate) fn supported() -> bool {
    landlock_abi() > 0
}

pub(crate) fn restrict(options: &Options, mut report: Report) -> Result<Report, String> {
    // SAFETY: `prctl` flags harden the current process with no memory unsafety.
    if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
        return Err(errno_msg("PR_SET_NO_NEW_PRIVS"));
    }
    // SAFETY: disabling core dumps / ptrace attach on self.
    if unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) } != 0 {
        return Err(errno_msg("PR_SET_DUMPABLE"));
    }
    // SAFETY: setting parent-death signal to SIGKILL on self.
    if unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) } != 0 {
        return Err(errno_msg("PR_SET_PDEATHSIG"));
    }
    if !close_extra_descriptors(options.ipc_fd as libc::c_int) {
        return Err(errno_msg("closing inherited descriptors"));
    }
    if !restrict_speculation() {
        return Err("speculation controls could not be applied".to_string());
    }
    if (options.layers & LAYER_RLIMITS) != 0 {
        if !set_limit(libc::RLIMIT_CORE, 0)
            || !set_limit(libc::RLIMIT_FSIZE, 0)
            || !set_limit(libc::RLIMIT_MEMLOCK, 0)
            || !set_limit(libc::RLIMIT_MSGQUEUE, 0)
            || !set_limit(libc::RLIMIT_NOFILE, options.max_open_files.max(0) as u64)
        {
            return Err(errno_msg("setrlimit"));
        }
        if options.address_space_bytes != 0
            && !set_limit(libc::RLIMIT_AS, options.address_space_bytes)
        {
            return Err(errno_msg("setrlimit(RLIMIT_AS)"));
        }
        if options.cpu_seconds != 0 && !set_limit(libc::RLIMIT_CPU, options.cpu_seconds) {
            return Err(errno_msg("setrlimit(RLIMIT_CPU)"));
        }
        report.rlimits = true;
        report.limits = true;
    }
    if (options.layers & LAYER_LANDLOCK) != 0 {
        let abi = landlock_abi();
        report.landlock_abi = abi;
        if abi == 0 {
            return Err("Landlock is not available".to_string());
        }
        let attr = RulesetAttr {
            handled_fs: fs_mask_for(abi),
            handled_net: if abi >= 4 { NET_MASK } else { 0 },
            scoped: if abi >= 6 { SCOPE_MASK } else { 0 },
        };
        let size: usize = if abi >= 6 {
            24
        } else if abi >= 4 {
            16
        } else {
            8
        };
        // SAFETY: `attr` is valid for `size` bytes matching Landlock ABI layout.
        let ruleset =
            unsafe { libc::syscall(SYS_LANDLOCK_CREATE_RULESET, &raw const attr, size, 0u32) };
        if ruleset < 0 {
            return Err(errno_msg("landlock_create_ruleset"));
        }
        // SAFETY: `ruleset` is a valid Landlock ruleset fd returned above.
        let res =
            unsafe { libc::syscall(SYS_LANDLOCK_RESTRICT_SELF, ruleset as libc::c_int, 0u32) };
        let saved = io::Error::last_os_error();
        // SAFETY: closing the temporary ruleset descriptor.
        unsafe {
            libc::close(ruleset as libc::c_int);
        }
        if res != 0 {
            return Err(format!("landlock_restrict_self: {saved}"));
        }
        report.landlock = true;
        report.filesystem = true;
    }
    Ok(report)
}

pub(crate) fn lock(options: &Options, mut report: Report) -> Result<Report, String> {
    if (options.layers & LAYER_SECCOMP) == 0 {
        return Ok(report);
    }
    let filter = build_filter(options)?;
    let prog = SockFprog {
        len: u16::try_from(filter.len())
            .map_err(|_| "seccomp filter exceeds u16::MAX".to_string())?,
        filter: filter.as_ptr(),
    };
    // SAFETY: `prog` points to the live `filter` vector for the duration of `seccomp`.
    let rc = unsafe {
        libc::syscall(
            libc::SYS_seccomp,
            SECCOMP_SET_MODE_FILTER,
            SECCOMP_FILTER_FLAG_TSYNC,
            &raw const prog,
        )
    };
    if rc != 0 {
        return Err(errno_msg("seccomp"));
    }
    report.seccomp = true;
    report.processes = true;
    Ok(report)
}
