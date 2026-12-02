//! `ecad library ...`: components libraries from the command line (M9).
//!
//! Reading is free. A library change is prepared and printed as a plan with its hash (a dry
//! run, nothing written); `--apply --expect <hash>` applies exactly that plan, against exactly
//! the generation it was made at, as one transaction with its import report. Products come into
//! a project through the registry (`ecad run <project> take_product ...`), within the project's
//! own rules.

use ecad_editor::change::Actor;
use ecad_editor::library as lib;
use ecad_model::catalogue::{Decisions, ImportPlan, ImportProfile};
use ecad_project::library;
use serde_json::json;
use std::path::Path;
use std::process::ExitCode;

pub const USAGE: &str = "\
  Components libraries (M9):
  ecad library create <library-dir> <name>
      A new, empty library in a new or empty folder.
  ecad library show <library-dir> [<product>] [--json]
      The library's products, or one product with its revision, provenance and verification.
  ecad library search <library-dir> <words>... [--json]
  ecad library import <library-dir> <list.csv|.xlsx|.xml|.json> --source <name> [--manufacturer <m>]
        [--sheet <s>] [--header-row <n>] [--map <title>=<field>]... [--kind generic|custom]
        [--decimal comma|point] [--drop-unknown] [--decide <product>/<field>=ours|theirs]...
        [--same <row>=same:<product>]... [--apply --expect <plan-hash>] [--json]
      Plan an import: rows read, products added, updated, unchanged and rejected, likely
      duplicates, three-way conflicts against this source's last import, unparsed values.
      The source's saved profile is reused; --map and the others change it. Nothing is
      written without --apply --expect <the plan's hash>; open conflicts block.
  ecad library package <library-dir> <out.zip> [<product>...]
      Write a portable package of the library (or the products named), with every asset.
  ecad library import-package <library-dir> <package.zip> [--decide ...] [--apply --expect <hash>] [--json]
      Plan, then apply, a package import: validated and hash-checked, three-way, never
      overwriting.
  ecad library verify <library-dir> [--repair] [--json]
      Check every object the library reaches: missing, damaged (moved to objects/damaged/
      with --repair, never deleted) and unreferenced (listed, kept).
  ecad library reports <library-dir> [<report-id>] [--json]
      The kept import reports, or one in full.
  ecad library add <library-dir> <project-dir> <product> [--apply --expect <generation>]
      Put a product created in a project (a generic or custom definition, a commercial product
      entered by hand) into the library, with its assets: a new library product with the same
      id, its data unverified as entered. A dry run prints the library's generation; apply
      with --expect <it>.
  ecad library use <project-dir> <library-dir> [--position <n>] [--apply]
      List a library for a project (in order of preference); trusted automation within the
      project's scope with --apply, otherwise a dry run.
";

#[derive(Default)]
struct Opts {
    positional: Vec<String>,
    json: bool,
    apply: bool,
    repair: bool,
    drop_unknown: bool,
    expect: Option<String>,
    source: Option<String>,
    manufacturer: Option<String>,
    sheet: Option<String>,
    header_row: Option<usize>,
    kind: Option<String>,
    decimal: Option<String>,
    position: Option<String>,
    map: Vec<String>,
    decide: Vec<String>,
}

fn parse(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().cloned().ok_or_else(|| format!("{name} needs a value"));
        match a.as_str() {
            "--json" => o.json = true,
            "--apply" => o.apply = true,
            "--repair" => o.repair = true,
            "--drop-unknown" => o.drop_unknown = true,
            "--expect" => o.expect = Some(value("--expect")?),
            "--source" => o.source = Some(value("--source")?),
            "--manufacturer" => o.manufacturer = Some(value("--manufacturer")?),
            "--sheet" => o.sheet = Some(value("--sheet")?),
            "--header-row" => {
                o.header_row = Some(value("--header-row")?.parse().map_err(|_| "--header-row: a row number")?)
            }
            "--kind" => o.kind = Some(value("--kind")?),
            "--decimal" => o.decimal = Some(value("--decimal")?),
            "--position" => o.position = Some(value("--position")?),
            "--map" => o.map.push(value("--map")?),
            "--decide" | "--same" => o.decide.push(value(a)?),
            flag if flag.starts_with("--") => return Err(format!("unknown option `{flag}` for `ecad library`")),
            _ => o.positional.push(a.clone()),
        }
    }
    Ok(o)
}

fn open(dir: &str) -> Result<library::Library, String> {
    library::open(Path::new(dir)).map_err(|e| e.to_string())
}

fn print_plan(plan: &ImportPlan, json: bool) {
    if json {
        println!(
            "{}",
            json!({
                "plan": plan.hash(),
                "summary": plan.summary(),
                "open_conflicts": plan.open_conflicts(),
                "report": ecad_editor::library::report(plan, &Actor::External, ""),
            })
        );
        return;
    }
    println!("{}", plan.summary());
    for (title, what) in &plan.columns {
        println!("  column `{title}`: {what}");
    }
    for e in &plan.entries {
        let mut line = format!("  row {}: {:?} {} (id:{})", e.row, e.action, e.label, e.product.0);
        if let Some((old, new)) = &e.renumbered {
            line += &format!(", renumbered {old} → {new}");
        }
        if !e.taken.is_empty() {
            line += &format!("; updates {}", e.taken.join(", "));
        }
        if !e.kept.is_empty() {
            line += &format!("; keeps library edits to {}", e.kept.join(", "));
        }
        println!("{line}");
        for c in &e.conflicts {
            let decided = e.decided.get(&c.field).map_or("OPEN".to_owned(), |d| format!("{d:?}"));
            println!(
                "    conflict {}/{}: library {} | incoming {} | last import {} [{decided}]",
                e.product.0,
                c.field,
                show(&c.ours),
                show(&c.theirs),
                show(&c.base)
            );
        }
    }
    for r in &plan.rejected {
        println!("  row {}: rejected: {}", r.row, r.why);
    }
    for d in &plan.likely_duplicates {
        println!(
            "  row {}: `{}` looks like `{}` (id:{}): kept separate; --same {}=same:{} to merge",
            d.row, d.number, d.existing_number, d.existing.0, d.row, d.existing.0
        );
    }
    for m in &plan.new_manufacturers {
        println!("  new manufacturer {} (id:{})", m.name, m.id.0);
    }
    for u in &plan.unparsed {
        println!("  unparsed: {u}");
    }
    for w in &plan.warnings {
        println!("  note: {w}");
    }
    println!("plan {}", plan.hash());
}

fn show(v: &Option<serde_json::Value>) -> String {
    v.as_ref().map_or("(absent)".to_owned(), |v| v.to_string())
}

fn apply_or_dry(
    o: &Opts,
    plan: &ImportPlan,
    dir: &str,
    actor: &Actor,
    assets: Vec<Vec<u8>>,
) -> Result<ExitCode, String> {
    print_plan(plan, o.json);
    if !o.apply {
        eprintln!("dry run: nothing written (review it, then --apply --expect {})", plan.hash());
        return Ok(ExitCode::SUCCESS);
    }
    let expect = o.expect.as_deref().ok_or("--apply needs --expect <the plan's hash>: the plan you reviewed")?;
    let (l, report) = lib::apply_import(Path::new(dir), plan, expect, actor, assets)?;
    println!("applied: library {} at generation {}; report {report}", l.manifest.name, l.manifest.generation);
    Ok(ExitCode::SUCCESS)
}

pub fn run(args: &[String], all: &[String]) -> Result<ExitCode, String> {
    let o = parse(args)?;
    let actor = Actor::cli(all);
    let p: Vec<&str> = o.positional.iter().map(String::as_str).collect();
    match p.as_slice() {
        ["create", dir, name] => {
            let l = library::create(Path::new(dir), name, &actor.label()).map_err(|e| e.to_string())?;
            println!("library {} (id:{}) created", l.manifest.name, l.id().0);
            Ok(ExitCode::SUCCESS)
        }
        ["show", dir] => {
            let l = open(dir)?;
            if o.json {
                let products: Vec<serde_json::Value> = l
                    .catalogue
                    .products
                    .values()
                    .map(|x| json!({ "id": x.id.0, "label": x.label(), "kind": x.kind.name(), "complete": !x.is_placeholder() }))
                    .collect();
                println!(
                    "{}",
                    json!({ "id": l.id().0, "name": l.manifest.name, "generation": l.manifest.generation, "products": products, "problems": l.problems, "sources": l.manifest.sources.keys().collect::<Vec<_>>() })
                );
            } else {
                println!("library {} (id:{}), generation {}", l.manifest.name, l.id().0, l.manifest.generation);
                for x in l.catalogue.products.values() {
                    let state = if x.is_placeholder() { " [placeholder]" } else { "" };
                    println!("  {} {}{state} (id:{})", x.label(), x.description, x.id.0);
                }
                for s in l.manifest.sources.keys() {
                    println!("  source: {s}");
                }
                for pr in &l.problems {
                    println!("  problem: {pr}");
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        ["show", dir, product] => {
            let l = open(dir)?;
            let id = l.find(product).map_err(|e| e.to_string())?;
            let (part, revision) = l.product(id)?;
            let fields: Vec<serde_json::Value> = part
                .fields()
                .into_iter()
                .map(|(k, v)| json!({ "field": k, "value": v, "provenance": part.provenance.get(&k), "verified": part.is_verified(&k) }))
                .collect();
            let v = json!({ "id": id.0, "label": part.label(), "revision": revision, "kind": part.kind.name(), "fields": fields, "warnings": part.warnings() });
            println!("{}", if o.json { v.to_string() } else { serde_json::to_string_pretty(&v).unwrap_or_default() });
            Ok(ExitCode::SUCCESS)
        }
        ["search", dir, words @ ..] => {
            let l = open(dir)?;
            let hits = l.catalogue.search(&words.join(" "), 100);
            if o.json {
                let v: Vec<_> = hits
                    .iter()
                    .map(|x| json!({ "id": x.id.0, "label": x.label(), "description": x.description }))
                    .collect();
                println!("{}", json!(v));
            } else {
                for x in hits {
                    println!("{} {} (id:{})", x.label(), x.description, x.id.0);
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        ["import", dir, file] => {
            let l = open(dir)?;
            let source = o.source.clone().ok_or("--source <name> is needed: each source keeps its profile and base")?;
            let map = ecad_exchange::products::parse_map(&o.map)?;
            let profile: ImportProfile = lib::profile_for(&l, &source, |p| {
                if let Some(m) = &o.manufacturer {
                    p.manufacturer = Some(m.clone());
                }
                if o.sheet.is_some() {
                    p.sheet = o.sheet.clone();
                }
                if o.header_row.is_some() {
                    p.header_row = o.header_row;
                }
                p.map.extend(map);
                if let Some(k) = o.kind.as_deref().and_then(ecad_model::product::ProductKind::parse) {
                    p.kind = k;
                }
                match o.decimal.as_deref() {
                    Some("comma") => p.decimal = ecad_model::product::Decimal::Comma,
                    Some("point") => p.decimal = ecad_model::product::Decimal::Point,
                    _ => {}
                }
                if o.drop_unknown {
                    p.drop_unknown = true;
                }
            });
            let bytes = ecad_project::read_bounded(Path::new(file), ecad_exchange::products::MAX_FILE)
                .map_err(|e| e.to_string())?;
            let decisions = Decisions::parse(&o.decide)?;
            let name = Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let plan = lib::prepare_import(&l, &name, &bytes, &profile, &decisions, &actor)?;
            apply_or_dry(&o, &plan, dir, &actor, Vec::new())
        }
        ["import-package", dir, file] => {
            let l = open(dir)?;
            let bytes = ecad_project::read_bounded(Path::new(file), ecad_exchange::package::LIMITS.max_file)
                .map_err(|e| e.to_string())?;
            let decisions = Decisions::parse(&o.decide)?;
            let name = Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let (plan, pkg) = lib::prepare_package(&l, &name, &bytes, &decisions, &actor)?;
            apply_or_dry(&o, &plan, dir, &actor, pkg.assets.into_values().collect())
        }
        ["package", dir, out, products @ ..] => {
            let l = open(dir)?;
            let selection: Vec<String> = products.iter().map(|s| (*s).to_owned()).collect();
            let bytes = lib::export_package(&l, &selection)?;
            std::fs::write(out, &bytes).map_err(|e| format!("{out}: {e}"))?;
            println!("package {out}: {} bytes", bytes.len());
            Ok(ExitCode::SUCCESS)
        }
        ["verify", dir] => {
            let r = library::verify(Path::new(dir), o.repair).map_err(|e| e.to_string())?;
            if o.json {
                println!("{}", json!(r));
            } else {
                println!("{}", r.summary());
            }
            Ok(if r.intact() { ExitCode::SUCCESS } else { ExitCode::from(1) })
        }
        ["reports", dir] => {
            let l = open(dir)?;
            if o.json {
                println!("{}", json!(l.manifest.reports));
            } else {
                for r in &l.manifest.reports {
                    println!("{} {} {} {}: {}", r.id, r.at, r.source, r.file, r.summary);
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        ["reports", dir, id] => {
            let l = open(dir)?;
            let r =
                l.manifest.reports.iter().find(|r| r.id.starts_with(id)).ok_or_else(|| format!("no report `{id}`"))?;
            let bytes = l.object(&r.object).map_err(|e| e.to_string())?;
            println!("{}", String::from_utf8_lossy(&bytes));
            Ok(ExitCode::SUCCESS)
        }
        ["add", dir, project, product] => {
            let l = open(dir)?;
            let p = ecad_project::load(Path::new(project)).map_err(|e| format!("{project}: {e}"))?;
            let id = ecad_editor::registry::products::find_product(&p, product)?;
            let mut part = p.parts.get(&id).cloned().ok_or("no such product")?;
            if l.manifest.products.contains_key(&id) {
                return Err(format!("{} is already in the library: refresh the project's copy instead", part.label()));
            }
            part.pin = None;
            let assets: Vec<Vec<u8>> = part
                .assets
                .iter()
                .map(|a| {
                    p.objects
                        .get(&a.sha256)
                        .map(|o| o.bytes().to_vec())
                        .ok_or_else(|| format!("asset `{}` is missing", a.name))
                })
                .collect::<Result<_, _>>()?;
            // The reviewed addition (F05): this library as it is (id, generation, manifest
            // digest), this product's exact bytes and its assets' contents.
            let rev = ecad_model::product::revision_bytes(&part)?;
            let mut bound = format!(
                "{}\n{}\n{}\n{}\n",
                l.id().0,
                l.manifest.generation,
                l.catalogue.digest,
                ecad_model::product::sha256_hex(&rev)
            );
            for a in &assets {
                bound += &ecad_model::product::sha256_hex(a);
                bound.push('\n');
            }
            let plan = format!("sha256:{}", ecad_model::product::sha256_hex(bound.as_bytes()));
            println!(
                "adds {} (id:{}) to library {} at generation {}",
                part.label(),
                id.0,
                l.manifest.name,
                l.manifest.generation
            );
            if !o.apply {
                eprintln!("dry run: nothing written (--apply --expect {plan})");
                return Ok(ExitCode::SUCCESS);
            }
            let expect = o.expect.as_deref().ok_or("--apply needs --expect <plan> (from the dry run)")?;
            if actor.is_assistant() {
                return Err("an assistant can't change a library".into());
            }
            if expect != plan {
                return Err(format!(
                    "refused: the library or the product changed since it was reviewed (expected {expect}, now {plan}): review it again"
                ));
            }
            let change = library::Change {
                by: actor.label(),
                kind: "add".into(),
                summary: format!("{} added from {project}", part.label()),
                products: vec![part],
                assets,
                ..l.change()
            };
            let l = library::commit(Path::new(dir), change).map_err(|e| e.to_string())?;
            println!("applied: library {} at generation {}", l.manifest.name, l.manifest.generation);
            Ok(ExitCode::SUCCESS)
        }
        ["use", project, dir] => {
            let l = open(dir)?;
            let mut v = json!({ "id": l.id().0.to_string(), "name": l.manifest.name, "path": dir });
            if let Some(pos) = &o.position {
                v["position"] = json!(pos.parse::<f64>().map_err(|_| "--position: a number")?);
            }
            let done = ecad_editor::change::automate(Path::new(project), "use_library", &v, o.apply, actor)?;
            println!("{}", done.impact.summary());
            match &done.record {
                Some(r) => println!("applied; change record {}", r.id),
                None => eprintln!("dry run: nothing changed (add --apply, within the project's automation scope)"),
            }
            Ok(ExitCode::SUCCESS)
        }
        _ => Err(format!("wrong arguments for `ecad library`\n\n{USAGE}")),
    }
}
