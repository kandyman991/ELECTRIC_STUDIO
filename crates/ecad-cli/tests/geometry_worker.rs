//! The contained DXF/SVG import worker (C2.4, C2.5), exercised through the real `ecad` binary:
//! the `import-geometry` preview, the worker started as `--geometry-worker` under containment,
//! hostile and malformed input refused, a crash and a deadline costing only the import.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/c2");

fn program() -> PathBuf {
    env!("CARGO_BIN_EXE_ecad").into()
}

fn ecad(args: &[&str]) -> std::process::Output {
    Command::new(program()).args(args).output().unwrap()
}

fn fixture(name: &str) -> String {
    format!("{FIXTURES}/{name}")
}

#[test]
fn import_geometry_previews_in_the_contained_worker_and_refuses_hostile_files() {
    if !ecad_isolation::supported() {
        return;
    }
    let out = ecad(&["import-geometry", &fixture("motor-protector.dxf"), "--json"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["report"]["units"], "mm");
    assert_eq!(v["report"]["unsupported"]["Spline"], 1);
    assert!(v["shapes"].as_u64().unwrap() > 0);

    let out = ecad(&["import-geometry", &fixture("malicious.svg")]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("disabled: scripts"), "{text}");

    for refused in ["entity-bomb.svg", "block-loop.dxf"] {
        let out = ecad(&["import-geometry", &fixture(refused)]);
        assert_eq!(out.status.code(), Some(2), "{refused}: {}", String::from_utf8_lossy(&out.stdout));
    }
    let out = ecad(&["import-geometry", &fixture("pixels.svg")]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("unknown"), "px is never taken as mm");
    let out = ecad(&["import-geometry", &fixture("pixels.svg"), "--scale", "-1"]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn the_worker_is_contained_and_a_crash_or_deadline_costs_only_the_import() {
    if !ecad_isolation::supported() {
        return;
    }
    ecad_view::worker::use_worker(program());
    let svg = std::fs::read(fixture("safety-relay.svg")).unwrap();
    // The worker answers under containment.
    let request = ecad_view::worker::geometry_request(&svg, "safety-relay.svg", None);
    let bounds = ecad_exchange::worker::Bounds {
        deadline: Duration::from_secs(60),
        max_reply: 1 << 20,
        limits: ecad_editor::geometry_import::LIMITS,
        args: vec![ecad_editor::geometry_import::LIMITS.arg()],
        ..ecad_exchange::worker::Bounds::default()
    };
    let x = ecad_exchange::worker::exchange_as(&program(), ecad_view::worker::GEOMETRY_ARG, &request, &bounds).unwrap();
    assert!(x.exit.as_ref().is_some_and(|e| e.success), "{:?}", x.exit);
    assert!(!x.containment.is_empty());
    eprintln!("containment: {}", x.containment);
    let imported = ecad_editor::geometry_import::import(&svg, "safety-relay.svg", None).unwrap();
    assert_eq!(imported.items.len(), 6);
    // A crash and a deadline are reported, nothing used.
    let crash = ecad_editor::geometry_import::import(&svg, ecad_view::worker::CRASH_FOR_TEST, None).unwrap_err();
    assert!(crash.contains("failed") || crash.contains("didn't exit"), "{crash}");
    let slow = ecad_editor::geometry_import::import_with(&svg, "slow.svg", None, Duration::from_millis(1), Vec::new())
        .unwrap_err();
    assert!(slow.contains("took over"), "{slow}");
    // A request the worker can't read is answered with an error, not a guess.
    let junk = ecad_editor::geometry_import::import(b"\x00\x01not a drawing", "junk.dxf", None);
    assert!(junk.is_err() || junk.unwrap().items.is_empty());
}
