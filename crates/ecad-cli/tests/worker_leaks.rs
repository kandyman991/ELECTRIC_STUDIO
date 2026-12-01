//! Repeated worker failures leave nothing behind (M9, F04): no pipe thread left running, no
//! worker process, and (Linux, where it can be counted) no extra thread or child. Its own test
//! binary, so nothing else runs beside it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use ecad_exchange::worker::{self, Bounds, MISBEHAVE_ARG};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

fn bounds(kind: &str, deadline: Duration) -> Bounds {
    Bounds { deadline, max_reply: 1 << 20, args: vec![format!("{MISBEHAVE_ARG}{kind}")], ..Bounds::default() }
}

#[cfg(target_os = "linux")]
#[path = "support/worker_threads.rs"]
mod worker_threads;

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
fn repeated_timeouts_and_cancellations_leak_nothing() {
    let program: std::path::PathBuf = env!("CARGO_BIN_EXE_ecad").into();
    #[cfg(target_os = "linux")]
    let before_warmup = worker_threads::threads();
    #[cfg(target_os = "linux")]
    assert_eq!(
        worker_threads::reaper_count(&before_warmup),
        0,
        "reaper must not exist before first worker spawn: {before_warmup:?}"
    );

    // Warm up once to initialize the single persistent reaper thread and verify its exact identity.
    assert!(worker::run(&program, b"x", &bounds("reply-fail", Duration::from_secs(5))).is_err());

    assert_eq!(worker::detached_threads(), 0, "warm-up pipe threads finished and were joined");
    #[cfg(target_os = "linux")]
    let baseline = worker_threads::after_warmup(&before_warmup);

    for round in 0..4 {
        for kind in ["hang", "noread", "reply-hang", "flood"] {
            let request = if kind == "noread" { vec![b'x'; 4 << 20] } else { b"x".to_vec() };
            assert!(worker::run(&program, &request, &bounds(kind, Duration::from_secs(1))).is_err(), "{kind}");
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            c.store(true, Ordering::Relaxed);
        });
        let b = Bounds { cancel: Some(cancel), ..bounds("hang", Duration::from_secs(60)) };
        assert!(worker::run(&program, b"x", &b).unwrap_err().contains("cancelled"), "round {round}");
        t.join().unwrap();
    }
    assert_eq!(worker::detached_threads(), 0, "every pipe thread finished and was joined");
    #[cfg(target_os = "linux")]
    {
        worker_threads::after_cleanup(&baseline);
        assert!(children().is_empty(), "no worker left, not even a zombie: {:?}", children());
    }
}
