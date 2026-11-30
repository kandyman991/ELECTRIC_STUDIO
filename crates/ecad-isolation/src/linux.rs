//! Linux containment: the parent starts the worker plainly (empty environment, `/`, three
//! descriptors); the worker contains itself before it reads any input ([`contain_self`]).
//! Safe Rust: Landlock, resource limits and seccomp through maintained wrappers. `unsafe` is
//! in two places: [`close_inherited_descriptors`] (the child closes descriptors it would
//! otherwise inherit, between fork and exec), and the debug-only [`raw_probes`], which test
//! that the filter refuses system calls the standard library has no safe interface to.

use crate::{Exit, Limits, Options, Process as Public, Spawned};
use std::collections::BTreeMap;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

/// Name of the single persistent worker reaper thread (`TASK_COMM_LEN` <= 15 bytes).
pub const REAPER_THREAD_NAME: &str = "ecad-reaper";

/// Upper bound on simultaneous in-flight contained workers on Linux.
const MAX_IN_FLIGHT_WORKERS: usize = 32;

struct AdmissionState {
    in_flight: usize,
    pending_reap: usize,
    reaper_failed: bool,
}

/// RAII slot for an admitted worker; released on drop unless transferred to deferred reaping.
struct AdmissionPermit {
    state: Arc<Mutex<AdmissionState>>,
    transferred: bool,
}

impl Drop for AdmissionPermit {
    fn drop(&mut self) {
        if !self.transferred {
            match self.state.lock() {
                Ok(mut s) => {
                    s.in_flight = s.in_flight.saturating_sub(1);
                }
                Err(e) => {
                    let mut s = e.into_inner();
                    s.in_flight = s.in_flight.saturating_sub(1);
                    s.reaper_failed = true;
                }
            }
        }
    }
}

struct ReaperExitGuard {
    state: Arc<Mutex<AdmissionState>>,
    clean_exit: bool,
}

impl Drop for ReaperExitGuard {
    fn drop(&mut self) {
        if !self.clean_exit {
            let mut s = match self.state.lock() {
                Ok(g) => g,
                Err(e) => e.into_inner(),
            };
            s.reaper_failed = true;
        }
    }
}

/// A single reaper for exceptional exits. A child stuck in a kernel wait must never make
/// the caller's destructor block, nor be abandoned as an unreaped zombie.
#[derive(Clone)]
struct Reaper {
    sender: mpsc::Sender<Child>,
    state: Arc<Mutex<AdmissionState>>,
    max_in_flight: usize,
}

impl Reaper {
    fn new() -> Result<Self, String> {
        Self::with_limit(MAX_IN_FLIGHT_WORKERS)
    }

    fn with_limit(max_in_flight: usize) -> Result<Self, String> {
        let (sender, receiver) = mpsc::channel::<Child>();
        let state = Arc::new(Mutex::new(AdmissionState { in_flight: 0, pending_reap: 0, reaper_failed: false }));
        let thread_state = Arc::clone(&state);
        let _thread = std::thread::Builder::new()
            .name(REAPER_THREAD_NAME.into())
            .spawn(move || {
                let mut guard = ReaperExitGuard { state: thread_state, clean_exit: false };
                let mut children = Vec::new();
                loop {
                    let received = if children.is_empty() {
                        receiver.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
                    } else {
                        receiver.recv_timeout(Duration::from_millis(20))
                    };
                    match received {
                        Ok(child) => children.push(child),
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) if children.is_empty() => {
                            guard.clean_exit = true;
                            break;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(Duration::from_millis(20)),
                    }
                    let mut reaped_count = 0usize;
                    children.retain_mut(|child| {
                        if reaped(child) {
                            reaped_count += 1;
                            false
                        } else {
                            true
                        }
                    });
                    if reaped_count > 0 {
                        let mut s = match guard.state.lock() {
                            Ok(g) => g,
                            Err(e) => e.into_inner(),
                        };
                        s.pending_reap = s.pending_reap.saturating_sub(reaped_count);
                    }
                }
            })
            .map_err(|e| format!("can't start the worker reaper: {e}"))?;
        Ok(Self { sender, state, max_in_flight })
    }

    fn admit(&self) -> Result<AdmissionPermit, String> {
        let mut s =
            self.state.lock().map_err(|_| "the workbook worker admission state is poisoned: refused".to_owned())?;
        if s.reaper_failed {
            return Err("the workbook worker reaper failed: refused".into());
        }
        if s.pending_reap > 0 {
            return Err("a previous import worker has not been reaped yet: refused".into());
        }
        if s.in_flight >= self.max_in_flight {
            return Err("too many import workers are already running: refused".into());
        }
        s.in_flight += 1;
        Ok(AdmissionPermit { state: Arc::clone(&self.state), transferred: false })
    }

    fn defer(&self, child: Child, mut permit: AdmissionPermit) {
        let mut s = match self.state.lock() {
            Ok(g) => g,
            Err(e) => {
                let mut g = e.into_inner();
                g.reaper_failed = true;
                g
            }
        };
        s.in_flight = s.in_flight.saturating_sub(1);
        s.pending_reap += 1;
        permit.transferred = true;
        if let Err(mpsc::SendError(mut child)) = self.sender.send(child) {
            // Keep the admission gate closed if the reaper itself has failed.
            s.reaper_failed = true;
            let _ = child.kill();
            let _ = child.try_wait();
            eprintln!("the workbook worker reaper stopped unexpectedly");
        }
    }

    #[cfg(test)]
    fn has_pending(&self) -> bool {
        match self.state.lock() {
            Ok(s) => s.pending_reap != 0,
            Err(_) => true,
        }
    }
}

static REAPER: OnceLock<Result<Reaper, String>> = OnceLock::new();

fn reaped(child: &mut Child) -> bool {
    match child.try_wait() {
        Ok(Some(_)) => true,
        Err(e) if e.raw_os_error() == Some(libc::ECHILD) => true,
        _ => false,
    }
}

fn stop_or_defer(mut child: Child, reaper: &Reaper, permit: AdmissionPermit) {
    if !reaped(&mut child) {
        let _ = child.kill();
        if !reaped(&mut child) {
            reaper.defer(child, permit);
        }
    }
}

pub struct Process {
    child: Option<(Child, AdmissionPermit)>,
    reaper: Reaper,
}

impl Process {
    pub fn try_wait(&mut self) -> std::io::Result<Option<Exit>> {
        let (child, _) = self.child.as_mut().ok_or_else(|| std::io::Error::other("worker already released"))?;
        Ok(child.try_wait()?.map(exit))
    }

    pub fn kill(&mut self, within: Duration) -> Option<Exit> {
        let (child, _) = self.child.as_mut()?;
        let _ = child.kill();
        let start = Instant::now();
        while start.elapsed() < within {
            if let Ok(Some(s)) = child.try_wait() {
                return Some(exit(s));
            }
            std::thread::sleep(Duration::from_millis(2).min(within.saturating_sub(start.elapsed())));
        }
        None
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if let Some((child, permit)) = self.child.take() {
            stop_or_defer(child, &self.reaper, permit);
        }
    }
}

fn exit(s: std::process::ExitStatus) -> Exit {
    Exit {
        success: s.success(),
        description: match (s.code(), s.signal()) {
            (Some(c), _) => format!("exit status {c}"),
            (None, Some(sig)) => format!("killed by signal {sig}"),
            _ => s.to_string(),
        },
    }
}

pub fn spawn(program: &Path, args: &[String], options: &Options) -> Result<Spawned, String> {
    if cfg!(debug_assertions) && options.fail_verification_for_test {
        return Err("containment could not be established (test)".into());
    }
    let reaper = REAPER.get_or_init(Reaper::new).as_ref().map_err(|e| e.clone())?;
    let permit = reaper.admit()?;
    let mut command = Command::new(program);
    command
        .args(args)
        .arg(options.limits.arg())
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    close_inherited_descriptors(&mut command);
    let mut child = command.spawn().map_err(|e| format!("can't start the import worker: {e}"))?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        stop_or_defer(child, reaper, permit);
        return Err("can't talk to the import worker".into());
    };
    Ok(Spawned {
        stdin: Box::new(stdin),
        stdout: Box::new(stdout),
        process: Public {
            inner: Process { child: Some((child, permit)), reaper: reaper.clone() },
            containment: "Linux: resource limits, Landlock, seccomp allowlist (applied by the worker)".into(),
        },
    })
}

/// In the child, between fork and exec: close every descriptor above stderr. The parent's
/// own descriptors are close-on-exec already, but a program can inherit ones that aren't
/// (a launcher's, a build tool's job server), and the worker refuses to run with any.
#[allow(unsafe_code)]
fn close_inherited_descriptors(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    let close = || -> std::io::Result<()> {
        // SAFETY: a raw `close_range(3, ~0, 0)` system call (Linux 5.9+): integers only,
        // async-signal-safe.
        let r = unsafe { libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 0u32) };
        if r != 0 {
            for fd in 3..65_536 {
                // SAFETY: `close` on a descriptor number is async-signal-safe; one that isn't
                // open fails harmlessly.
                unsafe { libc::close(fd) };
            }
        }
        Ok(())
    };
    // SAFETY: `pre_exec` runs `close` in the forked child before exec, where only
    // async-signal-safe calls are allowed: it makes only `close_range` and `close` system
    // calls, allocates nothing, takes no lock and touches no memory of the parent.
    // Descriptors 0-2 (the pipes and /dev/null std set up) are kept.
    unsafe { command.pre_exec(close) };
}

/// Contain this process. Order matters: checks first, then limits, Landlock (whose own
/// system calls the filter then forbids), the descriptor limit, and the seccomp filter last.
pub fn contain_self(limits: &Limits) -> Result<String, String> {
    let limits = limits.clamped();
    let pid = std::process::id();
    // Set-uid or set-gid execution: refused (the environment isn't the one it was started in).
    let status = std::fs::read_to_string("/proc/self/status").map_err(|e| format!("/proc/self/status: {e}"))?;
    for key in ["Uid:", "Gid:"] {
        let ids: Vec<&str> = status
            .lines()
            .find(|l| l.starts_with(key))
            .map(|l| l.split_whitespace().skip(1).collect())
            .unwrap_or_default();
        if ids.len() < 3 || ids.iter().any(|i| *i != ids[0]) {
            return Err(format!("set-uid or set-gid execution ({key} {ids:?}): refused"));
        }
    }
    // Inherited descriptors: only stdin, stdout and stderr.
    let own = format!("/proc/{pid}/fd");
    let mut extra = Vec::new();
    for e in std::fs::read_dir("/proc/self/fd").map_err(|e| format!("/proc/self/fd: {e}"))?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if matches!(name.as_str(), "0" | "1" | "2") {
            continue;
        }
        let target = std::fs::read_link(e.path()).map(|t| t.display().to_string()).unwrap_or_default();
        if target != own {
            extra.push(format!("{name} → {target}"));
        }
    }
    if !extra.is_empty() {
        return Err(format!("inherited descriptors beyond stdin, stdout and stderr: {}: refused", extra.join(", ")));
    }
    resource_limits(&limits)?;
    landlock()?;
    rlimit::setrlimit(rlimit::Resource::NOFILE, 3, 3).map_err(|e| format!("NOFILE: {e}"))?;
    seccomp(pid)?;
    Ok(format!(
        "Linux: {} MB address space, {} s CPU, no files written, no processes; Landlock (no filesystem, no TCP); seccomp allowlist; descriptors 0-2 only",
        limits.memory >> 20,
        limits.cpu.as_secs()
    ))
}

fn resource_limits(limits: &Limits) -> Result<(), String> {
    use rlimit::{Resource, setrlimit};
    let set = |r: Resource, n: u64| setrlimit(r, n, n).map_err(|e| format!("{r:?}: {e}"));
    set(Resource::AS, limits.memory)?;
    set(Resource::CPU, limits.cpu.as_secs())?;
    set(Resource::FSIZE, 0)?;
    set(Resource::CORE, 0)?;
    // Defence in depth only: privileged users are exempt; the filter is what refuses.
    set(Resource::NPROC, 0)?;
    set(Resource::MEMLOCK, 0)?;
    set(Resource::MSGQUEUE, 0)?;
    // Read back: the limits are what was asked for.
    for (r, want) in [(Resource::AS, limits.memory), (Resource::CPU, limits.cpu.as_secs()), (Resource::FSIZE, 0)] {
        match rlimit::getrlimit(r) {
            Ok((soft, hard)) if soft == want && hard == want => {}
            other => return Err(format!("{r:?} is {other:?}, not {want}")),
        }
    }
    Ok(())
}

fn landlock() -> Result<(), String> {
    use landlock::{ABI, Access, AccessFs, AccessNet, Ruleset, RulesetAttr, RulesetStatus};
    let abi = ABI::V4;
    let status = Ruleset::default()
        .handle_access(AccessFs::from_all(abi))
        .and_then(|r| r.handle_access(AccessNet::from_all(abi)))
        .and_then(|r| r.create())
        .and_then(|r| r.restrict_self())
        .map_err(|e| format!("Landlock: {e}"))?;
    if status.ruleset != RulesetStatus::FullyEnforced {
        return Err(format!("Landlock is {:?} on this kernel, not fully enforced: refused", status.ruleset));
    }
    Ok(())
}

/// The allowlist, and what each system call is for. `pid` restricts signals to itself.
fn seccomp(pid: u32) -> Result<(), String> {
    use seccompiler::{
        BpfProgram, SeccompAction, SeccompCmpArgLen as Len, SeccompCmpOp as Op, SeccompCondition as Cond,
        SeccompFilter, SeccompRule, TargetArch,
    };
    let arch = TargetArch::try_from(std::env::consts::ARCH)
        .map_err(|_| format!("no system call filter for {}: refused", std::env::consts::ARCH))?;
    let cond = |arg: u8, op: Op, v: u64| Cond::new(arg, Len::Qword, op, v).map_err(|e| e.to_string());
    let rule = |c: Vec<Cond>| SeccompRule::new(c).map_err(|e| e.to_string());
    let no_exec = || -> Result<Vec<SeccompRule>, String> {
        Ok(vec![rule(vec![cond(2, Op::MaskedEq(libc::PROT_EXEC as u64), 0)?])?])
    };
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> = BTreeMap::new();
    // Unconditional: the parse's own needs.
    for nr in [
        libc::SYS_read,
        libc::SYS_readv,
        libc::SYS_write,
        libc::SYS_writev,
        libc::SYS_close,
        libc::SYS_fstat,
        libc::SYS_lseek,
        libc::SYS_brk,
        libc::SYS_munmap,
        libc::SYS_mremap,
        libc::SYS_madvise,
        libc::SYS_futex,
        libc::SYS_sched_yield,
        libc::SYS_getrandom,
        libc::SYS_clock_gettime,
        libc::SYS_clock_nanosleep,
        libc::SYS_nanosleep,
        libc::SYS_rt_sigreturn,
        libc::SYS_rt_sigprocmask,
        libc::SYS_rt_sigaction,
        libc::SYS_sigaltstack,
        libc::SYS_restart_syscall,
        libc::SYS_gettid,
        libc::SYS_getpid,
        libc::SYS_exit,
        libc::SYS_exit_group,
    ] {
        rules.insert(nr, Vec::new());
    }
    // Memory, never executable.
    rules.insert(libc::SYS_mmap, no_exec()?);
    rules.insert(libc::SYS_mprotect, no_exec()?);
    // Status of an open descriptor only (glibc's fstat), never of a path.
    rules.insert(libc::SYS_newfstatat, vec![rule(vec![cond(3, Op::Eq, libc::AT_EMPTY_PATH as u64)?])?]);
    rules.insert(
        libc::SYS_statx,
        vec![rule(vec![cond(2, Op::MaskedEq(libc::AT_EMPTY_PATH as u64), libc::AT_EMPTY_PATH as u64)?])?],
    );
    // A signal to itself (abort), never to another process.
    rules.insert(libc::SYS_tgkill, vec![rule(vec![cond(0, Op::Eq, u64::from(pid))?])?]);
    let filter = SeccompFilter::new(rules, SeccompAction::Errno(libc::EPERM as u32), SeccompAction::Allow, arch)
        .map_err(|e| format!("seccomp: {e}"))?;
    let program: BpfProgram = filter.try_into().map_err(|e: seccompiler::BackendError| format!("seccomp: {e}"))?;
    seccompiler::apply_filter(&program).map_err(|e| format!("seccomp: {e}: refused"))?;
    Ok(())
}

/// Debug builds only: system calls with no safe standard-library interface, each of which
/// the filter must refuse with `EPERM`. Run inside a contained worker by the tests.
#[cfg(debug_assertions)]
#[allow(unsafe_code)]
pub fn raw_probes() -> Vec<(&'static str, Result<String, String>)> {
    let call = |nr: libc::c_long, args: [libc::c_long; 6]| -> Result<String, String> {
        // SAFETY: these system calls take only integers here (no pointer is passed: every
        // pointer argument is 0, which the kernel rejects or ignores), so no memory of this
        // process can be read or written through them. A call that unexpectedly succeeds in
        // creating a process is handled below: the child exits at once.
        let r = unsafe { libc::syscall(nr, args[0], args[1], args[2], args[3], args[4], args[5]) };
        if r == 0 && (nr == libc::SYS_clone) {
            // SAFETY: `_exit` ends this (child) process immediately without running any
            // destructors; it takes an integer and never returns.
            unsafe { libc::_exit(0) };
        }
        let err = std::io::Error::last_os_error();
        // Refused means refused by the filter (EPERM); any other result means the kernel
        // looked at the call, which the filter must never let happen.
        if r < 0 && err.raw_os_error() == Some(libc::EPERM) {
            Err(format!("refused: {err}"))
        } else if r < 0 {
            Ok(format!("reached the kernel: {err}"))
        } else {
            Ok(format!("returned {r}"))
        }
    };
    vec![
        ("sysv-msgget", call(libc::SYS_msgget, [libc::IPC_PRIVATE as libc::c_long, 0o600, 0, 0, 0, 0])),
        ("sysv-shmget", call(libc::SYS_shmget, [libc::IPC_PRIVATE as libc::c_long, 4096, 0o600, 0, 0, 0])),
        ("sysv-semget", call(libc::SYS_semget, [libc::IPC_PRIVATE as libc::c_long, 1, 0o600, 0, 0, 0])),
        (
            "netlink-socket",
            call(libc::SYS_socket, [libc::AF_NETLINK as libc::c_long, libc::SOCK_RAW as libc::c_long, 0, 0, 0, 0]),
        ),
        (
            "udp-socket",
            call(libc::SYS_socket, [libc::AF_INET as libc::c_long, libc::SOCK_DGRAM as libc::c_long, 0, 0, 0, 0]),
        ),
        (
            "unix-socket-raw",
            call(libc::SYS_socket, [libc::AF_UNIX as libc::c_long, libc::SOCK_STREAM as libc::c_long, 0, 0, 0, 0]),
        ),
        ("fork", call(libc::SYS_clone, [libc::SIGCHLD as libc::c_long, 0, 0, 0, 0, 0])),
        ("memfd", call(libc::SYS_memfd_create, [0, 0, 0, 0, 0, 0])),
        ("ptrace", call(libc::SYS_ptrace, [libc::PTRACE_TRACEME as libc::c_long, 0, 0, 0, 0, 0])),
        ("signal-parent", call(libc::SYS_kill, [std::os::unix::process::parent_id() as libc::c_long, 0, 0, 0, 0, 0])),
        ("dup-descriptor", call(libc::SYS_dup, [0, 0, 0, 0, 0, 0])),
        ("pipe", call(libc::SYS_pipe2, [0, 0, 0, 0, 0, 0])),
        (
            "exec-memory",
            call(
                libc::SYS_mmap,
                [
                    0,
                    4096,
                    (libc::PROT_READ | libc::PROT_EXEC) as libc::c_long,
                    (libc::MAP_PRIVATE | libc::MAP_ANONYMOUS) as libc::c_long,
                    -1,
                    0,
                ],
            ),
        ),
        ("ioctl", call(libc::SYS_ioctl, [0, libc::TIOCSTI as libc::c_long, 0, 0, 0, 0])),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deferred_reaping_does_not_wait_for_a_live_child() -> Result<(), Box<dyn std::error::Error>> {
        let reaper = Reaper::new()?;
        let permit = reaper.admit()?;
        // Keep a real child alive with an open input pipe; enqueue must return before EOF.
        let mut child =
            Command::new("/bin/cat").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        let input = child.stdin.take().ok_or("missing test input pipe")?;
        reaper.defer(child, permit);
        assert!(reaper.has_pending());
        drop(input);
        let start = Instant::now();
        while reaper.has_pending() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!reaper.has_pending());
        Ok(())
    }

    #[test]
    fn zero_budget_kill_then_drop_still_reaps() -> Result<(), Box<dyn std::error::Error>> {
        let reaper = Reaper::new()?;
        let permit = reaper.admit()?;
        let child = Command::new("/bin/sleep").arg("30").spawn()?;
        let pid = child.id();
        let mut process = Process { child: Some((child, permit)), reaper: reaper.clone() };
        assert!(process.kill(Duration::ZERO).is_none());
        drop(process);
        let start = Instant::now();
        let proc_path = format!("/proc/{pid}");
        while Path::new(&proc_path).exists() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!Path::new(&proc_path).exists());
        Ok(())
    }

    #[test]
    fn admission_bounds_in_flight_workers_and_releases_on_drop() -> Result<(), Box<dyn std::error::Error>> {
        let reaper = Reaper::with_limit(2)?;
        let p1 = reaper.admit()?;
        let p2 = reaper.admit()?;
        let denied = reaper.admit().err().ok_or("third concurrent admission should be refused")?;
        assert!(denied.contains("too many import workers"), "{denied}");
        drop(p1);
        let p3 = reaper.admit()?;
        drop((p2, p3));
        Ok(())
    }

    #[test]
    fn deferred_reaping_atomically_blocks_concurrent_admissions_until_reaped() -> Result<(), Box<dyn std::error::Error>>
    {
        let reaper = Reaper::with_limit(8)?;
        let permit = reaper.admit()?;
        let mut child =
            Command::new("/bin/cat").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        let input = child.stdin.take().ok_or("missing test input pipe")?;
        reaper.defer(child, permit);

        let mut handles = Vec::new();
        for _ in 0..8 {
            let r = reaper.clone();
            handles.push(std::thread::spawn(move || r.admit().err()));
        }
        for h in handles {
            let err = h.join().map_err(|_| "admission thread panicked")?.ok_or("admitted while reap was pending")?;
            assert!(err.contains("not been reaped yet"), "{err}");
        }

        drop(input);
        let start = Instant::now();
        while reaper.has_pending() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!reaper.has_pending());
        let next = reaper.admit()?;
        drop(next);
        Ok(())
    }

    #[test]
    fn reaper_failure_fails_closed() -> Result<(), Box<dyn std::error::Error>> {
        let (sender, receiver) = mpsc::channel::<Child>();
        drop(receiver);
        let reaper = Reaper {
            sender,
            state: Arc::new(Mutex::new(AdmissionState { in_flight: 0, pending_reap: 0, reaper_failed: false })),
            max_in_flight: MAX_IN_FLIGHT_WORKERS,
        };
        let permit = reaper.admit()?;
        let child = Command::new("/bin/true").spawn()?;
        std::thread::sleep(Duration::from_millis(20));
        reaper.defer(child, permit);
        let err = reaper.admit().err().ok_or("admission must fail closed after reaper failure")?;
        assert!(err.contains("reaper failed"), "{err}");
        Ok(())
    }
}
