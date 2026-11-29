//! Parsing untrusted workbooks in a child process (M9, section 5.1: complex binary parsers in
//! the isolated worker).
//!
//! A workbook is admitted in-process first ([`crate::products::admit_workbook`]): actual
//! unpacked sizes, entries, no DTDs, sheet extents. The XML parser then runs in a copy of the
//! program, as drawings do ([`ecad_view`'s worker]): [`serve_if_asked`], first thing in `main`,
//! turns that copy into a worker; [`use_own_worker`] says to start such copies. The parent
//! waits within [`TIMEOUT`], caps the reply at [`MAX_REPLY`] and reads it as untrusted. A file
//! that crashes or exhausts the worker costs that one import.
//!
//! The worker has no memory limit of its own (that takes per-platform system calls the
//! workspace's `unsafe_code = "forbid"` keeps out); the admission bounds still apply in it.
//! Without a worker set (tests, library use) the same admitted parse runs in-process.

use crate::products::{MAX_FILE, Sheet, parse_workbook};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

pub const WORKER_ARG: &str = "--table-worker";
pub const TIMEOUT: Duration = Duration::from_secs(120);
pub const MAX_REPLY: u64 = 512 << 20;
/// A request that makes the worker stop dead, as a crash would: tests check it costs only the
/// import.
pub const CRASH_FOR_TEST: &[u8] = b"\0crash-table-worker";

static WORKER: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Serve one request and return the exit code if this process was started as a table worker.
pub fn serve_if_asked() -> Option<i32> {
    (std::env::args_os().nth(1)? == WORKER_ARG).then(|| serve(std::io::stdin().lock(), std::io::stdout().lock()))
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

/// The sheets of an admitted workbook, parsed in the worker when one is set.
pub fn read_workbook(bytes: &[u8]) -> Result<Vec<Sheet>, String> {
    if bytes.len() > MAX_FILE {
        return Err(format!("over {} MB", MAX_FILE >> 20));
    }
    match worker() {
        Some(program) => run(&program, bytes),
        None => parse_workbook(bytes),
    }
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
        // Admitted again here: the worker trusts nothing it is sent.
        match crate::products::admit_workbook(&request).and_then(|_| parse_workbook(&request)) {
            Ok(sheets) => serde_json::json!({ "ok": sheets }),
            Err(e) => serde_json::json!({ "error": e }),
        }
    };
    match serde_json::to_writer(&mut output, &reply).and_then(|()| output.flush().map_err(serde_json::Error::io)) {
        Ok(()) => 0,
        Err(_) => 2,
    }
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
        (Some(sheets), None) => {
            let bad = sheets.iter().any(|s| {
                s.rows.len() > crate::products::MAX_ROWS + crate::products::HEADER_SEARCH
                    || s.rows.iter().any(|(_, r)| r.len() > crate::products::MAX_COLUMNS)
            });
            if bad { Err("the import worker's reply is out of bounds".into()) } else { Ok(sheets) }
        }
        (None, Some(e)) => Err(e.chars().take(2000).collect()),
        _ => Err("the import worker gave a reply that isn't one".into()),
    }
}

fn run(program: &PathBuf, bytes: &[u8]) -> Result<Vec<Sheet>, String> {
    let mut child = Command::new(program)
        .arg(WORKER_ARG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("can't start the import worker: {e}"))?;
    let (Some(mut to_child), Some(from_child)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        return Err("can't talk to the import worker".into());
    };
    let request = bytes.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = to_child.write_all(&request);
    });
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut reply = Vec::new();
        let read = from_child.take(MAX_REPLY + 1).read_to_end(&mut reply);
        let _ = tx.send(read.map(|_| reply));
    });
    let received = rx.recv_timeout(TIMEOUT);
    let _ = writer.join();
    let reply = match received {
        Ok(Ok(reply)) => reply,
        Ok(Err(e)) => {
            let _ = child.kill();
            return Err(format!("the import worker failed: {e}"));
        }
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("the workbook took over {} s to read; stopped", TIMEOUT.as_secs()));
        }
    };
    let status = child.wait().map_err(|e| format!("the import worker failed: {e}"))?;
    if reply.len() as u64 > MAX_REPLY {
        return Err("the import worker's reply was too big".into());
    }
    if reply.is_empty() {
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
    }

    #[test]
    fn the_worker_side_admits_again() {
        let mut out = Vec::new();
        assert_eq!(serve(&b"PK\x03\x04 nope"[..], &mut out), 0);
        assert!(parse_reply(&out).is_err());
    }
}
