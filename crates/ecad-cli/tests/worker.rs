//! The contained workbook worker (M9, F04), exercised through the real `ecad` binary on the
//! real operating system: containment probes against controlled fixtures, actual resource
//! limits, every way a worker can fail, and hostile input. Nothing here touches real user
//! data or another system: the fixtures are this test's own files, sockets and pipes.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use ecad_exchange::worker::{self, Bounds, FAIL_CONTAINMENT_ARG, MISBEHAVE_ARG};
use ecad_isolation::Limits;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn program() -> PathBuf {
    env!("CARGO_BIN_EXE_ecad").into()
}

fn misbehaving(kind: &str, deadline: Duration) -> Bounds {
    Bounds { deadline, max_reply: 1 << 20, args: vec![format!("{MISBEHAVE_ARG}{kind}")], ..Bounds::default() }
}

fn workbook(rows: &[&[&str]]) -> Vec<u8> {
    let mut book = rust_xlsxwriter::Workbook::new();
    let s = book.add_worksheet();
    for (r, row) in rows.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            s.write(r as u32, c as u16, *cell).unwrap();
        }
    }
    book.save_to_buffer().unwrap()
}

/// The same workbook as an `.xlsm`, with a (never run) VBA project in it.
fn with_macros(xlsx: &[u8]) -> Vec<u8> {
    use std::io::{Read, Write};
    let mut zin = zip::ZipArchive::new(std::io::Cursor::new(xlsx)).unwrap();
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    for i in 0..zin.len() {
        let mut e = zin.by_index(i).unwrap();
        let name = e.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        e.read_to_end(&mut bytes).unwrap();
        w.start_file(name, o).unwrap();
        w.write_all(&bytes).unwrap();
    }
    w.start_file("xl/vbaProject.bin", o).unwrap();
    w.write_all(b"\xd0\xcf\x11\xe0 Attribute VB_Name = \"Module1\" Sub AutoOpen(): Shell \"calc\": End Sub").unwrap();
    w.finish().unwrap().into_inner()
}

#[test]
fn a_legitimate_workbook_parses_in_the_contained_worker() {
    if !worker::supported() {
        return;
    }
    let good = workbook(&[&["Order number", "Description"], &["EX-CT-9", "Contactor"]]);
    let x = worker::exchange(&program(), &good, &Bounds::default()).unwrap();
    assert!(x.exit.as_ref().is_some_and(|e| e.success), "{:?}", x.exit);
    let sheets = worker::run(&program(), &good, &Bounds::default()).unwrap();
    assert_eq!(sheets[0].rows.len(), 2);
    assert_eq!(sheets[0].rows[1].1[0].text, "EX-CT-9");
    eprintln!("containment: {}", x.containment);
}

#[test]
fn a_macro_workbook_parses_and_its_macros_are_never_run() {
    if !worker::supported() {
        return;
    }
    let xlsm = with_macros(&workbook(&[&["Order number"], &["EX-CT-9"]]));
    let notes = ecad_exchange::products::precheck_workbook(&xlsm).unwrap();
    assert!(notes.iter().any(|n| n.contains("macros: ignored")), "{notes:?}");
    let sheets = worker::run(&program(), &xlsm, &Bounds::default()).unwrap();
    assert_eq!(sheets[0].rows[1].1[0].text, "EX-CT-9");
}

#[test]
fn a_worker_that_cant_be_contained_is_refused_on_both_sides() {
    if !worker::supported() {
        return;
    }
    let good = workbook(&[&["Order number"], &["EX-CT-9"]]);
    // The worker's own check fails: it answers with a refusal and fails.
    let b = Bounds { args: vec![FAIL_CONTAINMENT_ARG.into()], ..Bounds::default() };
    let e = worker::run(&program(), &good, &b).unwrap_err();
    assert!(e.contains("can't be contained"), "{e}");
    // The parent's verification fails: the worker is never started (Linux) or resumed
    // (Windows).
    let b = Bounds { fail_verification_for_test: true, ..Bounds::default() };
    let e = worker::run(&program(), &good, &b).unwrap_err();
    assert!(e.contains("could not be"), "{e}");
}

#[test]
fn without_a_worker_a_workbook_is_refused() {
    worker::use_worker(None);
    let e = worker::read_workbook(&workbook(&[&["x"]])).unwrap_err();
    assert!(e.contains("no import worker") || e.contains("only on Windows and Linux"), "{e}");
}

/// The fixtures a probe tries to reach; all this test's own.
struct Fixtures {
    _dir: tempfile::TempDir,
    targets: ecad_isolation::probe::Targets,
    tcp: std::net::TcpListener,
    udp: std::net::UdpSocket,
    #[cfg(unix)]
    _unix: std::os::unix::net::UnixListener,
    #[cfg(target_os = "linux")]
    _abstract: std::os::unix::net::UnixListener,
    #[cfg(windows)]
    _pipe: ecad_isolation::windows::PipeServer,
    #[cfg(windows)]
    _inheritable: std::fs::File,
}

fn fixtures() -> Fixtures {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("secret.txt");
    std::fs::write(&file, b"controlled test secret").unwrap();
    let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    tcp.set_nonblocking(true).unwrap();
    let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    udp.set_nonblocking(true).unwrap();
    let mut targets = ecad_isolation::probe::Targets {
        file: file.display().to_string(),
        dir: dir.path().display().to_string(),
        tcp: tcp.local_addr().unwrap().port(),
        udp: udp.local_addr().unwrap().port(),
        ..Default::default()
    };
    #[cfg(unix)]
    let unix = {
        let p = dir.path().join("probe.sock");
        targets.unix = p.display().to_string();
        std::os::unix::net::UnixListener::bind(&p).unwrap()
    };
    #[cfg(target_os = "linux")]
    let abstract_listener = {
        use std::os::linux::net::SocketAddrExt;
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let name =
            format!("ecad-probe-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        targets.abstract_name = name.clone();
        let a = std::os::unix::net::SocketAddr::from_abstract_name(name.as_bytes()).unwrap();
        std::os::unix::net::UnixListener::bind_addr(&a).unwrap()
    };
    #[cfg(windows)]
    let (pipe, inheritable) = {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!(r"\\.\pipe\ecad-probe-{}-{n}", std::process::id());
        targets.pipe = name.clone();
        let pipe = ecad_isolation::windows::pipe_server(&name).unwrap();
        let f = std::fs::File::open(&file).unwrap();
        targets.handle = ecad_isolation::windows::make_inheritable(&f).unwrap();
        (pipe, f)
    };
    Fixtures {
        _dir: dir,
        targets,
        tcp,
        udp,
        #[cfg(unix)]
        _unix: unix,
        #[cfg(target_os = "linux")]
        _abstract: abstract_listener,
        #[cfg(windows)]
        _pipe: pipe,
        #[cfg(windows)]
        _inheritable: inheritable,
    }
}

fn probe(f: &Fixtures) -> serde_json::Value {
    let b = Bounds { max_reply: 1 << 20, args: vec![format!("{MISBEHAVE_ARG}probe")], ..Bounds::default() };
    let x = worker::exchange(&program(), f.targets.to_text().as_bytes(), &b).unwrap();
    let reply = x.reply.unwrap();
    let text = String::from_utf8_lossy(&reply).into_owned();
    assert!(x.exit.as_ref().is_some_and(|e| e.success), "{:?} after:\n{text}", x.exit);
    let last = text.lines().last().unwrap_or_default();
    serde_json::from_str(last).unwrap_or_else(|e| panic!("{e}: {text}"))
}

#[test]
fn the_contained_worker_reaches_no_files_network_ipc_or_processes() {
    if !worker::supported() {
        return;
    }
    let f = fixtures();
    let v = probe(&f);
    eprintln!("{}", serde_json::to_string_pretty(&v).unwrap());
    assert_eq!(v["contained"], true, "{v}");
    if cfg!(windows) {
        assert!(
            v["containment"]
                .as_str()
                .is_some_and(|s| s.contains("less privileged AppContainer (confirmed by its token)")),
            "{v}"
        );
    }
    let mut expected =
        vec!["read-file", "list-dir", "write-file", "tcp-connect", "tcp-listen", "udp-send", "spawn-process"];
    if cfg!(unix) {
        expected.push("unix-socket");
    }
    if cfg!(target_os = "linux") {
        expected.extend([
            "abstract-socket",
            "spawn-thread",
            "sysv-msgget",
            "sysv-shmget",
            "sysv-semget",
            "netlink-socket",
            "udp-socket",
            "unix-socket-raw",
            "fork",
            "memfd",
            "ptrace",
            "signal-parent",
            "dup-descriptor",
            "pipe",
            "exec-memory",
            "ioctl",
        ]);
    }
    if cfg!(windows) {
        expected.extend(["named-pipe", "user-profile"]);
    }
    for name in expected {
        let c = &v["checks"][name];
        assert_eq!(c["allowed"], false, "{name} must be refused: {c}");
    }
    // Nothing reached the fixtures.
    assert!(f.tcp.accept().is_err(), "no TCP connection arrived");
    let mut buf = [0u8; 16];
    std::thread::sleep(Duration::from_millis(200));
    assert!(f.udp.recv_from(&mut buf).is_err(), "no UDP datagram arrived");
    assert!(!std::path::Path::new(&f.targets.dir).join("written-by-worker").exists());
    assert_eq!(std::fs::read(&f.targets.file).unwrap(), b"controlled test secret");
}

#[cfg(target_os = "linux")]
#[test]
fn on_linux_an_inherited_descriptor_is_refused() {
    // A shell keeps descriptor 5 open on a file and starts the worker: it refuses.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("secret.txt");
    std::fs::write(&file, b"secret").unwrap();
    let out = std::process::Command::new("/bin/sh")
        .args(["-c", "exec 5<\"$1\"; exec \"$0\" --table-worker", program().to_str().unwrap(), file.to_str().unwrap()])
        .env_clear()
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(3), "{text}");
    assert!(text.contains("inherited descriptors") && text.contains("5"), "{text}");
}

#[test]
fn memory_is_limited_by_the_operating_system() {
    if !worker::supported() {
        return;
    }
    let limit: u64 = 512 << 20;
    let b = Bounds {
        limits: Limits { memory: limit, cpu: Duration::from_secs(30) },
        ..misbehaving("memory", Duration::from_secs(60))
    };
    let e = worker::run(&program(), b"x", &b).unwrap_err();
    let got: u64 =
        e.trim_start_matches("allocated ").trim_end_matches(" bytes").parse().unwrap_or_else(|_| panic!("{e}"));
    eprintln!("allocated {} MB under a {} MB limit", got >> 20, limit >> 20);
    assert!(got < limit, "{got} bytes reserved under a {limit} byte limit");
}

#[test]
fn cpu_time_is_limited_by_the_operating_system() {
    if !worker::supported() {
        return;
    }
    let b = Bounds {
        limits: Limits { memory: 1 << 30, cpu: Duration::from_secs(1) },
        ..misbehaving("spin", Duration::from_secs(60))
    };
    let start = Instant::now();
    let x = worker::exchange(&program(), b"x", &b).unwrap();
    let took = start.elapsed();
    eprintln!("stopped after {took:?}: {:?}", x.exit);
    assert!(took < Duration::from_secs(30), "the CPU limit, not the 60 s deadline, stopped it: {took:?}");
    assert!(x.exit.is_some_and(|e| !e.success));
}

#[test]
fn a_hung_worker_is_killed_at_the_deadline() {
    let start = Instant::now();
    let e = worker::run(&program(), b"x", &misbehaving("hang", Duration::from_secs(2))).unwrap_err();
    assert!(e.contains("took over 2 s"), "{e}");
    assert!(start.elapsed() < Duration::from_secs(8), "bounded: {:?}", start.elapsed());
}

#[test]
fn a_worker_that_never_reads_its_request_is_killed_at_the_deadline() {
    // Far more than a pipe holds: the parent's writer blocks until the worker is gone.
    let request = vec![b'x'; 8 << 20];
    let start = Instant::now();
    let e = worker::run(&program(), &request, &misbehaving("noread", Duration::from_secs(2))).unwrap_err();
    assert!(e.contains("took over 2 s"), "{e}");
    assert!(start.elapsed() < Duration::from_secs(8), "bounded: {:?}", start.elapsed());
}

#[test]
fn excessive_output_is_cut_off_and_the_worker_killed() {
    let start = Instant::now();
    let e = worker::run(&program(), b"x", &misbehaving("flood", Duration::from_secs(20))).unwrap_err();
    assert!(e.contains("too big"), "{e}");
    assert!(start.elapsed() < Duration::from_secs(15), "bounded: {:?}", start.elapsed());
}

#[test]
fn malformed_and_out_of_bounds_replies_are_refused() {
    let e = worker::run(&program(), b"x", &misbehaving("garbage", Duration::from_secs(30))).unwrap_err();
    assert!(e.contains("isn't one"), "{e}");
    let b = Bounds { max_reply: 64 << 20, ..misbehaving("huge-sheet", Duration::from_secs(30)) };
    let e = worker::run(&program(), b"x", &b).unwrap_err();
    assert!(e.contains("out of bounds"), "{e}");
}

#[test]
fn a_valid_reply_from_a_worker_that_then_hangs_or_fails_is_refused() {
    let start = Instant::now();
    let e = worker::run(&program(), b"x", &misbehaving("reply-hang", Duration::from_secs(2))).unwrap_err();
    assert!(e.contains("took over") || e.contains("didn't exit"), "{e}");
    assert!(start.elapsed() < Duration::from_secs(8));
    let e = worker::run(&program(), b"x", &misbehaving("reply-fail", Duration::from_secs(30))).unwrap_err();
    assert!(e.contains("failed") && e.contains("not used"), "{e}");
}

#[test]
fn a_crash_costs_only_the_import() {
    if !worker::supported() {
        return;
    }
    let e = worker::run(&program(), worker::CRASH_FOR_TEST, &Bounds::default()).unwrap_err();
    assert!(e.contains("failed"), "{e}");
}

#[test]
fn cancelling_stops_the_worker_at_once() {
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let c = cancel.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        c.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let start = Instant::now();
    let b = Bounds { cancel: Some(cancel), ..misbehaving("hang", Duration::from_secs(60)) };
    let e = worker::run(&program(), b"x", &b).unwrap_err();
    t.join().unwrap();
    assert!(e.contains("cancelled"), "{e}");
    assert!(start.elapsed() < Duration::from_secs(8));
}

#[test]
fn hostile_workbooks_are_refused_in_the_worker() {
    if !worker::supported() {
        return;
    }
    let sparse = {
        use std::io::Write;
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        w.start_file("[Content_Types].xml", o).unwrap();
        w.write_all(b"<Types/>").unwrap();
        w.start_file("xl/worksheets/sheet1.xml", o).unwrap();
        w.write_all(
            b"<worksheet><sheetData><row r=\"9999999\"><c r=\"A9999999\"><v>1</v></c></row></sheetData></worksheet>",
        )
        .unwrap();
        w.finish().unwrap().into_inner()
    };
    assert!(worker::run(&program(), &sparse, &Bounds::default()).unwrap_err().contains("row"));
    assert!(worker::run(&program(), b"PK\x03\x04 garbage", &Bounds::default()).is_err());
    assert!(worker::run(&program(), &[0xffu8; 4096], &Bounds::default()).is_err());
}

/// A handle the parent made inheritable doesn't reach the worker: only its two pipes do.
#[cfg(windows)]
#[test]
fn on_windows_no_handle_beyond_the_pipes_is_inherited() {
    let f = fixtures();
    let o = ecad_isolation::Options { limits: ecad_isolation::MAX_LIMITS, fail_verification_for_test: false };
    let args = vec![worker::WORKER_ARG.to_owned(), format!("{MISBEHAVE_ARG}noread")];
    let mut s = ecad_isolation::spawn(&program(), &args, &o).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(s.process.try_wait().unwrap().is_none(), "running");
    assert!(
        !s.process.holds_handle_for_test(f.targets.handle, &f._inheritable),
        "the inheritable file handle wasn't inherited"
    );
    let _ = s.process.kill(Duration::from_secs(5));
}

/// A program that itself inherited a descriptor without close-on-exec (a launcher's, a build
/// tool's job server) still imports: the descriptor is closed in the worker before it runs,
/// and the worker's own check stays satisfied.
#[cfg(target_os = "linux")]
#[test]
fn on_linux_a_parent_s_inherited_descriptor_never_reaches_the_worker() {
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("lib");
    let ecad = program();
    let ok = std::process::Command::new(&ecad)
        .args(["library", "create", lib.to_str().unwrap(), "Company"])
        .status()
        .unwrap();
    assert!(ok.success());
    let list = dir.path().join("list.xlsx");
    std::fs::write(&list, workbook(&[&["Order number", "Description"], &["EX-CT-9", "Contactor"]])).unwrap();
    let secret = dir.path().join("secret.txt");
    std::fs::write(&secret, b"secret").unwrap();
    let out = std::process::Command::new("/bin/sh")
        .args([
            "-c",
            "exec 7<\"$1\"; exec \"$0\" library import \"$2\" \"$3\" --source Example",
            ecad.to_str().unwrap(),
            secret.to_str().unwrap(),
            lib.to_str().unwrap(),
            list.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{text}");
    assert!(text.contains("1 added"), "{text}");
}
