//! The contained workbook worker (M9, F04), exercised through the real binary: the parent's
//! single deadline, kill-and-reap, reply bounds, crashes and hostile input, and on Linux the
//! containment itself (no files, no network, no processes). On other systems workbook import
//! is refused.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use ecad_exchange::worker::{self, Bounds};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn program() -> PathBuf {
    env!("CARGO_BIN_EXE_ecad").into()
}

fn misbehaving(kind: &str, deadline: Duration, max_reply: u64) -> Bounds {
    Bounds { deadline, max_reply, args: vec![format!("{}{kind}", worker::MISBEHAVE_ARG)] }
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

#[test]
fn a_hung_worker_is_killed_at_the_deadline() {
    let start = Instant::now();
    let e = worker::run(&program(), b"x", &misbehaving("hang", Duration::from_secs(2), 1 << 20)).unwrap_err();
    assert!(e.contains("took over 2 s"), "{e}");
    assert!(start.elapsed() < Duration::from_secs(6), "bounded: {:?}", start.elapsed());
}

#[test]
fn a_worker_that_never_reads_its_request_is_killed_at_the_deadline() {
    // Far more than a pipe holds: the parent's writer blocks until the worker is gone.
    let request = vec![b'x'; 8 << 20];
    let start = Instant::now();
    let e = worker::run(&program(), &request, &misbehaving("noread", Duration::from_secs(2), 1 << 20)).unwrap_err();
    assert!(e.contains("took over 2 s"), "{e}");
    assert!(start.elapsed() < Duration::from_secs(6), "bounded: {:?}", start.elapsed());
}

#[test]
fn excessive_output_is_cut_off_and_the_worker_killed() {
    let start = Instant::now();
    let e = worker::run(&program(), b"x", &misbehaving("flood", Duration::from_secs(20), 1 << 20)).unwrap_err();
    assert!(e.contains("too big"), "{e}");
    assert!(start.elapsed() < Duration::from_secs(15), "bounded: {:?}", start.elapsed());
}

#[test]
fn a_reply_out_of_bounds_is_refused() {
    let e = worker::run(&program(), b"x", &misbehaving("huge-sheet", Duration::from_secs(30), 64 << 20)).unwrap_err();
    assert!(e.contains("out of bounds"), "{e}");
}

#[test]
fn a_crash_costs_only_the_import() {
    if !worker::supported() {
        return;
    }
    let e = worker::run(&program(), worker::CRASH_FOR_TEST, &Bounds::default()).unwrap_err();
    assert!(e.contains("stopped the import worker"), "{e}");
}

#[cfg(target_os = "linux")]
#[test]
fn on_linux_the_worker_has_no_files_network_or_processes() {
    let reply = std::process::Command::new(program())
        .args([worker::WORKER_ARG, &format!("{}probe", worker::MISBEHAVE_ARG)])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&reply.stdout).unwrap();
    assert_eq!(v["contained"], true, "Landlock fully enforced and limits set: {v}");
    assert_eq!(v["file"], false, "no file can be opened: {v}");
    assert_eq!(v["write"], false, "no file can be written: {v}");
    assert_eq!(v["net"], false, "no TCP connection: {v}");
    assert_eq!(v["exec"], false, "no program can be started: {v}");
}

#[cfg(target_os = "linux")]
#[test]
fn on_linux_workbooks_parse_in_the_contained_worker_and_hostile_ones_are_refused() {
    let good = workbook(&[&["Order number", "Description"], &["EX-CT-9", "Contactor"]]);
    let sheets = worker::run(&program(), &good, &Bounds::default()).unwrap();
    assert_eq!(sheets[0].rows.len(), 2);
    // Not admitted in the worker either: a sheet naming a far-away cell, garbage.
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

#[cfg(not(target_os = "linux"))]
#[test]
fn elsewhere_workbook_import_is_refused() {
    worker::use_worker(Some(program()));
    let good = workbook(&[&["Order number"], &["EX-CT-9"]]);
    let e = worker::read_workbook(&good).unwrap_err();
    assert!(e.contains("only on Linux"), "{e}");
    // And the worker itself refuses to parse uncontained.
    let e = worker::run(&program(), &good, &Bounds::default()).unwrap_err();
    assert!(e.contains("can't contain itself"), "{e}");
}
