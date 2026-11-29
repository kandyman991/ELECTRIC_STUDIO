//! M9 acceptance: the component library (docs/ROADMAP.md, M9 row and acceptance scenario).
//!
//! A test library is built from synthetic manufacturer lists (CSV and Excel) and a package,
//! re-imported with its saved profile, attacked with hostile files and an injected fault, and
//! used by the conveyor: products taken and refreshed three ways, a generic contactor selected
//! as a commercial one with terminals reconciled by a person, mechanical items, an accessory, a
//! variant and user-created products in the BOM, verification and release.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test-only file

use ecad_editor::change::{self, Actor, OpCall};
use ecad_editor::library::{self as lib, Context};
use ecad_editor::registry;
use ecad_model::catalogue::{Action, Decisions, ImportPlan, ImportProfile};
use ecad_model::product::{Choice, Origin, ProductKind};
use ecad_model::{Command, Project};
use ecad_project::library;
use serde_json::{Value, json};
use std::path::Path;

const MAKER: &str = "Example";

/// November's price list: two makers' `EX-CT-9`, a contactor with a class (its functions are
/// suggested), mechanical products, an accessory, a variant, an unknown column, a value that
/// can't be read, and the source's own article ids.
const NOVEMBER: &str = "Listino Example 2026-11;;;;;;;;;;;\n\
Order number;Manufacturer;Description;Class;Rated current;Coil voltage;Width;Height;Contacts;Mechanical;Article ID;Prezzo\n\
EX-CT-9;Example;Contactor 4 kW AC-3, 24 V DC;contactor;9 A;24 V;45;77;;;A100;31,50\n\
EX-CT-9;Other;Other maker's contactor;contactor;9 A;230 V;45;81;;;;28,00\n\
EX-CT-9-230;Example;Contactor 4 kW AC-3, 230 V AC;contactor;9 A;230 V;45;77;;;A101;33,00\n\
EX-AUX-11;Example;Auxiliary block 1 NO + 1 NC;auxiliary block;;;9;45;13-14 21-22;;A102;6,10\n\
EX-ENC-600;Example;Enclosure 600 x 400 x 200;enclosure;;;400;600;;yes;A200;180,00\n\
EX-RAIL-35;Example;DIN rail 35 mm, 1 m;rail;;;;;;yes;A201;4,20\n\
EX-PB-1;Example;Pushbutton green;pushbutton;about two;;22;22;;;A300;5,00\n";

/// December's list of the same source: EX-CT-9 renumbered (same article id), the pushbutton's
/// description and width changed, a likely duplicate written differently, a new column.
const DECEMBER: &str = "Order number;Manufacturer;Description;Class;Rated current;Coil voltage;Width;Height;Contacts;Mechanical;Article ID;Prezzo;Lieferzeit\n\
EX-CT-9N;Example;Contactor 4 kW AC-3, 24 V DC;contactor;9 A;24 V;45;77;;;A100;32,00;2 Wochen\n\
EX-PB-1;Example;Pushbutton green, flush;pushbutton;;;23;22;;;A300;5,10;\n\
EX-AUX 11;Example;Auxiliary block (again);auxiliary block;;;;;;;;6,20;\n";

fn actor() -> Actor {
    Actor::person()
}

fn assistant() -> Actor {
    Actor::Assistant { client: "test-client".into(), client_version: "1".into(), session: "s".into() }
}

fn profile(source: &str) -> ImportProfile {
    ImportProfile { source: source.into(), manufacturer: Some(MAKER.into()), ..ImportProfile::default() }
}

fn plan(dir: &Path, name: &str, bytes: &[u8], profile: &ImportProfile, d: &Decisions) -> ImportPlan {
    let l = library::open(dir).unwrap();
    lib::prepare_import(&l, name, bytes, profile, d, &actor()).unwrap()
}

fn apply(dir: &Path, plan: &ImportPlan) -> library::Library {
    lib::apply_import(dir, plan, &plan.hash(), &actor(), Vec::new()).unwrap().0
}

fn by_number<'a>(l: &'a library::Library, maker: &str, number: &str) -> &'a ecad_model::Part {
    l.catalogue
        .products
        .values()
        .find(|p| p.number == number && p.manufacturer == maker)
        .unwrap_or_else(|| panic!("{maker} {number}"))
}

fn files_of(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                stack.push(e.path());
            } else if !e.file_name().to_string_lossy().starts_with(".ecad-lock") {
                out.push((e.path().strip_prefix(dir).unwrap().display().to_string(), std::fs::read(e.path()).unwrap()));
            }
        }
    }
    out.sort();
    out
}

fn xlsx(rows: &[&[&str]]) -> Vec<u8> {
    let mut book = rust_xlsxwriter::Workbook::new();
    let s = book.add_worksheet();
    s.set_name("Prices").unwrap();
    for (r, row) in rows.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            match cell.parse::<f64>() {
                Ok(n) if !cell.starts_with('0') => s.write(r as u32, c as u16, n).unwrap(),
                _ => s.write(r as u32, c as u16, *cell).unwrap(),
            };
        }
    }
    book.save_to_buffer().unwrap()
}

/// Lower one registry operation with the libraries and apply it to `p`.
fn op(ctx: &Context, p: &mut Project, name: &str, args: Value) -> Value {
    let l = registry::lower_with(ctx, p, name, &args).unwrap_or_else(|e| panic!("{name}: {e}"));
    p.apply(Command::Batch(l.commands)).unwrap();
    l.result
}

fn query(ctx: &Context, p: &Project, name: &str, args: Value) -> Value {
    registry::query_with(ctx, p, name, &args).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn m9_imports_profiles_identities_conflicts_reports_and_packages() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("company");
    library::create(&dir, "Company library", "test").unwrap();

    // CSV, November: two makers' EX-CT-9 are two products; the header is found under a title.
    let source = profile("Example price list");
    let nov = plan(&dir, "list-2026-11.csv", NOVEMBER.as_bytes(), &source, &Decisions::default());
    assert_eq!(nov.count(Action::Add), 7, "{}", nov.summary());
    assert_eq!(nov.new_manufacturers.len(), 2);
    assert!(nov.unparsed.iter().any(|u| u.contains("about two")), "{:?}", nov.unparsed);
    // A plan is deterministic: reviewed now, the same plan later (ids derived, no clock in it).
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert_eq!(plan(&dir, "list-2026-11.csv", NOVEMBER.as_bytes(), &source, &Decisions::default()).hash(), nov.hash());
    // Nothing is written until applied, and only the reviewed plan applies.
    assert_eq!(library::open(&dir).unwrap().manifest.generation, 1);
    assert!(
        lib::apply_import(&dir, &nov, "sha256:other", &actor(), vec![]).unwrap_err().contains("not the one reviewed")
    );
    assert!(lib::apply_import(&dir, &nov, &nov.hash(), &assistant(), vec![]).unwrap_err().contains("assistant"));
    let l = apply(&dir, &nov);
    let ex = by_number(&l, "Example", "EX-CT-9");
    let other = by_number(&l, "Other", "EX-CT-9");
    assert_ne!(ex.id, other.id);
    assert_ne!(ex.manufacturer_id, other.manufacturer_id);
    // Unknown columns survive under their names; the unreadable value is kept as written.
    let price = ex.spec("Prezzo").unwrap();
    assert!(price.unknown && price.raw == "31,50");
    let pb = by_number(&l, "Example", "EX-PB-1");
    assert!(pb.spec("rated_current").unwrap().unparsed());
    // Class defaults are suggested, never authoritative, and unverified.
    assert_eq!(ex.provenance["functions"].origin, Origin::Suggested);
    assert_eq!(ex.terminal_pattern(), ["A1", "A2", "1", "2", "3", "4", "5", "6"]);
    assert!(ex.unverified().iter().any(|(f, o)| f == "description" && *o == Origin::Imported));
    // Mechanical products have no functions.
    let enc = by_number(&l, "Example", "EX-ENC-600");
    assert!(enc.mechanical && enc.functions.is_empty());
    // The profile is saved with the source; the import left a report naming the file's hash.
    assert_eq!(l.manifest.sources["Example price list"].profile, source);
    assert_eq!(l.manifest.reports.len(), 1);
    let report: Value = serde_json::from_slice(&l.object(&l.manifest.reports[0].object).unwrap()).unwrap();
    assert_eq!(report["file"]["sha256"], json!(ecad_model::product::sha256_hex(NOVEMBER.as_bytes())));
    assert_eq!(report["added"], json!(7));
    let (ex_id, pb_id, aux_id) = (ex.id, pb.id, by_number(&l, "Example", "EX-AUX-11").id);

    // A person corrects the pushbutton's description in the library.
    let mut corrected = l.catalogue.products[&pb_id].clone();
    corrected.description = "Pushbutton green, 22 mm".into();
    corrected.provenance.insert("description".into(), ecad_model::catalogue::entered("person", "now"));
    let l = lib::commit_products(&dir, l.manifest.generation, vec![corrected], vec![], "edit", "corrected", &actor())
        .unwrap();

    // December, with the saved profile only: the renumbered contactor keeps its id, the field
    // only the list changed (width) updates, the one both changed (description) is a conflict,
    // the likely duplicate is listed, not merged.
    let saved = lib::profile_for(&l, "Example price list", |_| {});
    assert_eq!(saved, source);
    let dec = plan(&dir, "list-2026-12.csv", DECEMBER.as_bytes(), &saved, &Decisions::default());
    let ct = dec.entries.iter().find(|e| e.product == ex_id).unwrap();
    assert_eq!(ct.renumbered, Some(("EX-CT-9".into(), "EX-CT-9N".into())));
    let pbe = dec.entries.iter().find(|e| e.product == pb_id).unwrap();
    assert!(pbe.taken.contains(&"width".to_owned()), "{pbe:?}");
    assert_eq!(pbe.conflicts.iter().map(|c| c.field.as_str()).collect::<Vec<_>>(), ["description"]);
    assert_eq!(dec.likely_duplicates.len(), 1);
    assert_eq!(dec.likely_duplicates[0].existing, aux_id);
    assert!(dec.open_conflicts().len() == 1);
    assert!(lib::apply_import(&dir, &dec, &dec.hash(), &actor(), vec![]).unwrap_err().contains("unresolved"));
    let decisions =
        Decisions { choices: [(format!("{}/description", pb_id.0), Choice::Ours)].into(), ..Decisions::default() };
    let dec = plan(&dir, "list-2026-12.csv", DECEMBER.as_bytes(), &saved, &decisions);
    // Stale: another change lands between review and apply.
    let stale = dec.clone();
    let l = apply(&dir, &dec);
    assert!(lib::apply_import(&dir, &stale, &stale.hash(), &actor(), vec![]).unwrap_err().contains("stale"));
    let renumbered = &l.catalogue.products[&ex_id];
    assert_eq!(renumbered.number, "EX-CT-9N");
    assert!(renumbered.aliases.iter().any(|a| a.value == "EX-CT-9"));
    assert_eq!(l.catalogue.products[&pb_id].description, "Pushbutton green, 22 mm", "the library's correction kept");
    assert_eq!(l.catalogue.products[&pb_id].width, Some(23.0), "the list's change taken");
    assert_eq!(
        l.catalogue.products[&ex_id].spec("Lieferzeit").unwrap().raw,
        "2 Wochen",
        "a new unknown column survives"
    );
    assert_eq!(l.manifest.reports.len(), 2, "every import leaves a report");
    // The old revisions are kept.
    assert_eq!(l.manifest.products[&pb_id].history.len(), 2);

    // Excel, another source: the same maker's numbers are the same products.
    let book = xlsx(&[
        &["Bestellnummer", "Bezeichnung", "Hersteller", "Breite"],
        &["EX-RAIL-35", "Hutschiene 35 mm", "Example", "35"],
        &["EX-GL-M20", "Kabelverschraubung M20", "Example", ""],
    ]);
    let xl = plan(
        &dir,
        "liste.xlsx",
        &book,
        &ImportProfile { source: "Example DE".into(), ..ImportProfile::default() },
        &Decisions::default(),
    );
    assert_eq!(xl.count(Action::Add), 1, "{}", xl.summary());
    // The rail exists from another source: no base for this source, the differing
    // description is a conflict (fail closed); width is new and added.
    let rail = xl.entries.iter().find(|e| e.label.contains("EX-RAIL-35")).unwrap();
    assert_eq!(rail.conflicts.iter().map(|c| c.field.as_str()).collect::<Vec<_>>(), ["description"]);
    assert_eq!(rail.added, ["width"]);
    let d = Decisions {
        choices: [(format!("{}/description", rail.product.0), Choice::Ours)].into(),
        ..Decisions::default()
    };
    let xl =
        plan(&dir, "liste.xlsx", &book, &ImportProfile { source: "Example DE".into(), ..ImportProfile::default() }, &d);
    let l = apply(&dir, &xl);
    assert_eq!(l.manifest.reports.len(), 3);

    // A package of the library into a second library: same ids, every asset, hash-checked.
    let pkg = lib::export_package(&l, &[]).unwrap();
    let other_dir = root.path().join("site");
    library::create(&other_dir, "Site library", "test").unwrap();
    let site = library::open(&other_dir).unwrap();
    let (pplan, p) = lib::prepare_package(&site, "company.zip", &pkg, &Decisions::default(), &actor()).unwrap();
    assert_eq!(pplan.count(Action::Add), l.catalogue.products.len());
    let site =
        lib::apply_import(&other_dir, &pplan, &pplan.hash(), &actor(), p.assets.into_values().collect()).unwrap().0;
    assert_eq!(site.catalogue.products.keys().collect::<Vec<_>>(), l.catalogue.products.keys().collect::<Vec<_>>());
    assert_eq!(site.catalogue.products[&ex_id].number, "EX-CT-9N");
    // Importing it again changes nothing.
    let (again, _) = lib::prepare_package(&site, "company.zip", &pkg, &Decisions::default(), &actor()).unwrap();
    assert_eq!(again.count(Action::Unchanged), l.catalogue.products.len(), "{}", again.summary());
    assert!(library::verify(&other_dir, false).unwrap().intact());
}

#[test]
fn m9_hostile_files_and_faults_change_nothing() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("lib");
    library::create(&dir, "Company library", "test").unwrap();
    let l =
        apply(&dir, &plan(&dir, "a.csv", NOVEMBER.as_bytes(), &profile("Example price list"), &Decisions::default()));
    let before = files_of(&dir);
    let l0 = library::open(&dir).unwrap();
    let try_import = |name: &str, bytes: &[u8]| {
        lib::prepare_import(&l0, name, bytes, &profile("x"), &Decisions::default(), &actor())
    };
    // XXE in a workbook.
    let xxe = {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        use std::io::Write;
        w.start_file("[Content_Types].xml", o).unwrap();
        w.write_all(b"<Types/>").unwrap();
        w.start_file("xl/sharedStrings.xml", o).unwrap();
        w.write_all(b"<!DOCTYPE s [<!ENTITY e SYSTEM \"file:///etc/passwd\">]><sst><si><t>&e;</t></si></sst>").unwrap();
        w.finish().unwrap().into_inner()
    };
    assert!(try_import("x.xlsx", &xxe).unwrap_err().contains("XXE"));
    // A zip bomb.
    let bomb = {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        use std::io::Write;
        w.start_file("xl/worksheets/sheet1.xml", o).unwrap();
        let zeros = vec![b' '; 1 << 20];
        for _ in 0..300 {
            w.write_all(&zeros).unwrap();
        }
        w.finish().unwrap().into_inner()
    };
    assert!(try_import("bomb.xlsx", &bomb).unwrap_err().contains("bomb"));
    // Path traversal in a package.
    let traversal = {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        use std::io::Write;
        w.start_file("package.json", o).unwrap();
        w.write_all(b"{}").unwrap();
        w.start_file("../../evil", o).unwrap();
        w.write_all(b"x").unwrap();
        w.finish().unwrap().into_inner()
    };
    assert!(
        lib::prepare_package(&l0, "evil.zip", &traversal, &Decisions::default(), &actor())
            .unwrap_err()
            .contains("unsafe path")
    );
    // Oversize.
    let huge = vec![b'a'; ecad_exchange::products::MAX_FILE + 1];
    assert!(try_import("huge.csv", &huge).unwrap_err().contains("over 64 MB"));
    // A legacy binary workbook.
    assert!(try_import("old.xls", &[0xd0, 0xcf, 0x11, 0xe0]).is_err());
    assert_eq!(files_of(&dir), before, "hostile files wrote nothing");

    // A fault mid-import (after some objects, before the manifest): the library is unchanged.
    let dec = plan(&dir, "b.csv", DECEMBER.as_bytes(), &profile("Example price list"), &Decisions::default());
    let dec = {
        let open: Vec<(String, Choice)> = dec.open_conflicts().into_iter().map(|k| (k, Choice::Theirs)).collect();
        plan(
            &dir,
            "b.csv",
            DECEMBER.as_bytes(),
            &profile("Example price list"),
            &Decisions { choices: open.into_iter().collect(), ..Decisions::default() },
        )
    };
    for at in 0..4 {
        ecad_project::objects::fail_write_at(Some(at));
        assert!(lib::apply_import(&dir, &dec, &dec.hash(), &actor(), vec![]).is_err(), "fault at write {at}");
        ecad_project::objects::fail_write_at(None);
        let after = library::open(&dir).unwrap();
        assert_eq!(after.manifest, l.manifest, "fault at {at}: the library is as it was");
        // Whatever objects the failed import wrote are unreferenced, listed, kept.
        assert!(library::verify(&dir, false).unwrap().intact());
    }
    apply(&dir, &dec);
    // A damaged object is reported and blocks what depends on it; repair moves it aside.
    let l = library::open(&dir).unwrap();
    let (id, entry) = l.manifest.products.iter().next().unwrap();
    std::fs::write(dir.join("objects").join(&entry.revision), b"tampered").unwrap();
    let broken = library::open(&dir).unwrap();
    assert!(broken.product(*id).is_err() && !broken.problems.is_empty());
    let r = library::verify(&dir, true).unwrap();
    assert_eq!(r.damaged.len(), 1);
    assert!(dir.join("objects/damaged").join(&entry.revision).exists(), "moved, never deleted");
}

/// The conveyor with the company library listed, saved in a folder.
fn conveyor_with_library(root: &Path) -> (std::path::PathBuf, std::path::PathBuf, Project) {
    let dir = root.join("company");
    library::create(&dir, "Company library", "test").unwrap();
    let l =
        apply(&dir, &plan(&dir, "a.csv", NOVEMBER.as_bytes(), &profile("Example price list"), &Decisions::default()));
    // A person creates a generic "contactor 9 A" in the library, and records that the
    // commercial EX-CT-9 realises it.
    let mut generic = ecad_model::Part::fresh(ProductKind::Generic, "");
    generic.description = "contactor 9 A, 24 V DC coil".into();
    generic.class = "contactor".into();
    generic.functions = vec![
        ecad_model::product::ProductFunction {
            kind: ecad_model::product::FunctionKind::Coil,
            terminals: vec!["A1".into(), "A2".into()],
            symbol: None,
            description: String::new(),
        },
        ecad_model::product::ProductFunction {
            kind: ecad_model::product::FunctionKind::MainPole,
            terminals: ["1", "2", "3", "4", "5", "6"].map(String::from).to_vec(),
            symbol: None,
            description: String::new(),
        },
        ecad_model::product::ProductFunction {
            kind: ecad_model::product::FunctionKind::NormallyOpen,
            terminals: vec!["13".into(), "14".into()],
            symbol: None,
            description: String::new(),
        },
        ecad_model::product::ProductFunction {
            kind: ecad_model::product::FunctionKind::NormallyClosed,
            terminals: vec!["21".into(), "22".into()],
            symbol: None,
            description: String::new(),
        },
    ];
    for (k, raw) in [("rated_current", "9 A"), ("coil_voltage", "24 V")] {
        let def = ecad_model::product::spec_def(k).unwrap();
        generic.specs.push(ecad_model::product::Spec {
            name: k.into(),
            unknown: false,
            raw: raw.into(),
            value: ecad_model::product::parse_spec(def, raw, ecad_model::product::Decimal::Auto),
        });
    }
    generic.stamp(&ecad_model::catalogue::entered("person", "now"));
    let mut ex = by_number(&l, "Example", "EX-CT-9").clone();
    ex.realises = Some(generic.id);
    ex.provenance.insert("realises".into(), ecad_model::catalogue::entered("person", "now"));
    lib::commit_products(&dir, l.manifest.generation, vec![generic, ex], vec![], "edit", "generic contactor", &actor())
        .unwrap();
    let pdir = root.join("conveyor");
    let mut p = ecad_model::conveyor::conveyor().unwrap();
    let l = library::open(&dir).unwrap();
    p.apply(Command::SetLibraries(vec![ecad_model::product::LibraryRef {
        id: l.id(),
        name: l.manifest.name.clone(),
        path: "../company".into(),
    }]))
    .unwrap();
    ecad_project::save(&p, &pdir).unwrap();
    (pdir, dir, p)
}

#[test]
fn m9_generic_to_commercial_selection_keeps_the_device_and_reconciles_terminals() {
    let root = tempfile::tempdir().unwrap();
    let (pdir, ldir, mut p) = conveyor_with_library(root.path());
    let ctx = Context::load(&pdir, &p, &actor());
    assert!(ctx.problems.is_empty(), "{:?}", ctx.problems);
    let reference = ecad_model::conveyor::conveyor().unwrap();
    let k2 = p.device_by_tag("-K2").unwrap().id;
    let generic = ctx.libraries[0].catalogue.products.values().find(|x| x.kind == ProductKind::Generic).unwrap().id;

    // -K2 is designed with the generic contactor (taken from the library), drawn and wired.
    op(&ctx, &mut p, "take_product", json!({ "product": format!("id:{}", generic.0) }));
    let r = op(
        &ctx,
        &mut p,
        "replace_product",
        json!({ "device": "-K2", "product": format!("id:{}", generic.0), "accept_incompatible": "yes" }),
    );
    assert!(r["unmatched"].as_array().unwrap().is_empty(), "the generic pattern covers -K2's terminals: {r}");
    // Until a selection: the BOM shows it "to be selected", a check lists it, release fails.
    let bom = ecad_reports::bom(&p);
    let row = bom.iter().find(|r| r.devices.iter().any(|d| d.ends_with("-K2"))).unwrap();
    assert_eq!(row.number, "to be selected");
    assert!(ecad_rules::check(&p).iter().any(|c| c.rule == "unresolved-selection"));
    let release = ecad_rules::release::validate(&p);
    assert!(
        release.blocking.iter().any(|b| b.rule == "unresolved-selection" && b.message.contains("-K2")),
        "{}",
        release.summary()
    );

    // Select the commercial product: previewed, terminals by designation and function.
    // Two makers number a contactor EX-CT-9: the reference by number is refused, by id taken.
    assert!(
        registry::query_with(
            &ctx,
            &p,
            "preview_replacement",
            &json!({ "device": "-K2", "product": "EX-CT-9", "library": "1" })
        )
        .unwrap_err()
        .contains("names 2 products")
    );
    let ex = format!("id:{}", by_number(&ctx.libraries[0], "Example", "EX-CT-9").id.0);
    let preview = query(&ctx, &p, "preview_replacement", json!({ "device": "-K2", "product": ex, "library": "1" }));
    assert_eq!(preview["compatible"], json!(true), "{preview}");
    let unmatched: Vec<&str> = preview["unmatched"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert_eq!(unmatched, ["13", "14", "21", "22"], "the auxiliary contacts aren't on the bare contactor");
    assert!(
        preview["matches"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["to"].is_null())
            .all(|m| m["wires"].as_u64().unwrap() > 0)
    );
    // Replacement is applied only after a person reviewed it: never by automation.
    assert_eq!(registry::find("replace_product").unwrap().class.automation(), None);
    let before = p.clone();
    let r = op(&ctx, &mut p, "replace_product", json!({ "device": "-K2", "product": ex, "library": "1" }));
    assert_eq!(r["to"], json!("Example EX-CT-9"));
    // Same device, section, location, drawings, wires, PLC assignments; terminal ids kept.
    let d = p.device(k2).unwrap();
    let d0 = before.device(k2).unwrap();
    assert_eq!((d.id, &d.tag, d.section, d.location), (d0.id, &d0.tag, d0.section, d0.location));
    assert_eq!(p.functions, before.functions, "drawings untouched");
    assert_eq!(p.connections, before.connections, "wires untouched");
    assert_eq!(p.undrawn, before.undrawn);
    assert_eq!(p.panel_items, before.panel_items);
    let ids = |q: &Project| {
        q.terminals.values().filter(|t| t.device == k2).map(|t| (t.id, t.designation.clone())).collect::<Vec<_>>()
    };
    assert_eq!(ids(&p), ids(&before), "every terminal kept, with its id and designation");
    for (tag, dev) in &reference.devices {
        if *tag != k2 {
            assert_eq!(p.devices[tag].tag, dev.tag, "nothing else renumbered");
        }
    }
    // The unmatched wired terminals stay, flagged; release still blocked until reconciled.
    assert_eq!(p.unreconciled_terminals().len(), 4);
    assert!(ecad_rules::release::validate(&p).blocking.iter().any(|b| b.rule == "unreconciled-terminal"));
    // A person adds the auxiliary block and reconciles each terminal.
    op(&ctx, &mut p, "take_product", json!({ "product": "EX-AUX-11" }));
    op(&ctx, &mut p, "add_device_product", json!({ "device": "-K2", "product": "EX-AUX-11" }));
    for t in ["13", "14", "21", "22"] {
        op(&ctx, &mut p, "reconcile_terminal", json!({ "device": "-K2", "terminal": t, "action": "accept" }));
    }
    assert!(p.unreconciled_terminals().is_empty());
    assert_eq!(p.connections, before.connections);

    // Imported and suggested data blocks release until a person verifies it.
    let blocking: Vec<String> = ecad_rules::release::validate(&p).blocking.iter().map(|b| b.rule.to_owned()).collect();
    assert!(blocking.iter().all(|r| r == "unverified-data"), "{blocking:?}");
    // An assistant can't verify.
    let call = OpCall { op: "verify_product".into(), args: json!({ "product": "EX-CT-9", "fields": "all" }) };
    let rev = ecad_project::state::committed(&pdir).unwrap();
    assert!(change::prepare_with(&ctx, &p, rev, assistant(), "", "", vec![call]).unwrap_err().contains("assistant"));
    for product in ["EX-CT-9", "EX-AUX-11", &format!("id:{}", generic.0)] {
        op(
            &ctx,
            &mut p,
            "verify_product",
            json!({ "product": product, "fields": "all", "note": "checked against the data sheet" }),
        );
    }
    let release = ecad_rules::release::validate(&p);
    assert!(release.releasable(), "{}", release.summary());
    // The BOM orders the commercial product and its accessory.
    let bom = ecad_reports::bom(&p);
    assert!(bom.iter().any(|r| r.number == "EX-CT-9" && r.devices.iter().any(|d| d.ends_with("-K2"))));
    assert!(bom.iter().any(|r| r.number == "EX-AUX-11"));
    assert!(!bom.iter().any(|r| r.number == "to be selected"));

    // Saved and reopened: the same project, its pinned revisions read from objects/.
    ecad_project::save(&p, &pdir).unwrap();
    let q = ecad_project::load(&pdir).unwrap();
    assert_eq!(q, p);
    assert!(q.missing_objects().is_empty());
    assert!(ecad_project::state::verify(&pdir, &ecad_project::state::Quiet).unwrap().clean());
    let _ = ldir;
}

#[test]
fn m9_library_to_project_refresh_is_three_way_from_the_pinned_revision() {
    let root = tempfile::tempdir().unwrap();
    let (pdir, ldir, mut p) = conveyor_with_library(root.path());
    let ctx = Context::load(&pdir, &p, &actor());
    op(&ctx, &mut p, "take_product", json!({ "product": "EX-PB-1" }));
    let id = registry::products::find_product(&p, "EX-PB-1").unwrap();
    // The project edits its copy's code; the library's next import changes the width and
    // description (and the person accepts the list's description in the library).
    op(&ctx, &mut p, "edit_product", json!({ "product": "EX-PB-1", "field": "code", "value": "OUR-PB-1" }));
    let l = library::open(&ldir).unwrap();
    let d0 = plan(&ldir, "b.csv", DECEMBER.as_bytes(), &profile("Example price list"), &Decisions::default());
    assert!(d0.open_conflicts().is_empty());
    apply(&ldir, &d0);
    let _ = l;
    ecad_project::save(&p, &pdir).unwrap();
    let mut p = ecad_project::load(&pdir).unwrap();
    let ctx = Context::load(&pdir, &p, &actor());
    let preview = query(&ctx, &p, "preview_refresh", json!({ "product": "EX-PB-1" }));
    let taken: Vec<&str> = preview["taken"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(taken.contains(&"width") && taken.contains(&"description"), "{preview}");
    assert_eq!(preview["kept"], json!(["code"]), "the project's edit is kept");
    assert!(preview["conflicts"].as_array().unwrap().is_empty());
    let pinned = p.parts[&id].pin.clone().unwrap().revision;
    op(&ctx, &mut p, "refresh_product", json!({ "product": "EX-PB-1" }));
    let part = &p.parts[&id];
    assert_eq!((part.code.as_str(), part.width), ("OUR-PB-1", Some(23.0)));
    assert_ne!(part.pin.as_ref().unwrap().revision, pinned);
    // A both-changed field is a conflict to decide.
    op(&ctx, &mut p, "edit_product", json!({ "product": "EX-PB-1", "field": "width", "value": "24" }));
    let l = library::open(&ldir).unwrap();
    let mut lp = l.catalogue.products[&id].clone();
    lp.width = Some(25.0);
    lib::commit_products(&ldir, l.manifest.generation, vec![lp], vec![], "edit", "width", &actor()).unwrap();
    let ctx = Context::load(&pdir, &p, &actor());
    let preview = query(&ctx, &p, "preview_refresh", json!({ "product": "EX-PB-1" }));
    assert_eq!(preview["conflicts"][0]["field"], json!("width"));
    assert!(
        registry::lower_with(&ctx, &p, "refresh_product", &json!({ "product": "EX-PB-1" }))
            .unwrap_err()
            .contains("conflicts")
    );
    op(&ctx, &mut p, "refresh_product", json!({ "product": "EX-PB-1", "choices": "width=project" }));
    assert_eq!(p.parts[&id].width, Some(24.0));
    // The base is read from objects/: once it is missing, refresh is refused and release
    // blocked, never guessed.
    ecad_project::save(&p, &pdir).unwrap();
    let rev = p.parts[&id].pin.clone().unwrap().revision;
    std::fs::remove_file(pdir.join("objects").join(&rev)).unwrap();
    let q = ecad_project::load(&pdir).unwrap();
    assert_eq!(q.missing_objects().len(), 1);
    let ctx = Context::load(&pdir, &q, &actor());
    assert!(
        registry::query_with(&ctx, &q, "preview_refresh", &json!({ "product": "EX-PB-1" }))
            .unwrap_err()
            .contains("missing")
    );
    assert!(ecad_rules::release::validate(&q).blocking.iter().any(|b| b.rule == "missing-object"));
}

#[test]
fn m9_bom_mechanical_accessory_variant_user_created_and_custom_completion() {
    let root = tempfile::tempdir().unwrap();
    let (pdir, _, mut p) = conveyor_with_library(root.path());
    let ctx = Context::load(&pdir, &p, &actor());
    for n in ["EX-ENC-600", "EX-RAIL-35", "EX-AUX-11", "EX-CT-9-230"] {
        op(&ctx, &mut p, "take_product", json!({ "product": n }));
    }
    // Mechanical products in the cabinet, an accessory on -K1, a variant on a new relation.
    op(&ctx, &mut p, "add_location_product", json!({ "location": "+CAB", "product": "EX-ENC-600" }));
    op(&ctx, &mut p, "add_location_product", json!({ "location": "+CAB.P", "product": "EX-RAIL-35", "quantity": 2 }));
    op(&ctx, &mut p, "add_device_product", json!({ "device": "-K1", "product": "EX-AUX-11" }));
    // The variant (230 V coil) replaces -K1's contactor once declared a variant of it.
    op(
        &ctx,
        &mut p,
        "edit_product",
        json!({ "product": "EX-CT-9-230", "field": "relation:variant", "value": "EX-CT-4KW-24DC" }),
    );
    let r = op(
        &ctx,
        &mut p,
        "replace_product",
        json!({ "device": "-K1", "product": "EX-CT-9-230", "from": "EX-CT-4KW-24DC" }),
    );
    assert_eq!(r["compatible"], json!(true), "{r}");
    // A user-created generic product on a new device's place: -Q1's spare.
    op(
        &ctx,
        &mut p,
        "create_product",
        json!({ "kind": "generic", "description": "motor protection 1.6 A", "class": "motor protection" }),
    );
    let generic =
        p.parts.values().find(|x| x.kind == ProductKind::Generic && x.description.starts_with("motor")).unwrap().id;
    assert!(p.parts[&generic].unverified().iter().all(|(_, o)| *o == Origin::Entered), "entered, unverified");
    op(
        &ctx,
        &mut p,
        "replace_product",
        json!({ "device": "-Q1", "product": format!("id:{}", generic.0), "accept_incompatible": "yes" }),
    );
    let bom = ecad_reports::bom(&p);
    let find = |n: &str| bom.iter().find(|r| r.number == n).unwrap_or_else(|| panic!("{n} in {bom:#?}"));
    assert_eq!(find("EX-ENC-600").devices, ["+CAB"]);
    assert_eq!(find("EX-RAIL-35").quantity, 2);
    assert!(find("EX-AUX-11").devices.iter().any(|d| d.ends_with("-K1")));
    assert!(find("EX-CT-9-230").devices.iter().any(|d| d.ends_with("-K1")));
    assert!(find("to be selected").devices.iter().any(|d| d.ends_with("-Q1")));
    // A custom component is a placeholder until a person marks it complete.
    op(
        &ctx,
        &mut p,
        "create_product",
        json!({ "kind": "custom", "description": "Wired sub-panel", "code": "INT-SP-1" }),
    );
    let custom = p.parts.values().find(|x| x.kind == ProductKind::Custom).unwrap().id;
    assert!(p.parts[&custom].is_placeholder());
    op(&ctx, &mut p, "add_location_product", json!({ "location": "+CAB", "product": "INT-SP-1" }));
    assert!(ecad_reports::bom(&p).iter().any(|r| r.number == "to be selected" && r.devices == ["+CAB"]));
    op(&ctx, &mut p, "complete_product", json!({ "product": "INT-SP-1" }));
    assert!(!p.parts[&custom].is_placeholder());
    assert!(ecad_reports::bom(&p).iter().any(|r| r.number == "INT-SP-1"));
    // Consistency: the registry, the checks, release and the BOM agree.
    let unresolved = query(&ctx, &p, "unresolved_selections", json!({}));
    assert_eq!(unresolved["unresolved"].as_array().unwrap().len(), p.unresolved_selections().len());
    assert_eq!(
        ecad_rules::release::validate(&p).blocking.iter().filter(|b| b.rule == "unresolved-selection").count(),
        p.unresolved_selections().len()
    );
    let csv = ecad_reports::csv(&p, "bom").unwrap().unwrap();
    assert!(csv.contains("to be selected"));
    ecad_project::save(&p, &pdir).unwrap();
    assert_eq!(ecad_project::load(&pdir).unwrap(), p);
}

#[test]
fn m9_product_changes_carry_safety_impact_and_assistants_cant_weaken_it() {
    let root = tempfile::tempdir().unwrap();
    let (pdir, _, p) = conveyor_with_library(root.path());
    let ctx = Context::load(&pdir, &p, &actor());
    // A product-only change to the safety relay's product: -K3 changes though its record
    // doesn't; a direct safety impact.
    let lowered = registry::lower_with(
        &ctx,
        &p,
        "edit_product",
        &json!({ "product": "EX-SR-2CH", "field": "description", "value": "Safety relay, revised" }),
    )
    .unwrap();
    let mut after = p.clone();
    after.apply(Command::Batch(lowered.commands)).unwrap();
    let impact = change::compare(&p, &after, &ecad_project::state::Quiet).unwrap();
    assert!(impact.products.iter().any(|i| i.before.contains("EX-SR-2CH")));
    assert!(impact.devices.is_empty(), "no device record changes");
    assert!(impact.safety_direct.iter().any(|s| s.contains("-K3")), "{impact:?}");
    // A product of a device that shares a potential with safety-related equipment: indirect.
    let lowered = registry::lower_with(
        &ctx,
        &p,
        "edit_product",
        &json!({ "product": "EX-PS-24-5", "field": "description", "value": "PSU" }),
    )
    .unwrap();
    let mut after = p.clone();
    after.apply(Command::Batch(lowered.commands)).unwrap();
    let impact = change::compare(&p, &after, &ecad_project::state::Quiet).unwrap();
    assert!(impact.safety(), "{impact:?}");
    // A person marks the pushbutton product a safety component: its users become
    // safety-related. An assistant can't take that back.
    let mut q = p.clone();
    op(&ctx, &mut q, "edit_product", json!({ "product": "EX-PB-RED", "field": "safety", "value": "yes" }));
    let s2 = q.device_by_tag("-S2").unwrap().id;
    assert!(q.is_safety_related(s2));
    let call =
        OpCall { op: "edit_product".into(), args: json!({ "product": "EX-PB-RED", "field": "safety", "value": "no" }) };
    let rev = ecad_project::state::committed(&pdir).unwrap();
    let err = change::prepare_with(&ctx, &q, rev.clone(), assistant(), "", "", vec![call.clone()]).unwrap_err();
    assert!(err.contains("weaken"), "{err}");
    // Nor by selecting a non-safety product for the device.
    let call = OpCall {
        op: "replace_product".into(),
        args: json!({ "device": "-S2", "product": "EX-PB-GREEN", "accept_incompatible": "yes" }),
    };
    assert!(
        change::prepare_with(&ctx, &q, rev.clone(), assistant(), "", "", vec![call]).unwrap_err().contains("weaken")
    );
    // A person may, with the safety impact shown.
    assert!(
        change::prepare_with(
            &ctx,
            &q,
            rev,
            Actor::person(),
            "",
            "",
            vec![OpCall {
                op: "edit_product".into(),
                args: json!({ "product": "EX-PB-RED", "field": "safety", "value": "no" })
            }]
        )
        .is_ok()
    );
}

#[test]
fn m9_mcp_reads_the_project_s_libraries_and_only_proposes() {
    let root = tempfile::tempdir().unwrap();
    let (pdir, _, _) = conveyor_with_library(root.path());
    let mut server = ecad_mcp::Server::open(&pdir).unwrap();
    let call = |server: &mut ecad_mcp::Server, name: &str, args: Value| {
        server.handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } })).unwrap()
    };
    server.handle(&json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "clientInfo": { "name": "m9", "version": "1" } } })).unwrap();
    let hits = call(&mut server, "library_search", json!({ "query": "contactor" }));
    let text = hits["result"]["content"][0]["text"].as_str().unwrap().to_owned();
    assert!(text.contains("EX-CT-9"), "{text}");
    // A proposal to take a product: stored, nothing applied.
    let before = ecad_project::load(&pdir).unwrap();
    let r = call(&mut server, "prepare_take_product", json!({ "product": "EX-PB-1" }));
    assert_ne!(r["result"]["isError"], json!(true), "{r}");
    assert_eq!(ecad_project::load(&pdir).unwrap(), before, "proposal only");
    // Verification is never an assistant's.
    let r = call(&mut server, "prepare_verify_product", json!({ "product": "EX-CT-4KW-24DC", "fields": "all" }));
    assert_eq!(r["result"]["isError"], json!(true));
    // No tool names a folder.
    let tools = server.handle(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} })).unwrap();
    let names: Vec<String> =
        tools["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_owned()).collect();
    assert!(!names.iter().any(|n| n.contains("use_library")));
}

#[test]
fn m9_the_desktop_session_previews_confirms_and_agrees_with_the_registry() {
    use ecad_editor::session::{Session, UiEvent};
    let root = tempfile::tempdir().unwrap();
    let (pdir, _, _) = conveyor_with_library(root.path());
    let mut s = Session::open(&pdir).unwrap();
    s.handle(UiEvent::LibrarySearch { query: "pushbutton".into() });
    let f = s.frame(None, [0, 0, 0]);
    assert!(f.library.hits.iter().any(|h| h.label.contains("EX-PB-1")), "{:?}", f.library);
    assert_eq!(f.library.libraries, ["Company library"]);
    // Taking a product is previewed; nothing changes until confirmed.
    let before = f.parts.len();
    s.handle(UiEvent::Product { op: "take_product".into(), args: json!({ "product": "EX-PB-1" }) });
    let f = s.frame(None, [0, 0, 0]);
    assert!(f.product_change.is_some(), "{}", f.status);
    assert_eq!(f.parts.len(), before);
    s.handle(UiEvent::ConfirmProductChange);
    assert_eq!(s.frame(None, [0, 0, 0]).parts.len(), before + 1);
    // A replacement shows its terminal mapping first.
    s.handle(UiEvent::Product {
        op: "replace_product".into(),
        args: json!({ "device": "-S1", "product": "EX-PB-1", "accept_incompatible": "yes" }),
    });
    let f = s.frame(None, [0, 0, 0]);
    let change = f.product_change.clone().unwrap();
    assert!(change.mapping.iter().any(|(d, to, ..)| d == "13" && to == "13"), "{change:?}");
    s.handle(UiEvent::CancelProductChange);
    assert!(s.frame(None, [0, 0, 0]).product_change.is_none());
    // An ordinary edit applies at once, as one undo step.
    s.handle(UiEvent::Product {
        op: "create_product".into(),
        args: json!({ "kind": "generic", "description": "spare relay" }),
    });
    let f = s.frame(None, [0, 0, 0]);
    assert!(f.product_change.is_none(), "{}", f.status);
    assert_eq!(f.parts.len(), before + 2);
    s.handle(UiEvent::Key { key: ecad_editor::session::KeyName::Undo });
    assert_eq!(s.frame(None, [0, 0, 0]).parts.len(), before + 1);
    // What the panel counts is what the registry, checks and release say.
    let f = s.frame(None, [0, 0, 0]);
    assert_eq!(f.library.unresolved, 0);
    s.handle(UiEvent::Save);
    let saved = ecad_project::load(&pdir).unwrap();
    assert_eq!(saved.unresolved_selections().len(), f.library.unresolved);
    assert!(saved.parts.values().any(|x| x.number == "EX-PB-1" && x.pin.is_some()));
}
