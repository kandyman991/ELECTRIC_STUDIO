//! The `ecad` binary as a script or CI job would run it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use std::path::Path;
use std::process::{Command, Output};

fn ecad(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ecad")).args(args).output().unwrap()
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// A person allows trusted automation classes in the app (the desktop session) and saves.
fn allow(dir: &str, classes: &[ecad_model::policy::AutomationClass]) {
    let mut s = ecad_editor::session::Session::open(Path::new(dir)).unwrap();
    s.handle(ecad_editor::session::UiEvent::SetAutomation { classes: classes.to_vec() });
    s.handle(ecad_editor::session::UiEvent::Save);
    assert!(s.frame(None, [0, 0, 0]).status.starts_with("Saved"), "{}", s.frame(None, [0, 0, 0]).status);
}

fn sample(dir: &Path, kind: &str) -> String {
    let p = dir.join(kind);
    let s = p.to_str().unwrap().to_owned();
    assert!(ecad(&["new-sample", &s, kind]).status.success());
    s
}

#[test]
fn check_exits_by_what_it_finds() {
    let dir = tempfile::tempdir().unwrap();
    let start = sample(dir.path(), "start");
    let o = ecad(&["check", &start]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).ends_with("0 errors, 0 warnings\n"), "{}", text(&o));

    // Warnings pass, unless --strict.
    let plc = sample(dir.path(), "plc");
    assert_eq!(ecad(&["check", &plc]).status.code(), Some(0));
    assert_eq!(ecad(&["check", &plc, "--strict"]).status.code(), Some(1));

    let o = ecad(&["check", &plc, "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!((v["pages"].as_u64(), v["errors"].as_u64()), (Some(3), Some(0)));
    let first = &v["checks"][0];
    assert_eq!(first["severity"], "warning");
    assert!(first["target"]["kind"] == "function" || first["target"]["kind"] == "connection", "{first}");
}

#[test]
fn requirements_reads_a_legacy_project_without_editing_it() {
    let dir = tempfile::tempdir().unwrap();
    let conveyor = sample(dir.path(), "conveyor");
    let project = Path::new(&conveyor);
    let before = ecad_project::state::committed(project).unwrap();
    let output = ecad(&["requirements", &conveyor, "section==PWR", "--json"]);
    assert!(output.status.success(), "{}", text(&output));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result, serde_json::json!({ "requirements": [], "next": null }));
    assert_eq!(ecad_project::state::committed(project).unwrap(), before);
}

#[test]
fn export_writes_what_only_asks_for() {
    let dir = tempfile::tempdir().unwrap();
    let plc = sample(dir.path(), "plc");
    let out = dir.path().join("out");
    let o = ecad(&["export", &plc, out.to_str().unwrap(), "--only", "pdf,reports"]);
    assert!(o.status.success(), "{}", text(&o));
    let mut names: Vec<String> =
        std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "bom.csv",
            "devices-without-parts.csv",
            "drawings.pdf",
            "plc-io-list.csv",
            "table-of-contents.csv",
            "terminal-diagram.csv",
            "tia-plc-tags.xlsx",
            "wire-list.csv"
        ]
    );
    // SVG is an export format since C0; an unknown one is still refused.
    let o = ecad(&["export", &plc, out.to_str().unwrap(), "--only", "gif"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("unknown format `gif`"), "{}", text(&o));
    let o = ecad(&["export", &plc, out.to_str().unwrap(), "--only", "svg"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(out.join("page-1.svg").is_file());
}

#[test]
fn tia_tags_go_out_and_renamed_symbols_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let plc = sample(dir.path(), "plc");
    let out = dir.path().join("out");
    assert!(ecad(&["export", &plc, out.to_str().unwrap(), "--only", "reports"]).status.success());
    let bytes = std::fs::read(out.join("tia-plc-tags.xlsx")).unwrap();
    let mut tags = ecad_exchange::tia::read_xlsx(&bytes).unwrap().tags;
    let door = tags.iter_mut().find(|t| t.address == "%I0.0").unwrap();
    assert_eq!(door.name, "Door_Closed");
    door.name = "Guard_Door_Closed".into();
    tags.push(ecad_exchange::tia::Tag { name: "Spare".into(), address: "%I7.7".into(), ..tags[0].clone() });
    let file = dir.path().join("from-tia.xlsx");
    std::fs::write(&file, ecad_exchange::tia::to_xlsx(&tags).unwrap()).unwrap();
    // Without --apply a dry run; outside the automation scope, refused.
    let o = ecad(&["import-tia", &plc, file.to_str().unwrap()]);
    assert!(o.status.success() && text(&o).contains("dry run"), "{}", text(&o));
    let o = ecad(&["import-tia", &plc, file.to_str().unwrap(), "--apply"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    allow(&plc, &[ecad_model::policy::AutomationClass::Import]);
    let o = ecad(&["import-tia", &plc, file.to_str().unwrap(), "--apply"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("no channel at %I7.7 Spare"), "{}", text(&o));
    assert!(text(&o).contains("updated 1 PLC channels"), "{}", text(&o));
    let csv = String::from_utf8(ecad(&["report", &plc, "plc-io-list"]).stdout).unwrap();
    assert!(csv.contains("-KF1,0,DI,I0.0,Guard_Door_Closed,"), "{csv}");
    // A file that isn't a tag table fails without touching the project.
    let o = ecad(&["import-tia", &plc, out.join("bom.csv").to_str().unwrap(), "--apply"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    // Exporting a project without PLC into the same folder removes the older table.
    let start = sample(dir.path(), "start");
    let o = ecad(&["export", &start, out.to_str().unwrap(), "--only", "reports"]);
    assert!(text(&o).contains("removed the older tia-plc-tags.xlsx"), "{}", text(&o));
    assert!(!out.join("tia-plc-tags.xlsx").exists());
}

#[test]
fn a_dxf_goes_behind_a_page_and_comes_off_again() {
    let dir = tempfile::tempdir().unwrap();
    let start = sample(dir.path(), "start");
    // A drawing to trace: one of Electric Studio's own pages, exported as DXF.
    let out = dir.path().join("out");
    assert!(ecad(&["export", &start, out.to_str().unwrap(), "--only", "dxf"]).status.success());
    let dxf = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|x| x == "dxf"))
        .unwrap();
    allow(&start, &[ecad_model::policy::AutomationClass::Import]);
    let o = ecad(&["import-dxf", &start, "#1", dxf.to_str().unwrap(), "--apply"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("1:1 as drawn"), "{}", text(&o));
    let underlays = Path::new(&start).join("underlays");
    assert_eq!(std::fs::read_dir(&underlays).unwrap().count(), 1);
    // The check doesn't see it; the export doesn't draw it.
    assert!(ecad(&["check", &start]).status.success());
    let o = ecad(&["import-dxf", &start, "Z9", dxf.to_str().unwrap(), "--apply"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("no page `Z9`"), "{}", text(&o));
    assert!(ecad(&["remove-underlay", &start, "#1", "--apply"]).status.success());
    assert_eq!(std::fs::read_dir(&underlays).unwrap().count(), 0);
    assert_eq!(ecad(&["remove-underlay", &start, "#1", "--apply"]).status.code(), Some(2));
}

#[test]
fn a_dwg_and_chosen_units_go_through_the_worker() {
    let dir = tempfile::tempdir().unwrap();
    let start = sample(dir.path(), "start");
    let out = dir.path().join("out");
    assert!(ecad(&["export", &start, out.to_str().unwrap(), "--only", "dwg"]).status.success());
    let dwg = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|x| x == "dwg"))
        .unwrap();
    // The DWG reader runs only in a worker process: `ecad` starts a copy of itself.
    allow(&start, &[ecad_model::policy::AutomationClass::Import]);
    let o = ecad(&["import-dxf", &start, "#1", dwg.to_str().unwrap(), "--apply"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("in mm, 1:1 as drawn"), "{}", text(&o));
    // Chosen units win over the file's.
    let o = ecad(&["import-dxf", &start, "#1", dwg.to_str().unwrap(), "--units", "inch", "--apply"]);
    assert!(text(&o).contains("in inch as chosen") && text(&o).contains("shrunk"), "{}", text(&o));
    let o = ecad(&["import-dxf", &start, "#1", dwg.to_str().unwrap(), "--units", "furlong"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("unknown unit `furlong`"), "{}", text(&o));
    assert_eq!(ecad(&["check", &start, "--units", "mm"]).status.code(), Some(2), "--units is only for import-dxf");
}

#[test]
fn a_crash_while_reading_a_drawing_costs_only_that_import() {
    // The worker is this crate's `ecad` program; the test harness can't be one.
    ecad_view::worker::use_worker(env!("CARGO_BIN_EXE_ecad").into());
    let e = ecad_view::worker::import_underlay(b"anything", ecad_view::worker::CRASH_FOR_TEST).unwrap_err();
    assert!(e.to_string().contains("stopped the import worker"), "{e}");
    // This process carries on, and the next import works.
    let p = ecad_model::sample::start_circuit().unwrap();
    let dxf = ecad_view::page_dxf(&p, ecad_model::sample::PAGE_1).unwrap();
    let imported = ecad_view::worker::import_underlay(dxf.as_bytes(), "page.dxf").unwrap();
    assert!(imported.shapes.lines.len() > 10);
}

#[test]
fn report_prints_one_csv() {
    let dir = tempfile::tempdir().unwrap();
    let plc = sample(dir.path(), "plc");
    let o = ecad(&["report", &plc, "plc-io-list"]);
    assert!(o.status.success());
    let csv = String::from_utf8(o.stdout).unwrap();
    assert!(csv.starts_with("card,channel,kind,address,symbol,comment,wired_to,location\n-KF1,0,DI,I0.0"), "{csv}");
    // An empty report is its header.
    let start = sample(dir.path(), "start");
    assert_eq!(String::from_utf8(ecad(&["report", &start, "plc-io-list"]).stdout).unwrap().lines().count(), 1);
    assert_eq!(ecad(&["report", &start, "motor-list"]).status.code(), Some(2));
}

#[test]
fn usage_errors_exit_with_2() {
    assert_eq!(ecad(&[]).status.code(), Some(2));
    assert_eq!(ecad(&["frobnicate"]).status.code(), Some(2));
    assert_eq!(ecad(&["check"]).status.code(), Some(2));
    assert_eq!(ecad(&["check", "x", "--only", "pdf"]).status.code(), Some(2));
    assert_eq!(ecad(&["check", "/no/such/project"]).status.code(), Some(2));
    let help = ecad(&["--help"]);
    assert!(help.status.success() && text(&help).contains("ecad export <project-dir> <out-dir>"));
    assert!(text(&ecad(&["--version"])).starts_with("ecad "));
}

#[test]
fn numbering_is_listed_reserved_and_renumbering_is_previewed_before_it_applies() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = sample(tmp.path(), "conveyor");
    allow(&dir, &[ecad_model::policy::AutomationClass::Numbering]);
    let o = ecad(&["reserve", &dir, "tag:-K10..-K12", "address:I3.0..I3.3", "--note", "extension", "--apply"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("reserved -K10, -K11, -K12, I3.0"), "{}", text(&o));
    let o = ecad(&["numbering", &dir, "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["reserved"].as_array().unwrap().len(), 7, "{v}");
    assert_eq!(v["reserved"][0]["note"], "extension");
    // Reserving one in use is refused and saves nothing.
    let o = ecad(&["reserve", &dir, "tag:-K1", "--apply"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    let o = ecad(&["unreserve", &dir, "tag:-K12", "--apply"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = ecad(&["retire", &dir, "wire:W999", "--apply"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = ecad(&["reclaim", &dir, "wire:W999", "--apply"]);
    assert!(text(&o).contains("reclaimed wire W999"), "{}", text(&o));
    // A renumbering preview changes nothing; --apply is refused (a global operation).
    let before = std::fs::read(Path::new(&dir).join("project.json")).unwrap();
    let o = ecad(&["renumber", &dir, "pages", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["applied"], false);
    assert_eq!(std::fs::read(Path::new(&dir).join("project.json")).unwrap(), before);
    let o = ecad(&["renumber", &dir, "terminals:-NOPE"]);
    assert_eq!(o.status.code(), Some(2));
    let o = ecad(&["renumber", &dir, "sideways"]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn a_library_is_created_imported_through_the_worker_packaged_and_used() {
    let dir = tempfile::tempdir().unwrap();
    let lib = dir.path().join("lib");
    let l = lib.to_str().unwrap();
    assert!(ecad(&["library", "create", l, "Company"]).status.success());
    // Excel through the table worker (this binary started as a copy of itself).
    let mut book = rust_xlsxwriter::Workbook::new();
    let s = book.add_worksheet();
    for (c, t) in ["Order number", "Description", "Rated current", "Notes"].iter().enumerate() {
        s.write(0, c as u16, *t).unwrap();
    }
    s.write(1, 0, "EX-CT-9").unwrap();
    s.write(1, 1, "Contactor").unwrap();
    s.write(1, 2, "9 A").unwrap();
    s.write(1, 3, "keep me").unwrap();
    s.write(2, 0, 4711).unwrap();
    s.write(2, 1, "Numbered").unwrap();
    let xlsx = dir.path().join("list.xlsx");
    std::fs::write(&xlsx, book.save_to_buffer().unwrap()).unwrap();
    // Workbooks are parsed only where the worker is contained (F04); elsewhere they are
    // refused and the same list comes as CSV.
    let xlsx = if ecad_exchange::worker::supported() {
        xlsx
    } else {
        let o = ecad(&["library", "import", l, xlsx.to_str().unwrap(), "--source", "Example"]);
        assert_eq!(o.status.code(), Some(2), "{}", text(&o));
        assert!(text(&o).contains("only on Windows and Linux"), "{}", text(&o));
        let csv = dir.path().join("list.csv");
        std::fs::write(
            &csv,
            "Order number;Description;Rated current;Notes\nEX-CT-9;Contactor;9 A;keep me\n4711;Numbered;;\n",
        )
        .unwrap();
        csv
    };
    let x = xlsx.to_str().unwrap();
    let args = ["library", "import", l, x, "--source", "Example", "--manufacturer", "Example", "--json"];
    let o = ecad(&args);
    assert!(o.status.success(), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["report"]["added"], 2, "{v}");
    assert!(text(&o).contains("dry run"));
    let hash = v["plan"].as_str().unwrap().to_owned();
    // Applied only with the reviewed plan's hash.
    let o = ecad(&["library", "import", l, x, "--source", "Example", "--apply", "--expect", "sha256:nope"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    let o = ecad(&[
        "library",
        "import",
        l,
        x,
        "--source",
        "Example",
        "--manufacturer",
        "Example",
        "--apply",
        "--expect",
        &hash,
    ]);
    assert!(o.status.success(), "{}", text(&o));
    // The saved profile reads the same file the same way: nothing changes.
    let o = ecad(&["library", "import", l, x, "--source", "Example"]);
    assert!(text(&o).contains("0 added, 0 updated, 2 unchanged"), "{}", text(&o));
    let o = ecad(&["library", "search", l, "contactor"]);
    assert!(text(&o).contains("Example EX-CT-9"), "{}", text(&o));
    let o = ecad(&["library", "reports", l]);
    assert_eq!(text(&o).lines().count(), 1, "{}", text(&o));
    assert!(ecad(&["library", "verify", l]).status.success());
    // A hostile file: refused, nothing written.
    let bad = dir.path().join("bad.xlsx");
    std::fs::write(&bad, b"PK\x03\x04 not a workbook").unwrap();
    let before = std::fs::read(lib.join("library.json")).unwrap();
    let o = ecad(&["library", "import", l, bad.to_str().unwrap(), "--source", "Example"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert_eq!(std::fs::read(lib.join("library.json")).unwrap(), before);
    // A package of it.
    let pkg = dir.path().join("company.zip");
    assert!(ecad(&["library", "package", l, pkg.to_str().unwrap()]).status.success());
    let other = dir.path().join("other");
    assert!(ecad(&["library", "create", other.to_str().unwrap(), "Site"]).status.success());
    let o = ecad(&["library", "import-package", other.to_str().unwrap(), pkg.to_str().unwrap(), "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["report"]["added"], 2, "{v}");

    // A project uses the library and takes a product, within its automation scope.
    let start = sample(dir.path(), "start");
    allow(&start, &[ecad_model::policy::AutomationClass::Edit, ecad_model::policy::AutomationClass::Import]);
    let o = ecad(&["library", "use", &start, l, "--apply"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = ecad(&["run", &start, "library_search", "query=contactor", "--json"]);
    assert!(text(&o).contains("EX-CT-9") || !o.status.success(), "{}", text(&o));
    let o = ecad(&["run", &start, "take_product", "product=EX-CT-9", "--apply"]);
    assert!(o.status.success(), "{}", text(&o));
    let p = ecad_project::load(Path::new(&start)).unwrap();
    let taken = p.parts.values().find(|x| x.number == "EX-CT-9").unwrap();
    assert!(taken.pin.is_some() && p.missing_objects().is_empty());
    assert!(Path::new(&start).join("objects").join(&taken.pin.as_ref().unwrap().revision).exists());
    // A product created in the project goes into the library, against its generation.
    let o = ecad(&["run", &start, "create_product", "kind=generic", "description=contactor 9 A", "--apply"]);
    assert!(o.status.success(), "{}", text(&o));
    let p = ecad_project::load(Path::new(&start)).unwrap();
    let generic = p.parts.values().find(|x| x.description == "contactor 9 A").unwrap().id;
    let reference = format!("id:{}", generic.0);
    let o = ecad(&["library", "add", l, &start, &reference]);
    assert!(text(&o).contains("generation 2"), "{}", text(&o));
    let reviewed = |o: &Output| text(o).split("--expect ").nth(1).unwrap().trim().trim_end_matches(')').to_owned();
    let plan = reviewed(&o);
    assert!(plan.starts_with("sha256:"), "bound to the exact addition, not a generation: {plan}");
    assert_eq!(
        ecad(&["library", "add", l, &start, &reference, "--apply", "--expect", "2"]).status.code(),
        Some(2),
        "a generation alone no longer binds it (F05)"
    );
    // The product changes between review and apply: refused (F05).
    let o = ecad(&[
        "run",
        &start,
        "edit_product",
        &format!("product={reference}"),
        "field=description",
        "value=contactor 12 A",
        "--apply",
    ]);
    assert!(o.status.success(), "{}", text(&o));
    let o = ecad(&["library", "add", l, &start, &reference, "--apply", "--expect", &plan]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("changed since it was reviewed"), "{}", text(&o));
    let plan = reviewed(&ecad(&["library", "add", l, &start, &reference]));
    let o = ecad(&["library", "add", l, &start, &reference, "--apply", "--expect", &plan]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(ecad_project::library::open(&lib).unwrap().catalogue.products.contains_key(&generic));
    // Verification is never trusted automation: refused with --apply.
    let o = ecad(&["run", &start, "verify_product", "product=EX-CT-9", "fields=all", "--apply"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
}

/// S1 from the command line: states, draft baselines, opening a package, the change report,
/// archive and restore, objects; a person's acts refused.
#[test]
fn baselines_packages_reports_and_archives_from_the_command_line() {
    use ecad_editor::change::Actor;
    use ecad_editor::lifecycle::{self, BaselineOptions};
    let root = tempfile::tempdir().unwrap();
    let dir = sample(root.path(), "start");
    let d = Path::new(&dir);
    // The first release and installation are a person's (in the app).
    let person = Actor::Person { user: "engineer".into() };
    let r = lifecycle::review_token(d).unwrap();
    let (_, released) = lifecycle::release(d, &person, &r, &BaselineOptions::default()).unwrap();
    let r = lifecycle::review_token(d).unwrap();
    lifecycle::confirm_installation(d, &person, &released, None, &r, "As built").unwrap();

    let o = ecad(&["states", &dir]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("engineering changes need an open package"), "{}", text(&o));
    let o = ecad(&["baseline", "create", &dir, "--name", "Snapshot", "--issue"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = ecad(&["baseline", "verify", &dir]);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(text(&o).matches("complete").count(), 3, "{}", text(&o));
    let issued = root.path().join("issued");
    let o = ecad(&["baseline", "issued", &dir, "Snapshot", issued.to_str().unwrap()]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(issued.join("reports/bom.csv").exists());
    // A person's acts are refused.
    for act in ["approve", "release", "install", "cancel", "reopen"] {
        let o = ecad(&["package", act, &dir]);
        assert_eq!(o.status.code(), Some(2), "{act}: {}", text(&o));
        assert!(text(&o).contains("person's act in the app"));
    }
    // Opening a package is trusted automation's too.
    let o = ecad(&["package", "open", &dir, "--title", "Retrofit", "--reason", "CI"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = ecad(&["package", "open", &dir, "--title", "Second"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    let o = ecad(&["change-report", &dir, "--since", "As built", "--csv"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).starts_with("section,change,id,what\n"), "{}", text(&o));
    // Archive and restore; objects verified and cleaned up safely.
    let file = root.path().join("start.zip");
    let o = ecad(&["archive", &dir, file.to_str().unwrap()]);
    assert!(o.status.success(), "{}", text(&o));
    let restored = root.path().join("restored");
    let o = ecad(&["restore", file.to_str().unwrap(), restored.to_str().unwrap()]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("verified"));
    let o = ecad(&["states", restored.to_str().unwrap(), "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = ecad(&["objects", "verify", &dir]);
    assert!(o.status.success(), "{}", text(&o));
    ecad_project::objects::write(d, b"orphan").unwrap();
    let o = ecad(&["objects", "cleanup", &dir, "--grace-days", "0"]);
    assert!(o.status.success() && text(&o).contains("nothing deleted"), "{}", text(&o));
    let o = ecad(&["objects", "cleanup", &dir, "--grace-days", "0", "--apply"]);
    assert!(text(&o).contains("deleted 1 unreferenced"), "{}", text(&o));
    let o = ecad(&["objects", "verify", &dir]);
    assert!(o.status.success(), "every referenced object kept: {}", text(&o));
}

#[test]
fn scoped_device_edits_require_an_unambiguous_reference() {
    use ecad_model::numbering::TagScope;
    use ecad_model::structure::Section;
    use ecad_model::{Command, Device, DeviceId, Project, SectionId};

    let mut project = Project::new("scope");
    project.add_page(ecad_model::Page::new("1", 1));
    project.apply(Command::SetTagScope(TagScope::Section)).unwrap();
    for name in ["A", "B"] {
        let section = SectionId::new();
        project.apply(Command::AddSection(Section::new(section, name, None))).unwrap();
        let d = Device { section: Some(section), ..Device::new(DeviceId::new(), "-K1", "") };
        project.apply(Command::AddDevice(d)).unwrap();
    }
    let tmp = tempfile::tempdir().unwrap();
    ecad_project::save(&project, tmp.path()).unwrap();
    let dir = tmp.path().to_str().unwrap();
    let o = ecad(&["run", dir, "edit_device", "tag=-K1", "description=Revised", "--json"]);
    assert!(!o.status.success(), "{}", text(&o));
    let output = text(&o);
    assert!(output.contains("names 2 devices"), "{output}");
    assert!(output.contains("=A-K1") && output.contains("=B-K1"), "{output}");
    let o = ecad(&["run", dir, "edit_device", "tag==B-K1", "description=Revised", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("=B-K1"), "{}", text(&o));
}

#[test]
fn requirements_cli_cannot_verify_or_release_an_unresolved_draft() {
    use ecad_model::requirements::RequirementId;
    use ecad_model::{Command as Edit, SectionId};
    use serde_json::json;
    let tmp = tempfile::tempdir().unwrap();
    let root = sample(tmp.path(), "start");
    let dir = Path::new(&root);
    let mut p = ecad_project::load(dir).unwrap();
    let section = SectionId::new();
    p.apply(Edit::AddSection(ecad_model::structure::Section::new(section, "REQ", None))).unwrap();
    ecad_project::save(&p, dir).unwrap();
    allow(&root, &[ecad_model::policy::AutomationClass::Edit]);
    let id = RequirementId::new();
    let record = json!({"id":id,"kind":"generic","section":section,"quantity":1,"parameters":{"rated_voltage":{"value":{"type":"quantity","value":24.0,"unit":"V"}}}});
    let arg = format!("record={record}");
    let before = ecad_project::state::committed(dir).unwrap();
    let prepared = ecad(&["prepare", &root, "put_requirement", &arg, "--json"]);
    assert!(prepared.status.success(), "{}", text(&prepared));
    assert_eq!(ecad_project::state::committed(dir).unwrap(), before);
    let proposal: serde_json::Value = serde_json::from_slice(&prepared.stdout).unwrap();
    let proposal = proposal["proposal"].as_str().unwrap();
    let mut session = ecad_editor::session::Session::open(dir).unwrap();
    session.handle(ecad_editor::session::UiEvent::ReviewProposal { id: proposal.into() });
    session.handle(ecad_editor::session::UiEvent::ApproveForCli { confirm_safety: false, confirm_global: false });
    assert!(
        session.frame(None, [0; 3]).status.contains("Approved for the CLI"),
        "{}",
        session.frame(None, [0; 3]).status
    );
    let applied = ecad(&["apply", &root, proposal, "--expect", &before.to_string()]);
    assert!(applied.status.success(), "{}", text(&applied));
    let revision = ecad_project::state::committed(dir).unwrap();
    let reference = format!("requirement={}", id.0);
    for (command, flag) in [("prepare", "--json"), ("run", "--apply")] {
        let output = ecad(&[command, &root, "verify_requirement", &reference, "parameter=rated_voltage", flag]);
        assert!(!output.status.success() && text(&output).contains("only a person"), "{}", text(&output));
        assert_eq!(ecad_project::state::committed(dir).unwrap(), revision);
    }
    let release_check = ecad(&["check", &root, "--release"]);
    assert!(
        !release_check.status.success() && text(&release_check).contains("requirement-selection"),
        "{}",
        text(&release_check)
    );
    let draft = tmp.path().join("draft");
    let release = tmp.path().join("release");
    let output = ecad(&["export", &root, draft.to_str().unwrap(), "--only", "reports"]);
    assert!(output.status.success() && text(&output).contains("draft export (unreleased)"), "{}", text(&output));
    assert!(draft.join("bom.csv").is_file());
    let output = ecad(&["export", &root, release.to_str().unwrap(), "--only", "reports", "--release"]);
    assert!(!output.status.success() && text(&output).contains("requirement-selection"), "{}", text(&output));
    assert!(!release.exists());
    assert_eq!(ecad_project::state::committed(dir).unwrap(), revision);
}

#[test]
fn circuit_template_catalogue_publishes_and_prepares_a_bound_revision() {
    use ecad_model::{Command as Edit, Endpoint, NodeEntry, NodeId, NodeKind, Project};
    use serde_json::{Value, json};

    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("circuits");
    let path = dir.path().join("lamp.json");
    let list = ecad(&["template", "list"]);
    assert!(list.status.success(), "{}", text(&list));
    assert!(text(&list).contains("iec.lamp@1"));
    let template = ecad(&["template", "show", "iec.lamp", "1"]);
    assert!(template.status.success(), "{}", text(&template));
    std::fs::write(&path, &template.stdout).unwrap();
    let publish = ["template", "publish", library.to_str().unwrap(), path.to_str().unwrap()];
    assert!(ecad(&publish).status.success());
    assert!(!ecad(&publish).status.success());
    let saved = ecad(&["template", "show", "iec.lamp", "1", library.to_str().unwrap()]);
    assert_eq!(saved.stdout, template.stdout);

    let project_dir = dir.path().join("project");
    let mut project = Project::new("Lamp circuit");
    let command = NodeId::new();
    let common = NodeId::new();
    project.apply(Edit::AddNode(NodeEntry::new(command, NodeKind::Potential, "Command"))).unwrap();
    project.apply(Edit::AddNode(NodeEntry::new(common, NodeKind::Potential, "Common"))).unwrap();
    ecad_project::save(&project, &project_dir).unwrap();
    let before = ecad_project::load(&project_dir).unwrap();
    let template: Value = serde_json::from_slice(&saved.stdout).unwrap();
    let args = json!({
        "template": template,
        "configuration": {"ports": {"command": Endpoint::Node(command), "M": Endpoint::Node(common)}}
    });
    let args = format!("record={args}");
    let name = project_dir.to_str().unwrap();
    let dry_run = ecad(&["run", name, "instantiate_circuit", &args, "--json"]);
    assert!(dry_run.status.success(), "{}", text(&dry_run));
    let out: Value = serde_json::from_slice(&dry_run.stdout).unwrap();
    assert_eq!(out["applied"], false);
    assert_eq!(out["result"]["template"], "iec.lamp");
    let prepared = ecad(&["prepare", name, "instantiate_circuit", &args, "--json"]);
    assert!(prepared.status.success(), "{}", text(&prepared));
    let proposal: Value = serde_json::from_slice(&prepared.stdout).unwrap();
    assert_eq!(proposal["impact"]["devices"].as_array().unwrap().len(), 1);
    assert_eq!(proposal["impact"]["wires"].as_array().unwrap().len(), 2);
    assert_eq!(ecad_project::load(&project_dir).unwrap(), before);
}

#[test]
fn documentation_status_preview_and_issued_documents_from_the_command_line() {
    use ecad_editor::change::Actor;
    use ecad_editor::lifecycle::{self, BaselineOptions};
    let root = tempfile::tempdir().unwrap();
    let dir = sample(root.path(), "start");
    let d = Path::new(&dir);
    // No documentation set: nothing required, consistent.
    let o = ecad(&["docs", &dir]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("missing") && text(&o).ends_with("documentation consistent\n"), "{}", text(&o));
    // Generation is a global operation: a dry run previews; --apply is refused.
    let o = ecad(&["run", &dir, "generate_documentation"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("dry run"), "{}", text(&o));
    let o = ecad(&["run", &dir, "generate_documentation", "--apply"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    // A person generates it in the app; then the CLI reports it current.
    let mut s = ecad_editor::session::Session::open(d).unwrap();
    s.handle(ecad_editor::session::UiEvent::GenerateDocumentation { kinds: String::new(), strip: String::new() });
    s.handle(ecad_editor::session::UiEvent::ConfirmStructureChange);
    s.handle(ecad_editor::session::UiEvent::Save);
    let o = ecad(&["docs", &dir, "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(v["sheets"].as_array().unwrap().iter().all(|x| x["state"] == "current"), "{v}");
    // The release check is the common gate with the documentation rules.
    let o = ecad(&["check", &dir, "--release"]);
    assert!(o.status.success(), "{}", text(&o));
    // Issued documents: listed and handed out byte for byte.
    let person = Actor::Person { user: "engineer".into() };
    let r = lifecycle::review_token(d).unwrap();
    let (b, _) =
        lifecycle::release(d, &person, &r, &BaselineOptions { name: "R1".into(), ..Default::default() }).unwrap();
    let o = ecad(&["baseline", "issued", &dir, "R1"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("documentation/index.json"), "{}", text(&o));
    let out = root.path().join("issued");
    let o = ecad(&["baseline", "issued", &dir, "R1", out.to_str().unwrap()]);
    assert!(o.status.success(), "{}", text(&o));
    for doc in &b.issued {
        let bytes = std::fs::read(out.join(&doc.name)).unwrap();
        assert_eq!(ecad_project::state::sha256(&bytes), doc.sha256, "{}", doc.name);
    }
    // A damaged issued document fails the retrieval and the release check.
    let victim = &b.issued.iter().find(|x| x.name == "documentation/tia-tags.csv").unwrap().sha256;
    let path = ["objects", ".ecad/objects"].iter().map(|p| d.join(p).join(victim)).find(|p| p.exists()).unwrap();
    std::fs::write(&path, b"damaged").unwrap();
    let o = ecad(&["baseline", "issued", &dir, "R1", root.path().join("again").to_str().unwrap()]);
    assert!(!o.status.success(), "{}", text(&o));
    assert!(!root.path().join("again").exists(), "nothing written");
    let o = ecad(&["check", &dir, "--release"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("issued-artifact"), "{}", text(&o));
}

#[test]
fn layout_status_from_the_command_line() {
    let root = tempfile::tempdir().unwrap();
    let dir = sample(root.path(), "conveyor");
    let o = ecad(&["layout", &dir]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("L1     plate"), "{}", text(&o));
    let o = ecad(&["layout", &dir, "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["layouts"]["blocking"], 0, "{v}");
    // Placing is global: a dry run only; --apply is refused.
    let o = ecad(&["run", &dir, "place_unplaced", "--apply"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    // An ordinary layout edit applies within the automation scope or previews.
    let o = ecad(&["run", &dir, "set_layout", "page=L1", "location=+CAB.P"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("dry run"), "{}", text(&o));
}

#[test]
fn functional_module_library_and_instantiation_from_the_command_line() {
    use ecad_model::modules::TemplateRef;
    use ecad_model::{Command as Edit, NodeEntry, NodeId, NodeKind, Project};
    use serde_json::{Value, json};
    let dir = tempfile::tempdir().unwrap();
    let lamp = ecad_model::templates::standard::get("iec.lamp", 1).unwrap();
    // A bare definition pinning the built-in lamp: publish resolves it, then refuses a second
    // publication of the same revision.
    let definition = json!({
        "name": "example.signal", "revision": 1, "title": "Signal lamp unit",
        "parameters": {}, "interfaces": {"command": {"kind": "either"}, "m": {"kind": "either"}},
        "sections": {}, "requirements": {},
        "circuits": {"lamp": {"template": TemplateRef::to(&lamp).unwrap(), "ports": {
            "command": {"type": "interface", "name": "command"}, "M": {"type": "interface", "name": "m"}}}}
    });
    let file = dir.path().join("signal.json");
    std::fs::write(&file, definition.to_string()).unwrap();
    let library = dir.path().join("modules");
    let circuits = dir.path().join("circuits");
    let (lib, f, c) = (library.to_str().unwrap(), file.to_str().unwrap(), circuits.to_str().unwrap());
    let o = ecad(&["module", "publish", lib, f]);
    assert_eq!(o.status.code(), Some(2), "a bare definition needs a circuit library: {}", text(&o));
    let o = ecad(&["module", "publish", lib, f, c]);
    assert!(o.status.success(), "{}", text(&o));
    assert_eq!(ecad(&["module", "publish", lib, f, c]).status.code(), Some(2), "immutable revision");
    let o = ecad(&["module", "list", lib, "--json"]);
    let listed: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(listed["modules"][0]["name"], "example.signal");
    let o = ecad(&["module", "show", "example.signal", "1", lib]);
    assert!(o.status.success(), "{}", text(&o));
    let module: Value = serde_json::from_slice(&o.stdout).unwrap();
    // Instantiation through the registry: a dry run changes nothing; global module changes are
    // never applied with --apply.
    let project_dir = dir.path().join("project");
    let mut project = Project::new("Signal");
    project.apply(Edit::AddPage(ecad_model::Page::new("1", 0))).unwrap();
    for name in ["Command", "Common"] {
        project.apply(Edit::AddNode(NodeEntry::new(NodeId::new(), NodeKind::Potential, name))).unwrap();
    }
    ecad_project::save(&project, &project_dir).unwrap();
    let before = ecad_project::load(&project_dir).unwrap();
    let record = dir.path().join("record.json");
    let id = "00000000-0000-0000-0000-000000001601";
    std::fs::write(
        &record,
        json!({"module": module, "id": id, "configuration": {"designation": "S1",
            "bindings": {"command": "node:Command", "m": "node:Common"}}})
        .to_string(),
    )
    .unwrap();
    let name = project_dir.to_str().unwrap();
    let arg = format!("record=@{}", record.display());
    let o = ecad(&["run", name, "instantiate_module", &arg, "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let out: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!((out["applied"].clone(), out["result"]["designation"].clone()), (json!(false), json!("S1")));
    assert_eq!(ecad_project::load(&project_dir).unwrap(), before);
    let o = ecad(&["run", name, "remove_module", &format!("id={id}"), "--apply"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
}

#[test]
fn native_cad_exports_svg_and_reports_lossy_conversions() {
    let dir = tempfile::tempdir().unwrap();
    let project = sample(dir.path(), "cad");
    let out = dir.path().join("out");
    let o = ecad(&["export", &project, out.to_str().unwrap(), "--only", "svg,pdf,dxf"]);
    assert!(o.status.success(), "{}", text(&o));
    let svg = std::fs::read_to_string(out.join("page-1.svg")).unwrap();
    assert!(svg.contains("width=\"420mm\"") && svg.contains("data:image/png;base64,"));
    let report = std::fs::read_to_string(out.join("export-report.txt")).unwrap();
    assert!(report.contains("drawings.pdf") && report.contains("images/"), "{report}");
    // The image the DXF references is written beside it, inside the export folder.
    let images: Vec<_> = std::fs::read_dir(out.join("images")).unwrap().collect();
    assert_eq!(images.len(), 1);
    // The CAD queries and a dry run of an edit, which changes nothing.
    let o = ecad(&["query", &project, "list_cad_layers"]);
    assert!(o.status.success() && text(&o).contains("Construction"), "{}", text(&o));
    let before = ecad_project::load(Path::new(&project)).unwrap();
    let record = r#"record={"shape":{"type":"circle","center":{"x":0,"y":0},"radius":5}}"#;
    let o = ecad(&["run", &project, "add_annotation", "page=1", record, "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(ecad_project::load(Path::new(&project)).unwrap() == before, "a dry run changes nothing");
    let bad = r#"record={"shape":{"type":"circle","center":{"x":0,"y":0},"radius":0}}"#;
    assert_eq!(ecad(&["run", &project, "add_annotation", "page=1", bad]).status.code(), Some(2));
    // C1: an annotation's grips, snap points and dimension status; the C1 edits dry-run.
    let frame = ecad_model::sample::CAD_FRAME.0.to_string();
    let o = ecad(&["query", &project, "annotation_details", &format!("id={frame}")]);
    assert!(o.status.success() && text(&o).contains("grips") && text(&o).contains("measuredBy"), "{}", text(&o));
    for (op, args) in [
        ("edit_annotation_grip", vec![format!("id={frame}"), "grip=2".into(), "x=134".into(), "y=68".into()]),
        ("copy_annotations", vec![format!("ids={frame}"), "dx=10".into()]),
        ("align_annotations", vec![format!("ids={frame} {}", ecad_model::sample::LOGO_INSERT.0), "mode=left".into()]),
    ] {
        let mut argv = vec!["run".to_owned(), project.clone(), op.to_owned()];
        argv.extend(args);
        let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
        let o = ecad(&argv);
        assert!(o.status.success(), "{op}: {}", text(&o));
    }
    assert!(ecad_project::load(Path::new(&project)).unwrap() == before, "dry runs change nothing");
    let o = ecad(&["run", &project, "edit_annotation_grip", &format!("id={frame}"), "grip=4", "x=0", "y=500"]);
    assert_eq!(o.status.code(), Some(2), "a degenerate grip edit is refused: {}", text(&o));
}
