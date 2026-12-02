//! Parsing untrusted workbooks in a contained worker process (M9, section 5.1; F04).
//!
//! A workbook's XML parser never runs in the program that asked for it. The program is started
//! again as a worker ([`serve_if_asked`], first thing in `main`; [`use_own_worker`]); the
//! parent sends the bytes on stdin and reads one JSON reply, as untrusted data.
//!
//! **A subprocess alone is not a sandbox.** Containment is [`ecad_isolation`]'s: on Linux the
//! worker contains itself (resource limits, Landlock, a seccomp allowlist) before it reads a
//! byte; on Windows the parent creates it suspended in an AppContainer with no capabilities and
//! a job object, verifies both, then resumes it, and the worker verifies them again. If
//! containment can't be established or verified the import is refused. macOS isn't supported
//! (deferred); CSV lists import everywhere.
//!
//! The parent admits the archive first without keeping its contents ([`crate::zipsafe::scan`])
//! and supervises the worker under one deadline ([`TIMEOUT`]) for everything — writing the
//! request, the reply, the exit — and a cancellation flag:
//! - a reply is accepted only if it is complete (the worker closed its output) **and** the
//!   worker then exited by itself with status 0 within the deadline; a valid-looking reply from
//!   a worker that fails, is killed, hangs or times out is refused;
//! - on the deadline, a cancellation, an oversized reply ([`MAX_REPLY`]) or a broken pipe, the
//!   worker is killed (on Windows its whole job) and reaped, with a bounded wait;
//! - the pipe threads are joined only once they have finished, waited for a bounded time; one
//!   that doesn't finish is counted ([`detached_threads`]) and left, never waited on;
//! - the reply is checked against every admission bound in all ([`check_sheets`]).
//!
//! In production there is no in-process parse: without a worker an import is refused.

use crate::products::{Format, HEADER_SEARCH, MAX_CELLS, MAX_COLUMNS, MAX_FILE, MAX_ROWS, Sheet, parse_workbook};
use ecad_isolation::Limits;
use ecad_model::catalogue::Parsed;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub const WORKER_ARG: &str = "--table-worker";
const BMECAT_ARG: &str = "--catalogue=bmecat";
const XCHANGE_ARG: &str = "--catalogue=xchange";

fn catalogue_format(args: &[String]) -> Option<Format> {
    args.iter().find_map(|arg| match arg.as_str() {
        BMECAT_ARG => Some(Format::Bmecat),
        XCHANGE_ARG => Some(Format::XChange),
        _ => None,
    })
}
/// The whole exchange with the worker: request, parse, reply, exit.
pub const TIMEOUT: Duration = Duration::from_secs(120);
/// The reply's bytes; see [`MAX_TEXT`] for the text it carries.
pub const MAX_REPLY: u64 = 320 << 20;
/// All cell text of a workbook, in all (aggregate decoded data).
pub const MAX_TEXT: usize = 64 << 20;
/// The worker's memory: address space on Linux, committed memory on Windows.
pub const MEMORY: u64 = ecad_isolation::MAX_LIMITS.memory;
/// After a kill, how long the reaping and each pipe thread may take.
pub const CLEANUP: Duration = Duration::from_secs(2);
/// A request that makes the worker stop dead, as a crash would: tests check it costs only the
/// import.
pub const CRASH_FOR_TEST: &[u8] = b"\0crash-table-worker";

/// Synthetic worker misbehaviour, for tests of the parent's bounds and of containment;
/// honoured only by debug builds (`--table-worker --misbehave=<kind>`), always after the
/// worker is contained.
pub const MISBEHAVE_ARG: &str = "--misbehave=";
/// Debug builds only: the worker behaves as if its containment failed.
pub const FAIL_CONTAINMENT_ARG: &str = "--fail-containment-for-test";

static WORKER: Mutex<Option<PathBuf>> = Mutex::new(None);
static DETACHED: AtomicUsize = AtomicUsize::new(0);

const UNSUPPORTED: &str =
    "Excel workbooks are imported only on Windows and Linux, where their parser runs contained; save the sheet as CSV";

/// Whether this system can import workbooks: where the worker is contained.
pub fn supported() -> bool {
    ecad_isolation::supported()
}

/// Pipe threads left running because they didn't finish after their worker was killed (zero
/// unless something outside the worker holds its pipes).
pub fn detached_threads() -> usize {
    DETACHED.load(Ordering::Relaxed)
}

/// Serve one request and return the exit code if this process was started as a table worker.
pub fn serve_if_asked() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != WORKER_ARG {
        return None;
    }
    let rest: Vec<String> = args.filter_map(|a| a.into_string().ok()).collect();
    let limits = Limits::parse(rest.iter().find(|a| a.starts_with(ecad_isolation::LIMITS_ARG)).map(String::as_str));
    let debug = cfg!(debug_assertions);
    let misbehave = rest.iter().find_map(|a| a.strip_prefix(MISBEHAVE_ARG)).filter(|_| debug).map(str::to_owned);
    // Containment first, before a byte of input is read.
    let contained = if debug && rest.iter().any(|a| a == FAIL_CONTAINMENT_ARG) {
        Err("containment failed (test)".to_owned())
    } else {
        ecad_isolation::contain_self(&limits)
    };
    if let Some(kind) = misbehave.filter(|_| contained.is_ok()) {
        return Some(misbehave_for_test(&kind, &contained));
    }
    Some(match contained {
        Ok(_) => serve(std::io::stdin().lock(), std::io::stdout().lock(), catalogue_format(&rest)),
        Err(why) => {
            let advice = if catalogue_format(&rest).is_some() {
                "manufacturer catalogue import refused"
            } else {
                "workbook import refused; save the sheet as CSV"
            };
            let reply =
                serde_json::json!({ "error": format!("the import worker can't be contained here ({why}): {advice}") });
            let mut out = std::io::stdout().lock();
            let _ = serde_json::to_writer(&mut out, &reply);
            let _ = out.flush();
            3
        }
    })
}

/// The dedicated worker program's name: the parser alone, so the fewest system libraries
/// load in the sandbox. Shipped beside the programs.
pub const WORKER_PROGRAM: &str = "ecad-table-worker";

/// Start table workers from now on: the dedicated worker beside this program when there is
/// one ([`WORKER_PROGRAM`]), otherwise copies of this program.
pub fn use_own_worker() {
    let Ok(me) = std::env::current_exe() else { return };
    let beside = me.with_file_name(format!("{WORKER_PROGRAM}{}", std::env::consts::EXE_SUFFIX));
    let program = if beside.is_file() { beside } else { me };
    if let Ok(mut w) = WORKER.lock() {
        *w = Some(program);
    }
}

/// Use `program` (which calls [`serve_if_asked`]) as the worker, or none.
pub fn use_worker(program: Option<PathBuf>) {
    if let Ok(mut w) = WORKER.lock() {
        *w = program;
    }
}

/// The worker in use, if any.
pub fn worker() -> Option<PathBuf> {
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

/// Parse one structured catalogue with the same containment as workbook imports.
pub fn read_catalogue(
    bytes: &[u8],
    format: Format,
    cancel: Option<std::sync::Arc<AtomicBool>>,
) -> Result<Parsed, String> {
    let arg = match format {
        Format::Bmecat => BMECAT_ARG,
        Format::XChange => XCHANGE_ARG,
        _ => return Err("not a manufacturer catalogue".into()),
    };
    if bytes.len() > MAX_FILE {
        return Err(format!("catalogue exceeds {} MiB; ask for a smaller full export", MAX_FILE >> 20));
    }
    if !supported() {
        return Err("manufacturer catalogue import requires Windows or Linux worker containment".into());
    }
    if cancel.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err("the import was cancelled".into());
    }
    let program = worker().ok_or("no import worker is set: manufacturer catalogue import refused")?;
    let bounds =
        Bounds { max_reply: crate::manufacturer::MAX_REPLY, args: vec![arg.into()], cancel, ..Bounds::default() };
    let parsed = run_checked(&program, bytes, &bounds, parse_reply::<Parsed>)?;
    crate::manufacturer::check(&parsed)?;
    Ok(parsed)
}

/// The parent's bounds on one exchange (smaller in tests).
#[derive(Clone, Debug)]
pub struct Bounds {
    pub deadline: Duration,
    pub max_reply: u64,
    /// The worker's memory and CPU time.
    pub limits: Limits,
    /// Extra worker arguments ([`MISBEHAVE_ARG`], [`FAIL_CONTAINMENT_ARG`]).
    pub args: Vec<String>,
    /// Set to cancel: the worker is killed and the import refused.
    pub cancel: Option<std::sync::Arc<AtomicBool>>,
    /// Debug builds only: the parent's containment verification fails.
    pub fail_verification_for_test: bool,
}

impl Default for Bounds {
    fn default() -> Self {
        Bounds {
            deadline: TIMEOUT,
            max_reply: MAX_REPLY,
            limits: ecad_isolation::MAX_LIMITS,
            args: Vec::new(),
            cancel: None,
            fail_verification_for_test: false,
        }
    }
}

fn serve(mut input: impl Read, mut output: impl Write, format: Option<Format>) -> i32 {
    let mut request = Vec::new();
    if input.by_ref().take(MAX_FILE as u64 + 1).read_to_end(&mut request).is_err() {
        return 2;
    }
    if request == CRASH_FOR_TEST {
        std::process::abort();
    }
    let (reply, code) = if request.len() > MAX_FILE {
        (serde_json::json!({ "error": "the file is too big" }), 4)
    } else if let Some(format) = format {
        // Serialize directly to the supervised pipe, without duplicating a complete reply.
        let result = crate::manufacturer::parse(&request, format);
        let reply = match &result {
            Ok(parsed) => Reply { ok: Some(parsed), error: None },
            Err(why) => Reply { ok: None, error: Some(why.chars().take(2000).collect()) },
        };
        return match serde_json::to_writer(&mut output, &reply)
            .and_then(|()| output.flush().map_err(serde_json::Error::io))
        {
            Ok(()) => 0,
            Err(_) => 2,
        };
    } else {
        // Admitted again here, in full: the worker trusts nothing it is sent.
        match crate::products::admit_workbook(&request)
            .and_then(|_| parse_workbook(&request))
            .and_then(|s| check_sheets(&s).map(|()| s))
        {
            Ok(sheets) => (serde_json::json!({ "ok": sheets }), 0),
            // A refusal is still a successful exchange: the parent reports the reason.
            Err(e) => (serde_json::json!({ "error": e }), 0),
        }
    };
    match serde_json::to_writer(&mut output, &reply).and_then(|()| output.flush().map_err(serde_json::Error::io)) {
        Ok(()) => code,
        Err(_) => 2,
    }
}

/// Debug builds only, already contained: behave as a broken or hostile worker would.
fn misbehave_for_test(kind: &str, #[allow(unused_variables)] contained: &Result<String, String>) -> i32 {
    let mut out = std::io::stdout().lock();
    let mut input = Vec::new();
    let read_all = |input: &mut Vec<u8>| std::io::stdin().lock().take(MAX_FILE as u64).read_to_end(input).map(drop);
    let forever = || loop {
        std::thread::sleep(Duration::from_secs(1));
    };
    match kind {
        // Reads its request, then never answers.
        "hang" => {
            let _ = read_all(&mut input);
            forever()
        }
        // Never reads its request (the parent's writer blocks on a full pipe).
        "noread" => forever(),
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
        // Not a reply at all.
        "garbage" => {
            let _ = read_all(&mut input);
            let _ = out.write_all(b"{\"ok\": [ not json");
            0
        }
        // A valid reply, then a hang with the output still open.
        "reply-hang" => {
            let _ = read_all(&mut input);
            let _ = out.write_all(br#"{"ok":[]}"#);
            let _ = out.flush();
            forever()
        }
        // A valid reply, then an unsuccessful exit.
        "reply-fail" => {
            let _ = read_all(&mut input);
            let _ = out.write_all(br#"{"ok":[]}"#);
            let _ = out.flush();
            7
        }
        // Allocates until refused: reports how much it got.
        "memory" => {
            let _ = read_all(&mut input);
            let mut held: Vec<Vec<u8>> = Vec::new();
            let mut total: u64 = 0;
            loop {
                let mut v: Vec<u8> = Vec::new();
                if v.try_reserve_exact(32 << 20).is_err() || total > (16u64 << 30) {
                    break;
                }
                total += 32 << 20;
                held.push(v);
            }
            let _ = write!(out, "{{\"error\":\"allocated {total} bytes\"}}");
            let _ = out.flush();
            0
        }
        // Spins until its CPU time is used up.
        "spin" => {
            let _ = read_all(&mut input);
            let mut x: u64 = 1;
            loop {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                std::hint::black_box(x);
            }
        }
        // The containment probes, against fixtures named on stdin (debug builds only).
        #[cfg(debug_assertions)]
        "probe" => {
            let _ = read_all(&mut input);
            let targets = ecad_isolation::probe::Targets::parse(&String::from_utf8_lossy(&input));
            // Each probe announced on its own line first, so a probe that kills the worker
            // shows which; the report is the last line.
            let results = ecad_isolation::probe::run(&targets, &mut |name| {
                let _ = writeln!(out, "probing {name}");
                let _ = out.flush();
            });
            let _ = out.write_all(ecad_isolation::probe::report(contained, &results).as_bytes());
            let _ = out.flush();
            0
        }
        _ => std::process::abort(),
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

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Reply<T> {
    #[serde(skip_serializing_if = "Option::is_none")]
    ok: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn parse_reply<T: serde::de::DeserializeOwned>(reply: &[u8]) -> Result<T, String> {
    let r: Reply<T> =
        serde_json::from_slice(reply).map_err(|_| "the import worker gave a reply that isn't one".to_owned())?;
    match (r.ok, r.error) {
        (Some(value), None) => Ok(value),
        (None, Some(e)) => Err(e.chars().take(2000).collect()),
        _ => Err("the import worker gave a reply that isn't one".into()),
    }
}

fn workbook_reply(reply: &[u8]) -> Result<Vec<Sheet>, String> {
    let sheets: Vec<Sheet> = parse_reply(reply)?;
    check_sheets(&sheets).map_err(|_| "the import worker's reply is out of bounds".to_owned())?;
    Ok(sheets)
}

/// What one exchange produced, before the reply is parsed: the raw reply and how the worker
/// ended. For [`run`] and the tests.
pub struct Exchange {
    pub reply: Result<Vec<u8>, String>,
    pub exit: Option<ecad_isolation::Exit>,
    pub containment: String,
}

/// One exchange with the worker `program`, within `bounds`: the sheets, or why not.
pub fn run(program: &std::path::Path, bytes: &[u8], bounds: &Bounds) -> Result<Vec<Sheet>, String> {
    run_checked(program, bytes, bounds, workbook_reply)
}

fn run_checked<T>(
    program: &std::path::Path,
    bytes: &[u8],
    bounds: &Bounds,
    parse: impl Fn(&[u8]) -> Result<T, String>,
) -> Result<T, String> {
    let x = exchange(program, bytes, bounds)?;
    let reply = x.reply?;
    match x.exit {
        Some(e) if e.success => {}
        Some(e) => {
            // The worker's own explanation, when it gave one, for a refusal it reported.
            if let Err(why) = parse(&reply)
                && why.contains("can't be contained")
            {
                return Err(why);
            }
            return Err(format!("the import worker failed ({}); its reply is not used", e.description));
        }
        None => return Err("the import worker didn't exit; its reply is not used".into()),
    }
    if reply.is_empty() {
        return Err("the import worker gave no reply".into());
    }
    parse(&reply)
}

/// The supervised exchange: start, write, read, wait, kill, reap, clean up — all bounded.
pub fn exchange(program: &std::path::Path, bytes: &[u8], bounds: &Bounds) -> Result<Exchange, String> {
    exchange_as(program, WORKER_ARG, bytes, bounds)
}

/// [`exchange`] with another contained worker, started with `worker_arg` (the geometry import
/// worker, C2): the same supervision, deadline, reply cap, kill and reaping.
pub fn exchange_as(
    program: &std::path::Path,
    worker_arg: &str,
    bytes: &[u8],
    bounds: &Bounds,
) -> Result<Exchange, String> {
    let start = Instant::now();
    let mut args = vec![worker_arg.to_owned()];
    args.extend(bounds.args.iter().cloned());
    let options = ecad_isolation::Options {
        limits: bounds.limits,
        fail_verification_for_test: bounds.fail_verification_for_test,
    };
    let spawned = ecad_isolation::spawn(program, &args, &options)?;
    let mut process = spawned.process;
    let containment = process.containment.clone();
    let (mut to_child, from_child) = (spawned.stdin, spawned.stdout);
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
    let cancelled = || bounds.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed));
    let left = || bounds.deadline.saturating_sub(start.elapsed());
    // The reply, read to its end (the worker closed its output), within the deadline.
    let mut reader_done = false;
    let mut reply: Result<Vec<u8>, String> = loop {
        if cancelled() {
            break Err("the import was cancelled".into());
        }
        if left().is_zero() {
            break Err(format!("the import took over {} s to read; stopped", bounds.deadline.as_secs()));
        }
        let got = rx.recv_timeout(left().min(Duration::from_millis(20)));
        reader_done |= got.is_ok();
        match got {
            Ok(Ok(r)) if r.len() as u64 > max => break Err("the import worker's reply was too big; stopped".into()),
            Ok(Ok(r)) => break Ok(r),
            Ok(Err(e)) => break Err(format!("the import worker failed: {e}")),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break Err("the import worker failed".into()),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
    };
    // Then its exit, within what is left of the deadline; otherwise it is killed.
    let mut exit = None;
    if reply.is_ok() {
        loop {
            match process.try_wait() {
                Ok(Some(e)) => {
                    exit = Some(e);
                    break;
                }
                Ok(None) if !left().is_zero() && !cancelled() => std::thread::sleep(Duration::from_millis(2)),
                Ok(None) if cancelled() => {
                    reply = Err("the import was cancelled".into());
                    break;
                }
                Ok(None) => {
                    reply =
                        Err(format!("the import worker didn't exit within {} s; stopped", bounds.deadline.as_secs()));
                    break;
                }
                Err(e) => {
                    reply = Err(format!("the import worker failed: {e}"));
                    break;
                }
            }
        }
    }
    if exit.is_none() {
        // Killed (its whole job on Windows) and reaped, the wait bounded.
        exit = process.kill(CLEANUP);
        if exit.is_none() && reply.is_ok() {
            reply = Err("the import worker couldn't be stopped".into());
        }
    }
    drop(process);
    // Normally the worker is gone and its pipes are closed. On Linux an exceptional
    // unreaped child is owned by the reaper; its pipes may still be open. In either case
    // join only completed threads, with a bounded wait, and count any detached threads.
    if wrx.recv_timeout(CLEANUP).is_ok() {
        let _ = writer.join();
    } else {
        DETACHED.fetch_add(1, Ordering::Relaxed);
    }
    if reader_done || rx.recv_timeout(CLEANUP).is_ok() {
        let _ = reader.join();
    } else {
        DETACHED.fetch_add(1, Ordering::Relaxed);
    }
    Ok(Exchange { reply, exit, containment })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_are_untrusted() {
        assert!(workbook_reply(b"{}").is_err());
        assert!(workbook_reply(b"not json").is_err());
        assert!(workbook_reply(br#"{"ok":[],"extra":1}"#).is_err());
        assert_eq!(workbook_reply(br#"{"error":"bad"}"#).unwrap_err(), "bad");
        assert_eq!(workbook_reply(br#"{"ok":[]}"#).unwrap(), vec![]);
        // Aggregate text over the bound.
        let big = crate::products::Cell::text(&"x".repeat(1 << 20));
        let rows: Vec<(usize, Vec<crate::products::Cell>)> = (1..=65).map(|i| (i, vec![big.clone()])).collect();
        assert!(check_sheets(&[Sheet { name: "s".into(), rows }]).unwrap_err().contains("text"));
    }

    #[test]
    fn the_worker_side_admits_again() {
        let mut out = Vec::new();
        assert_eq!(serve(&b"PK\x03\x04 nope"[..], &mut out, None), 0);
        assert!(workbook_reply(&out).is_err());
    }
}
