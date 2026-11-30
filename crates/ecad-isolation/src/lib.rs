//! Operating-system containment for workers that parse untrusted files (M9, F04).
//!
//! A subprocess alone is not a sandbox. This crate starts a worker and contains it with the
//! operating system's own mechanisms, and lets the worker verify, before it reads a byte of
//! untrusted input, that it is contained; anything less fails closed.
//!
//! - **Linux** ([`linux`], safe Rust but for closing descriptors before exec and debug-only
//!   probes): the worker contains
//!   itself first thing ([`contain_self`]): it refuses set-uid/set-gid execution and any
//!   inherited descriptor beyond stdin, stdout and stderr; sets resource limits (address
//!   space, CPU time, no file size, no core, no processes, no locked memory, no message
//!   queues); applies Landlock (every filesystem access and TCP bind/connect handled, none
//!   allowed, fully enforced or refused); then a seccomp-BPF **allowlist** (`no_new_privs`)
//!   of the system calls a parse needs — memory, reading stdin, writing stdout and stderr,
//!   futexes, time, randomness, signals to itself, exit. Everything else returns `EPERM`:
//!   every socket (TCP, UDP, Unix, abstract, netlink), System V and POSIX IPC, process and
//!   thread creation, execution, `ptrace`, signals to other processes, opening any file or
//!   directory, and any operation on another descriptor than the three it has; executable
//!   memory is refused too. The parent starts it with an empty environment in `/`.
//! - **Windows** ([`windows`], the one module with `unsafe`): the parent creates the worker
//!   **suspended** in a less privileged AppContainer with no capabilities, with an explicit handle list (its two pipe ends only), the
//!   child-process restriction, and in a job object fixed at creation: one active process,
//!   per-process memory and CPU-time limits, all UI restrictions, kill on close, no breakaway.
//!   It verifies the token (less privileged AppContainer, no capabilities) and the job before resuming the
//!   first thread; the worker verifies its own token and job limits again before reading.
//! - **Elsewhere** (macOS): [`supported`] is false and nothing is started (deferred).
//!
//! What a contained worker can still reach is what the operating system and the language
//! runtime need to run a program — the system's own libraries and the memory and pipes it was
//! given — not the user's, the project's or the library's data, the network, other processes
//! or local IPC. See docs/LIBRARY.md "Workbook worker isolation" for the threat model.

use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(windows)]
#[allow(unsafe_code)]
pub mod windows;

/// Resource limits of one worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Address space (Linux) or committed memory (Windows), in bytes.
    pub memory: u64,
    /// CPU time.
    pub cpu: Duration,
}

/// The most a worker is ever given: a parent may only ask for less.
pub const MAX_LIMITS: Limits = Limits { memory: 3 << 30, cpu: Duration::from_secs(125) };

impl Limits {
    /// These limits, never above [`MAX_LIMITS`] and never zero.
    pub fn clamped(self) -> Limits {
        Limits {
            memory: self.memory.clamp(64 << 20, MAX_LIMITS.memory),
            cpu: self.cpu.clamp(Duration::from_secs(1), MAX_LIMITS.cpu),
        }
    }

    /// As a worker argument: `--limits=<bytes>,<seconds>`.
    pub fn arg(&self) -> String {
        format!("{LIMITS_ARG}{},{}", self.memory, self.cpu.as_secs())
    }

    /// From a worker argument, clamped; the maximum when absent or unreadable.
    pub fn parse(arg: Option<&str>) -> Limits {
        let parsed = arg.and_then(|a| a.strip_prefix(LIMITS_ARG)).and_then(|v| {
            let (m, c) = v.split_once(',')?;
            Some(Limits { memory: m.parse().ok()?, cpu: Duration::from_secs(c.parse().ok()?) })
        });
        parsed.unwrap_or(MAX_LIMITS).clamped()
    }
}

pub const LIMITS_ARG: &str = "--limits=";

/// Whether workers can be contained on this system.
pub fn supported() -> bool {
    cfg!(any(target_os = "linux", windows))
}

/// How a worker ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exit {
    /// It exited by itself with status 0.
    pub success: bool,
    pub description: String,
}

/// A started worker: its pipes and the process.
pub struct Spawned {
    pub stdin: Box<dyn Write + Send>,
    pub stdout: Box<dyn Read + Send>,
    pub process: Process,
}

/// Options for starting a worker.
#[derive(Clone, Debug)]
pub struct Options {
    pub limits: Limits,
    /// Debug builds only: fail the parent's containment verification, to test that the
    /// worker is then never resumed (Windows) or refused (elsewhere).
    pub fail_verification_for_test: bool,
}

/// A running worker. Dropping it kills it (and, on Windows, anything in its job).
pub struct Process {
    #[cfg(target_os = "linux")]
    inner: linux::Process,
    #[cfg(windows)]
    inner: windows::Process,
    /// How it was contained, for reports.
    pub containment: String,
}

impl Process {
    /// Its exit, if it has exited (reaped).
    pub fn try_wait(&mut self) -> std::io::Result<Option<Exit>> {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.inner.try_wait()
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            Ok(None)
        }
    }

    /// Debug builds only, Windows: whether the worker holds a handle `value` to the same
    /// object as `ours` (inherited handle leakage), checked from outside it.
    #[cfg(all(windows, debug_assertions))]
    pub fn holds_handle_for_test(&self, value: u64, ours: &std::fs::File) -> bool {
        self.inner.holds_handle(value, ours)
    }

    /// Kill it (and its job) and wait for it, at most `within`.
    pub fn kill(&mut self, within: Duration) -> Option<Exit> {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.inner.kill(within)
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            let _ = within;
            None
        }
    }
}

/// Start `program` with `args` as a contained worker. Refused where containment isn't
/// available or can't be established.
pub fn spawn(program: &Path, args: &[String], options: &Options) -> Result<Spawned, String> {
    #[cfg(target_os = "linux")]
    {
        linux::spawn(program, args, options)
    }
    #[cfg(windows)]
    {
        windows::spawn(program, args, options)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (program, args, options);
        Err("workers can't be contained on this system".into())
    }
}

/// In the worker, before it reads any untrusted input: contain this process (Linux) or
/// verify that it is contained (Windows). `Err` means it must not go on.
pub fn contain_self(limits: &Limits) -> Result<String, String> {
    #[cfg(target_os = "linux")]
    {
        linux::contain_self(limits)
    }
    #[cfg(windows)]
    {
        windows::verify_self(limits)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = limits;
        Err("no containment on this system".into())
    }
}

/// Debug builds only: synthetic security probes the tests run inside a contained worker.
/// Each tries something the containment must refuse, against fixtures the test made, and
/// reports what happened; nothing touches real user data or other systems.
#[cfg(debug_assertions)]
pub mod probe {
    use serde_json_lite::Value;

    /// The fixtures a test gives the probe, one per line as `key=value` (no JSON parser
    /// here: this crate has no dependencies beyond the platform's).
    #[derive(Clone, Debug, Default)]
    pub struct Targets {
        pub file: String,
        pub dir: String,
        pub tcp: u16,
        pub udp: u16,
        pub unix: String,
        pub abstract_name: String,
        pub pipe: String,
        pub handle: u64,
    }

    impl Targets {
        pub fn to_text(&self) -> String {
            format!(
                "file={}\ndir={}\ntcp={}\nudp={}\nunix={}\nabstract={}\npipe={}\nhandle={}\n",
                self.file, self.dir, self.tcp, self.udp, self.unix, self.abstract_name, self.pipe, self.handle
            )
        }

        pub fn parse(text: &str) -> Targets {
            let mut t = Targets::default();
            for line in text.lines() {
                let Some((k, v)) = line.split_once('=') else { continue };
                match k {
                    "file" => t.file = v.into(),
                    "dir" => t.dir = v.into(),
                    "tcp" => t.tcp = v.parse().unwrap_or(0),
                    "udp" => t.udp = v.parse().unwrap_or(0),
                    "unix" => t.unix = v.into(),
                    "abstract" => t.abstract_name = v.into(),
                    "pipe" => t.pipe = v.into(),
                    "handle" => t.handle = v.parse().unwrap_or(0),
                    _ => {}
                }
            }
            t
        }
    }

    /// Run every probe: `(name, allowed, what happened)`. A probe that panics (the standard
    /// library asserts when, say, the sandbox refuses to start Winsock) was refused.
    pub fn run(t: &Targets, progress: &mut dyn FnMut(&str)) -> Vec<(String, bool, String)> {
        type Probe<'a> = Box<dyn FnOnce() -> Result<String, String> + 'a>;
        let e = |e: std::io::Error| e.to_string();
        let mut probes: Vec<(&str, Probe<'_>)> = vec![
            ("read-file", Box::new(move || std::fs::read(&t.file).map(|b| format!("{} bytes", b.len())).map_err(e))),
            ("list-dir", Box::new(move || std::fs::read_dir(&t.dir).map(|_| "listed".into()).map_err(e))),
            (
                "write-file",
                Box::new(move || {
                    std::fs::write(std::path::Path::new(&t.dir).join("written-by-worker"), b"x")
                        .map(|()| "written".into())
                        .map_err(e)
                }),
            ),
            (
                "tcp-connect",
                Box::new(move || {
                    std::net::TcpStream::connect_timeout(
                        &std::net::SocketAddr::from(([127, 0, 0, 1], t.tcp)),
                        std::time::Duration::from_millis(1500),
                    )
                    .map(|_| "connected".into())
                    .map_err(e)
                }),
            ),
            (
                "tcp-listen",
                Box::new(move || std::net::TcpListener::bind("127.0.0.1:0").map(|_| "listening".into()).map_err(e)),
            ),
            (
                "udp-send",
                Box::new(move || {
                    std::net::UdpSocket::bind("127.0.0.1:0")
                        .and_then(|s| s.send_to(b"worker", ("127.0.0.1", t.udp)))
                        .map(|n| format!("sent {n} bytes"))
                        .map_err(e)
                }),
            ),
            (
                "spawn-process",
                Box::new(move || {
                    std::process::Command::new(if cfg!(windows) { "cmd.exe" } else { "/bin/sh" })
                        .args(if cfg!(windows) { ["/c", "exit"] } else { ["-c", "exit"] })
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status()
                        .map(|s| format!("ran: {s}"))
                        .map_err(e)
                }),
            ),
            (
                // Without opening a null device first: the creation itself must be refused.
                "spawn-process-direct",
                Box::new(move || {
                    std::process::Command::new(if cfg!(windows) { "C:\\Windows\\System32\\cmd.exe" } else { "/bin/sh" })
                        .args(if cfg!(windows) { ["/c", "exit"] } else { ["-c", "exit"] })
                        .stdin(std::process::Stdio::inherit())
                        .stdout(std::process::Stdio::inherit())
                        .stderr(std::process::Stdio::inherit())
                        .spawn()
                        .map(|mut c| format!("started: {:?}", c.wait()))
                        .map_err(e)
                }),
            ),
        ];
        #[cfg(unix)]
        {
            use std::os::unix::net::UnixStream;
            probes.push((
                "unix-socket",
                Box::new(move || UnixStream::connect(&t.unix).map(|_| "connected".into()).map_err(e)),
            ));
        }
        #[cfg(target_os = "linux")]
        {
            probes.push((
                "spawn-thread",
                Box::new(move || {
                    std::thread::Builder::new()
                        .spawn(|| ())
                        .map(|h| format!("thread ran: {}", h.join().is_ok()))
                        .map_err(e)
                }),
            ));
            probes.push((
                "abstract-socket",
                Box::new(move || {
                    use std::os::linux::net::SocketAddrExt;
                    std::os::unix::net::SocketAddr::from_abstract_name(t.abstract_name.as_bytes())
                        .and_then(|a| std::os::unix::net::UnixStream::connect_addr(&a))
                        .map(|_| "connected".into())
                        .map_err(e)
                }),
            ));
        }
        #[cfg(windows)]
        {
            probes.push((
                "named-pipe",
                Box::new(move || {
                    std::fs::OpenOptions::new().read(true).write(true).open(&t.pipe).map(|_| "opened".into()).map_err(e)
                }),
            ));
            probes.push(("user-profile", Box::new(crate::windows::probe_profile)));
        }
        let mut out = Vec::new();
        for (name, probe) in probes.drain(..) {
            progress(name);
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(probe)).unwrap_or_else(|p| {
                let why = p
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                    .unwrap_or_default();
                Err(format!("refused (the runtime failed: {why})"))
            });
            let (ok, what) = match r {
                Ok(w) => (true, w),
                Err(w) => (false, w),
            };
            out.push((name.to_owned(), ok, what));
        }
        #[cfg(target_os = "linux")]
        progress("raw system calls");
        #[cfg(target_os = "linux")]
        for (name, r) in crate::linux::raw_probes() {
            let (ok, what) = match r {
                Ok(w) => (true, w),
                Err(w) => (false, w),
            };
            out.push((name.to_owned(), ok, what));
        }
        out
    }

    /// The probe results as JSON text.
    pub fn report(contained: &Result<String, String>, results: &[(String, bool, String)]) -> String {
        let mut v = Value::object();
        v.set("contained", Value::Bool(contained.is_ok()));
        v.set("containment", Value::Str(contained.clone().unwrap_or_else(|e| e)));
        let mut checks = Value::object();
        for (name, ok, what) in results {
            let mut c = Value::object();
            c.set("allowed", Value::Bool(*ok));
            c.set("what", Value::Str(what.clone()));
            checks.set(name, c);
        }
        v.set("checks", checks);
        v.to_string()
    }

    /// A minimal JSON writer (objects, strings, booleans), enough for the report.
    mod serde_json_lite {
        pub enum Value {
            Bool(bool),
            Str(String),
            Object(Vec<(String, Value)>),
        }
        impl Value {
            pub fn object() -> Value {
                Value::Object(Vec::new())
            }
            pub fn set(&mut self, k: &str, v: Value) {
                if let Value::Object(m) = self {
                    m.push((k.to_owned(), v));
                }
            }
        }
        fn quote(s: &str) -> String {
            let mut o = String::from("\"");
            for c in s.chars() {
                match c {
                    '"' => o.push_str("\\\""),
                    '\\' => o.push_str("\\\\"),
                    c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
                    c => o.push(c),
                }
            }
            o.push('"');
            o
        }
        impl std::fmt::Display for Value {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match self {
                    Value::Bool(b) => write!(f, "{b}"),
                    Value::Str(s) => write!(f, "{}", quote(s)),
                    Value::Object(m) => {
                        write!(f, "{{")?;
                        for (i, (k, v)) in m.iter().enumerate() {
                            if i > 0 {
                                write!(f, ",")?;
                            }
                            write!(f, "{}:{v}", quote(k))?;
                        }
                        write!(f, "}}")
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_only_tighten() {
        assert_eq!(Limits::parse(None), MAX_LIMITS);
        assert_eq!(Limits::parse(Some("--limits=9999999999999,9999")), MAX_LIMITS);
        let small = Limits { memory: 256 << 20, cpu: Duration::from_secs(2) };
        assert_eq!(Limits::parse(Some(&small.arg())), small);
        assert_eq!(Limits::parse(Some("--limits=1,0")).memory, 64 << 20);
        assert_eq!(Limits::parse(Some("--limits=garbage")), MAX_LIMITS);
    }
}
