//! Concurrent worker failures leave nothing behind (M9, F04): no pipe thread left
//! running, no worker process or zombie, and (Linux) only the single named reaper thread
//! beyond the test baseline. Runs in its own test binary so nothing else runs beside it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use ecad_exchange::worker::{self, Bounds, MISBEHAVE_ARG};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

fn bounds(kind: &str, deadline: Duration) -> Bounds {
    Bounds { deadline, max_reply: 1 << 20, args: vec![format!("{MISBEHAVE_ARG}{kind}")], ..Bounds::default() }
}

#[cfg(target_os = "linux")]
fn thread_names() -> Vec<String> {
    std::fs::read_dir("/proc/self/task")
        .unwrap()
        .flatten()
        .map(|entry| {
            std::fs::read_to_string(entry.path().join("comm"))
                .map(|s| s.trim_end_matches('\n').to_owned())
                .unwrap_or_default()
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn reaper_count(names: &[String]) -> usize {
    names.iter().filter(|name| name.as_str() == ecad_isolation::linux::REAPER_THREAD_NAME).count()
}

#[cfg(target_os = "linux")]
fn children() -> Vec<String> {
    let me = std::process::id().to_string();
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.path().join("stat")).ok())
        .filter(|stat| stat.rsplit(')').next().and_then(|r| r.split_whitespace().nth(1)) == Some(me.as_str()))
        .collect()
}

#[test]
fn concurrent_failures_leak_nothing() {
    let program: std::path::PathBuf = env!("CARGO_BIN_EXE_ecad").into();
    #[cfg(target_os = "linux")]
    let before_warmup = thread_names();
    #[cfg(target_os = "linux")]
    assert_eq!(reaper_count(&before_warmup), 0, "reaper must not exist before first worker spawn: {before_warmup:?}");

    assert!(worker::run(&program, b"x", &bounds("reply-fail", Duration::from_secs(5))).is_err());

    #[cfg(target_os = "linux")]
    let baseline = thread_names();
    #[cfg(target_os = "linux")]
    {
        assert_eq!(reaper_count(&baseline), 1, "expected exactly one named reaper thread: {baseline:?}");
        assert_eq!(
            baseline.len(),
            before_warmup.len() + 1,
            "warm-up must add only the single reaper thread (before: {before_warmup:?}, baseline: {baseline:?})"
        );
    }

    let kinds = ["hang", "noread", "reply-hang", "flood", "cancel", "reply-fail"];
    for wave in 0..2 {
        let mut handles = Vec::new();
        let wave_start = Instant::now();
        for (idx, kind) in kinds.iter().enumerate() {
            let prog = program.clone();
            let kind = (*kind).to_owned();
            handles.push(std::thread::spawn(move || {
                let start = Instant::now();
                let res = if kind == "cancel" {
                    let cancel = Arc::new(AtomicBool::new(false));
                    let c = cancel.clone();
                    let trigger = std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(120));
                        c.store(true, Ordering::Relaxed);
                    });
                    let b = Bounds { cancel: Some(cancel), ..bounds("hang", Duration::from_secs(60)) };
                    let r = worker::run(&prog, b"x", &b);
                    trigger.join().unwrap();
                    r
                } else {
                    let request = if kind == "noread" { vec![b'x'; 4 << 20] } else { b"x".to_vec() };
                    worker::run(&prog, &request, &bounds(&kind, Duration::from_secs(1)))
                };
                let elapsed = start.elapsed();
                assert!(res.is_err(), "wave {wave} worker {idx} ({kind}) unexpectedly succeeded");
                assert!(
                    elapsed < Duration::from_secs(15),
                    "wave {wave} worker {idx} ({kind}) exceeded bound: {elapsed:?}"
                );
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        assert!(wave_start.elapsed() < Duration::from_secs(20), "wave {wave} took too long");
    }

    assert_eq!(worker::detached_threads(), 0, "every pipe thread finished and was joined");
    #[cfg(target_os = "linux")]
    {
        let after = thread_names();
        assert_eq!(reaper_count(&after), 1, "reaper thread count changed: {after:?}");
        assert_eq!(
            after.len(),
            baseline.len(),
            "no extra thread left running (baseline: {baseline:?}, after: {after:?})"
        );
        assert!(children().is_empty(), "no worker left, not even a zombie: {:?}", children());
    }
}
