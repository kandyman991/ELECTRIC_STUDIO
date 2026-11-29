//! Parsing untrusted workbooks in a contained worker process (M9, section 5.1; F04).
//!
//! A workbook's XML parser never runs in the program that asked for it. The program is started
//! again as a worker ([`serve_if_asked`], first thing in `main`; [`use_own_worker`]); the
//! parent sends the bytes on stdin and reads one JSON reply, as untrusted data.
//!
//! **A subprocess alone is not a sandbox.** The worker contains itself before it reads a byte:
//! - Linux: resource limits (address space [`MEMORY`], CPU time, no files written, few open
//!   files, no new processes) and a Landlock ruleset that grants no filesystem access at all (no
//!   file opened, created or executed) and no TCP bind or connect. Anything short of full
//!   enforcement (an older kernel, Landlock disabled) and the worker refuses to parse: the import
//!   fails closed.
//! - Other systems (Windows, macOS): no containment is available without unsafe code, which the
//!   workspace forbids, so workbook imports are refused there ([`supported`]); CSV lists, parsed
//!   by a small bounded reader, still import. An owner decision is open on a Windows sandbox.
//!
//! The parent admits the archive first without keeping its contents ([`crate::zipsafe::scan`]),
//! starts the worker with an empty environment in `/`, and gives the whole exchange one
//! deadline ([`TIMEOUT`]): writing the request, the reply, the exit. On the deadline, an
//! oversized reply ([`MAX_REPLY`]) or a broken pipe, the worker is killed and reaped before the
//! pipe threads are joined, and a pipe thread that still doesn't finish is left, never waited
//! for. The reply is checked against the admission bounds in all ([`check_sheets`]). In
//! production there is no in-process parse: without a worker an import is refused.

use crate::products::{HEADER_SEARCH, MAX_CELLS, MAX_COLUMNS, MAX_FILE, MAX_ROWS, Sheet, parse_workbook};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const WORKER_ARG: &str = "--table-worker";
/// The whole exchange with the worker: request, parse, reply, exit.
pub const TIMEOUT: Duration = Duration::from_secs(120);
/// The reply's bytes; see [`MAX_TEXT`] for the text it carries.
pub const MAX_REPLY: u64 = 320 << 20;
/// All cell text of a workbook, in all (aggregate decoded data).
pub const MAX_TEXT: usize = 64 << 20;
/// The worker's address space.
pub const MEMORY: u64 = 3 << 30;
/// A request that makes the worker stop dead, as a crash would: tests check it costs only the
/// import.
pub const CRASH_FOR_TEST: &[u8] = b"\0crash-table-worker";

/// Synthetic worker misbehaviour, for tests of the parent's bounds; honoured only by debug
/// builds (`--table-worker --misbehave=<kind>`).
pub const MISBEHAVE_ARG: &str = "--misbehave=";

static WORKER: Mutex<Option<PathBuf>> = Mutex::new(None);

const UNSUPPORTED: &str = "Excel workbooks are imported only on Linux, where their parser runs contained; save the sheet as CSV (owner decision pending on a Windows sandbox)";

/// Whether this system can import workbooks: only where the worker is contained (Linux).
pub fn supported() -> bool {
    cfg!(target_os = "linux")
}

/// Serve one request and return the exit code if this process was started as a table worker.
pub fn serve_if_asked() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != WORKER_ARG {
        return None;
    }
    let misbehave =
        args.next().and_then(|a| a.into_string().ok()).and_then(|a| a.strip_prefix(MISBEHAVE_ARG).map(str::to_owned));
    if let Some(kind) = misbehave.filter(|_| cfg!(debug_assertions)) {
        return Some(misbehave_for_test(&kind));
    }
    Some(match contain() {
        Ok(()) => serve(std::io::stdin().lock(), std::io::stdout().lock()),
        Err(why) => {
            let reply = serde_json::json!({ "error": format!("the import worker can't contain itself here ({why}): workbook import refused; save the sheet as CSV") });
            let mut out = std::io::stdout().lock();
            let _ = serde_json::to_writer(&mut out, &reply);
            let _ = out.flush();
            3
        }
    })
}

/// Start copies of this program as table workers from now on.
pub fn use_own_worker() {
    if let (Ok(program), Ok(mut w)) = (std::env::current_exe(), WORKER.lock()) {
        *w = Some(program);
    }
}

/// Use `program` (which calls [`serve_if_asked`]) as the worker, or none.
pub fn use_worker(program: Option<PathBuf>) {
    if let Ok(mut w) = WORKER.lock() {
        *w = program;
    }
}

fn worker() -> Option<PathBuf> {
    WORKER.lock().ok().and_then(|w| w.clone())
}

/// The sheets of a workbook, parsed in the contained worker. Refused where workbooks can't be
/// parsed contained, and when no worker is set (no in-process parse outside this crate's own
/// unit tests, which exercise the parser itself on every system).
pub fn read_workbook(bytes: &[u8]) -> Result<Vec<Sheet>, String> {
    if bytes.len() > MAX_FILE {
        return Err(format!("over {} MB", MAX_FILE >> 20));
    }
    match worker() {
        Some(_) if !supported() => Err(UNSUPPORTED.into()),
        Some(program) => run(&program, bytes, &Bounds::default()),
        #[cfg(test)]
        None => parse_workbook(bytes).and_then(|s| check_sheets(&s).map(|()| s)),
        #[cfg(not(test))]
        None if !supported() => Err(UNSUPPORTED.into()),
        #[cfg(not(test))]
        None => Err("no import worker is set: workbook import refused".into()),
    }
}

/// The parent's bounds on one exchange (smaller in tests).
#[derive(Clone, Debug)]
pub struct Bounds {
    pub deadline: Duration,
    pub max_reply: u64,
    /// Extra worker arguments ([`MISBEHAVE_ARG`]).
    pub args: Vec<String>,
}

impl Default for Bounds {
    fn default() -> Self {
        Bounds { deadline: TIMEOUT, max_reply: MAX_REPLY, args: Vec::new() }
    }
}

/// Contain this process before it reads anything (Linux): resource limits, then Landlock with
/// no filesystem or network access, fully enforced or refused.
#[cfg(target_os = "linux")]
fn contain() -> Result<(), String> {
    use landlock::{ABI, Access, AccessFs, AccessNet, Ruleset, RulesetAttr, RulesetStatus};
    use rlimit::{Resource, setrlimit};
    let limit = |r: Resource, n: u64| setrlimit(r, n, n).map_err(|e| format!("{r:?}: {e}"));
    limit(Resource::AS, MEMORY)?;
    limit(Resource::CPU, TIMEOUT.as_secs() + 5)?;
    limit(Resource::FSIZE, 0)?;
    limit(Resource::CORE, 0)?;
    limit(Resource::NPROC, 0)?;
    let abi = ABI::V4;
    let status = Ruleset::default()
        .handle_access(AccessFs::from_all(abi))
        .and_then(|r| r.handle_access(AccessNet::from_all(abi)))
        .and_then(|r| r.create())
        .and_then(|r| r.restrict_self())
        .map_err(|e| format!("Landlock: {e}"))?;
    if status.ruleset != RulesetStatus::FullyEnforced {
        return Err(format!("Landlock is {:?} on this kernel, not fully enforced", status.ruleset));
    }
    // After the ruleset is made: stdin, stdout and stderr are all it needs.
    limit(Resource::NOFILE, 8)?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn contain() -> Result<(), String> {
    Err("no containment on this system".into())
}

fn serve(mut input: impl Read, mut output: impl Write) -> i32 {
    let mut request = Vec::new();
    if input.by_ref().take(MAX_FILE as u64 + 1).read_to_end(&mut request).is_err() {
        return 2;
    }
    if request == CRASH_FOR_TEST {
        std::process::abort();
    }
    let reply = if request.len() > MAX_FILE {
        serde_json::json!({ "error": "the file is too big" })
    } else {
        // Admitted again here, in full: the worker trusts nothing it is sent.
        match crate::products::admit_workbook(&request)
            .and_then(|_| parse_workbook(&request))
            .and_then(|s| check_sheets(&s).map(|()| s))
        {
            Ok(sheets) => serde_json::json!({ "ok": sheets }),
            Err(e) => serde_json::json!({ "error": e }),
        }
    };
    match serde_json::to_writer(&mut output, &reply).and_then(|()| output.flush().map_err(serde_json::Error::io)) {
        Ok(()) => 0,
        Err(_) => 2,
    }
}

/// Debug builds only: behave as a broken or hostile worker would.
fn misbehave_for_test(kind: &str) -> i32 {
    let mut out = std::io::stdout().lock();
    match kind {
        // Reads its request, then never answers.
        "hang" => {
            let mut sink = Vec::new();
            let _ = std::io::stdin().lock().read_to_end(&mut sink);
            loop {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        // Never reads its request (the parent's writer blocks on a full pipe).
        "noread" => loop {
            std::thread::sleep(Duration::from_secs(1));
        },
        // Answers without end.
        "flood" => {
            let chunk = vec![b'['; 1 << 16];
            loop {
                if out.write_all(&chunk).is_err() {
                    return 2;
                }
            }
        }
        // A reply that is valid JSON and out of bounds.
        "huge-sheet" => {
            let rows: Vec<(usize, Vec<crate::products::Cell>)> =
                (1..=MAX_ROWS + HEADER_SEARCH + 1).map(|i| (i, Vec::new())).collect();
            let _ = serde_json::to_writer(&mut out, &serde_json::json!({ "ok": [Sheet { name: "x".into(), rows }] }));
            0
        }
        // Reports where it is contained: whether it can open a file or connect.
        "probe" => {
            let _ = std::io::stdin().lock().read_to_end(&mut Vec::new());
            let contained = contain();
            let file = std::fs::File::open("/etc/hostname").is_ok() || std::fs::File::open("/proc/self/status").is_ok();
            let write = std::fs::write("/tmp/ecad-worker-probe", b"x").is_ok();
            let net = std::net::TcpStream::connect_timeout(
                &std::net::SocketAddr::from(([127, 0, 0, 1], 9)),
                Duration::from_millis(200),
            );
            let net = !matches!(&net, Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied);
            let exec = std::process::Command::new("/bin/true").status().is_ok();
            let _ = serde_json::to_writer(
                &mut out,
                &serde_json::json!({ "contained": contained.is_ok(), "why": contained.err(), "file": file, "write": write, "net": net, "exec": exec }),
            );
            0
        }
        _ => {
            std::process::abort();
        }
    }
}

/// Every bound of admission over parsed sheets: rows, columns, cells, cell text in all.
pub fn check_sheets(sheets: &[Sheet]) -> Result<(), String> {
    let (mut cells, mut text) = (0usize, 0usize);
    for s in sheets {
        if s.rows.len() > MAX_ROWS + HEADER_SEARCH {
            return Err("the workbook is over the row bound".into());
        }
        for (_, r) in &s.rows {
            if r.len() > MAX_COLUMNS {
                return Err("the workbook is over the column bound".into());
            }
            cells += r.len();
            text += r.iter().map(|c| c.text.len()).sum::<usize>();
        }
    }
    if cells > MAX_CELLS {
        return Err(format!("the workbook is over {MAX_CELLS} cells"));
    }
    if text > MAX_TEXT {
        return Err(format!("the workbook holds over {} MB of text", MAX_TEXT >> 20));
    }
    Ok(())
}

fn parse_reply(reply: &[u8]) -> Result<Vec<Sheet>, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Reply {
        ok: Option<Vec<Sheet>>,
        error: Option<String>,
    }
    let r: Reply =
        serde_json::from_slice(reply).map_err(|_| "the import worker gave a reply that isn't one".to_owned())?;
    match (r.ok, r.error) {
        (Some(sheets), None) => match check_sheets(&sheets) {
            Ok(()) => Ok(sheets),
            Err(_) => Err("the import worker's reply is out of bounds".into()),
        },
        (None, Some(e)) => Err(e.chars().take(2000).collect()),
        _ => Err("the import worker gave a reply that isn't one".into()),
    }
}

/// One exchange with the worker `program`, within `bounds`.
pub fn run(program: &PathBuf, bytes: &[u8], bounds: &Bounds) -> Result<Vec<Sheet>, String> {
    let start = Instant::now();
    let mut command = Command::new(program);
    command.arg(WORKER_ARG).args(&bounds.args).env_clear();
    // Windows programs need to know where the system is to load at all.
    if cfg!(windows)
        && let Some(root) = std::env::var_os("SystemRoot")
    {
        command.env("SystemRoot", root);
    }
    let mut child = command
        .current_dir(std::path::Path::new(if cfg!(windows) { "C:\\" } else { "/" }))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("can't start the import worker: {e}"))?;
    let (Some(mut to_child), Some(from_child)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("can't talk to the import worker".into());
    };
    let request = bytes.to_vec();
    let (wtx, wrx) = std::sync::mpsc::channel();
    let writer = std::thread::spawn(move || {
        let _ = to_child.write_all(&request);
        drop(to_child);
        let _ = wtx.send(());
    });
    let max = bounds.max_reply;
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut reply = Vec::new();
        let read = from_child.take(max + 1).read_to_end(&mut reply);
        let _ = tx.send(read.map(|_| reply));
    });
    // One deadline for everything; the worker is killed and reaped before any thread is joined.
    let outcome: Result<Vec<u8>, String> = loop {
        let left = bounds.deadline.saturating_sub(start.elapsed());
        if left.is_zero() {
            break Err(format!("the workbook took over {} s to read; stopped", bounds.deadline.as_secs()));
        }
        match rx.recv_timeout(left.min(Duration::from_millis(50))) {
            Ok(Ok(reply)) if reply.len() as u64 > max => {
                break Err("the import worker's reply was too big; stopped".into());
            }
            Ok(Ok(reply)) => break Ok(reply),
            Ok(Err(e)) => break Err(format!("the import worker failed: {e}")),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break Err("the import worker failed".into()),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
    };
    // The reply is complete (end of its output) or abandoned: wait for the exit within what is
    // left of the deadline, then kill.
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if outcome.is_ok() && start.elapsed() < bounds.deadline => {
                std::thread::sleep(Duration::from_millis(5))
            }
            _ => {
                let _ = child.kill();
                break child.wait().ok();
            }
        }
    };
    // Reaped: the pipes are closed at the worker's end, so the threads finish; one that doesn't
    // (a pipe held elsewhere) is left behind, never waited for.
    if wrx.recv_timeout(Duration::from_secs(1)).is_ok() {
        let _ = writer.join();
    }
    let _ = reader.join();
    let reply = outcome?;
    if reply.is_empty() {
        let status = status.map(|s| s.to_string()).unwrap_or_else(|| "killed".into());
        return Err(format!("the workbook stopped the import worker ({status}); it may be too big or damaged"));
    }
    parse_reply(&reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_are_untrusted() {
        assert!(parse_reply(b"{}").is_err());
        assert!(parse_reply(b"not json").is_err());
        assert!(parse_reply(br#"{"ok":[],"extra":1}"#).is_err());
        assert_eq!(parse_reply(br#"{"error":"bad"}"#).unwrap_err(), "bad");
        assert_eq!(parse_reply(br#"{"ok":[]}"#).unwrap(), vec![]);
        // Aggregate text over the bound.
        let big = crate::products::Cell::text(&"x".repeat(1 << 20));
        let rows: Vec<(usize, Vec<crate::products::Cell>)> = (1..=65).map(|i| (i, vec![big.clone()])).collect();
        assert!(check_sheets(&[Sheet { name: "s".into(), rows }]).unwrap_err().contains("text"));
    }

    #[test]
    fn the_worker_side_admits_again() {
        let mut out = Vec::new();
        assert_eq!(serve(&b"PK\x03\x04 nope"[..], &mut out), 0);
        assert!(parse_reply(&out).is_err());
    }
}
