//! `ecad`: Electric Studio without a window, for scripts and CI. See [`USAGE`].
//!
//! Exit codes: 0 done; 1 `check` found errors (or, with `--strict`, warnings); 2 the command
//! couldn't run (bad arguments, a project that doesn't load, a file that can't be written).

mod assist;
mod library;
mod lifecycle;

use ecad_model::Project;
use ecad_view::Formats;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
ecad: Electric Studio from the command line

usage:
  ecad template list
  ecad template show <name> <revision> [library-dir]
  ecad template publish <library-dir> <template.json>
  ecad module list <module-library-dir>
  ecad module show <name> <revision> <module-library-dir>
  ecad module publish <module-library-dir> <module.json> [circuit-library-dir]
      Functional module libraries (M16): each revision is one immutable file holding the
      definition and the circuit templates it pins. `publish` admits a complete module, or
      resolves a bare definition's pinned templates from a circuit library (missing or
      different digests are refused). Instantiate with `ecad run <dir> instantiate_module
      record=@<record.json>` (a structured argument may be read from a file with @).
  ecad assist status [--endpoint <url>] [--json]
  ecad assist enable|disable <project-dir> [--model <name>] [--endpoint <url>] [--exclude <list>]
  ecad assist ask <project-dir> <question…> [--model <name>] [--endpoint <url>] [--json]
      The read-only local assistant (AI1) with an Ollama on this computer (loopback only;
      Electric Studio never installs Ollama or downloads models). `enable` is your explicit
      choice for one project folder, kept in your own settings, not in the project; --exclude
      sets what is never given to a model (customer,plant,notes,people or none; default
      customer,plant,notes). `ask` answers from the project's read-only queries only and
      never changes anything; queries and refusals are listed on stderr.
  ecad check <project-dir> [--json] [--strict] [--release]
      Summarise the project and list its errors and warnings.
      --json    print the result as JSON instead
      --strict  fail on warnings too
  ecad export <project-dir> <out-dir> [--only <formats>] [--release]
      Write drawings.pdf (all pages), a DXF, DWG, PNG and SVG per page, the reports as CSV,
      and the PLC channels as a TIA Portal tag table (tia-plc-tags.xlsx).
      --only    a comma-separated subset of: pdf, dxf, dwg, png, svg, reports
      --release refuse unless the release validation passes; otherwise the export is a
                draft (unreleased)
  ecad report <project-dir> <report>
      Print one report as CSV: wire-list, bom, terminal-diagram, plc-io-list,
      cable-list, table-of-contents, devices-without-parts, panel-cut-list,
      wire-totals, netlist
  ecad import-tia <project-dir> <tags.xlsx> [--apply]
      Take PLC symbols and comments from a TIA Portal PLC tags export, matched by
      address. Tags at other addresses are listed, not added.
  ecad import-dxf <project-dir> <page> <drawing.dxf|.dwg> [--units mm|cm|m|inch|feet] [--apply]
      Put an existing drawing behind a page (its name, or #n) to redraw over. The file is
      read in a separate worker process.
  ecad import-geometry <drawing.dxf|.svg> [--scale <factor>] [--json]
      Read a DXF or SVG drawing in the contained worker and report what a symbol or
      component editor would get: digest, units, scale, bounds, layers, converted and
      left-out entities, losses, disabled content (scripts, external references) and
      warnings. --scale multiplies the units as read (unitless DXF as mm, SVG px at 96
      per inch); files with unknown units need one before an editor places them.
      Nothing is written; placing it is done in the app's editor.
  ecad remove-underlay <project-dir> <page> [--apply]
      Take a page's underlay away.
  ecad new-sample <project-dir> [start|contacts|potentials|terminals|plc|power|library|reference|conveyor|cad]
      Write a sample project (default: start).
  ecad numbering <project-dir> [--json]
      List the numbering policies, capacities, reserved and retired identifiers.
  ecad reserve <project-dir> <identifier>... [--note <text>] [--apply]
  ecad unreserve <project-dir> <identifier>... [--apply]
  ecad retire <project-dir> <identifier>... [--note <text>] [--apply]
  ecad reclaim <project-dir> <identifier>... [--apply]
      Keep identifiers free for an extension, release them, retire them, or allow a retired
      one to be used again. Identifiers: tag:-K10, tag:-K10..-K19, cable:-W9, wire:W5,
      terminal:-X3:7..9, address:I1.0..I1.3, core:-W1:3, page:3a.
  ecad renumber <project-dir> wires|devices|pages|terminals:<strip> [--json]
      Preview renumbering; nothing changes. Renumbering is a global operation: prepare it
      (`ecad prepare <dir> renumber_devices`), have it approved in the app, then apply it
      with `ecad apply`.
  ecad query <project-dir> <query> [name=value...]
      Run any query of the engineering registry and print its JSON (list_cad_layers,
      list_annotations page=1, list_module_instances …).
  ecad run <project-dir> <operation> [name=value...] [--apply] [--json]
      Run any operation of the engineering registry (`ecad operations` lists them).
  ecad structure <project-dir> [--json]
      List the machine structure (M8): sections (=) and locations (+) with their devices,
      the designation convention, and every device's full designation. Structure edits are
      registry operations (add_section, assign_device, rename_section, ...); one that
      relabels installed devices is never applied by --apply: prepare it, have it approved
      in the app, then `ecad apply`.
  ecad requirements <project-dir> [section=<designation>] [after=<uuid>] [--json]
      List draft equipment requirements, their typed parameters and linked device IDs.

  Engineering interface (AI0). Command-line use falls into three classes (D42):
  - read-only: check, export, report, numbering, renumber previews, operations, proposals,
    preview, revision, verify, and every editing command without --apply (a dry run that
    prints what would change);
  - trusted automation: --apply runs an edit, numbering or import operation only if the
    project's automation scope (set by a person in the app) allows its class, records a
    change record with the actor (OS user, host, command line, version) and saves; global
    operations (renumbering) and safety-related changes are outside any scope;
  - consequential changes: `ecad prepare` stores a change set as a proposal; a person
    reviews it in the app and approves it for the CLI; `ecad apply <dir> <id> --expect
    <revision>` applies exactly that proposal at exactly that revision, consuming the
    approval in the same transaction. AI and MCP proposals are applied in the app only.
  This is application-level enforcement, not a security boundary (D31).

  ecad operations [--json]
      List the registry: queries and operations with their classes and arguments.
  ecad prepare <project-dir> <operation> [name=value...] [--title <t>] [--rationale <r>] [--json]
      Prepare a change set and store it as a proposal (nothing else changes).
  ecad proposals <project-dir> [--json]
  ecad preview <project-dir> <proposal-id> [--json]
      List proposals; show one's preview against the project now.
  ecad apply <project-dir> <proposal-id> --expect <revision>
      Apply an approved proposal (see above). Refused, and recorded, if anything differs.
  ecad revision <project-dir>
      Print the committed revision (for --expect).
  ecad verify <project-dir> [--json]
      Compare the folder with its committed manifest: outside changes, missing, damaged
      and unexpected files. Exit 1 if it doesn't match.
  ecad layout <project-dir> [--json]
      The layouts (M15): every plate, door and machine layout with its location, the
      not-placed-yet equipment and where it belongs, the layout findings (plate-full,
      rail-full, overlaps, clearances, mounting, cut-outs, missing geometry, incomplete cable
      routes) and the cable lengths. Exit 1 with a blocking finding. Edits through
      `ecad run <dir> place_on_layout page=L1 device=-K1 x=50 y=80`, `set_cable_route`,
      `set_cable_lengths` …; `place_unplaced` is global: a dry run here, approved in the app.
  ecad docs <project-dir> [--json]
      The documentation set (M14): every document sheet as current, stale, missing,
      orphaned or deleted, and the documentation findings. Generation is a global operation:
      `ecad run <dir> generate_documentation [kinds=bom,terminals] [strip=-X1]` previews it;
      `ecad prepare` stores it for approval in the app. Language and translations:
      `ecad run <dir> set_documentation_language secondary=de print=both`,
      `ecad run <dir> set_translation key=device:-K1 text=...`.
  ecad check <project-dir> --release
      The shared release validation: exit 1 if anything blocks a release.
  ecad demo <out-dir>
      export for the built-in sample, without a project folder.
  ecad --help | --version

Commands that save a project write format 2. Saving a format 1 project whose conversion
found ambiguous mappings (kept apart, nothing merged) needs --accept-conversion.

exit codes: 0 done, 1 check failed, 2 the command couldn't run";

/// What `--only` can name.
const PARTS: [&str; 6] = ["pdf", "dxf", "dwg", "png", "svg", "reports"];

/// Say on stderr when a save is about to upgrade an older project's format.
/// Before a save: say when it upgrades an older project's format, and refuse to save a
/// format 1 conversion that found ambiguous mappings unless `--accept-conversion` says to
/// save them as converted (kept apart, nothing merged).
fn before_save(dir: &str, accept: bool) -> Result<(), String> {
    let findings = ecad_project::conversion_findings(Path::new(dir)).map_err(|e| e.to_string())?;
    if !findings.is_empty() && !accept {
        let list: Vec<String> = findings.iter().map(ToString::to_string).collect();
        return Err(format!(
            "{dir}: converting from format 1 kept these apart without merging them: {}; resolve them in the app, or pass --accept-conversion to save them so",
            list.join("; ")
        ));
    }
    if let Some(note) = ecad_project::upgrade_note(Path::new(dir)) {
        eprintln!("note: {dir}: {note}");
    }
    Ok(())
}

/// `ecad numbering`: the project's numbering state.
fn numbering(p: &Project, json: bool) -> Result<ExitCode, String> {
    use ecad_model::numbering::Kind;
    let n = &p.numbering;
    let list = |m: &std::collections::BTreeMap<ecad_model::Identifier, String>| -> Vec<(String, String)> {
        m.iter().map(|(id, note)| (p.describe_identifier(id), note.clone())).collect()
    };
    let capacities: Vec<(String, u32)> = n.capacities.iter().map(|(d, c)| (p.device_selector(*d), *c)).collect();
    if json {
        let policies: serde_json::Map<String, serde_json::Value> = Kind::ALL
            .iter()
            .map(|k| (k.label().to_owned(), serde_json::to_value(n.policies.strategy(*k)).unwrap_or_default()))
            .collect();
        let entries = |v: Vec<(String, String)>| -> Vec<serde_json::Value> {
            v.into_iter().map(|(id, note)| serde_json::json!({ "identifier": id, "note": note })).collect()
        };
        println!(
            "{}",
            serde_json::json!({
                "policies": policies,
                "pageSuffix": n.policies.page_suffix,
                "capacities": capacities.iter().map(|(t, c)| serde_json::json!({ "device": t, "capacity": c })).collect::<Vec<_>>(),
                "reserved": entries(list(&n.reserved)),
                "retired": entries(list(&n.retired)),
            })
        );
        return Ok(ExitCode::SUCCESS);
    }
    for k in Kind::ALL {
        println!("{}: {:?}", k.label(), n.policies.strategy(k));
    }
    println!("inserted pages: {:?}", n.policies.page_suffix);
    for (t, c) in capacities {
        println!("capacity {t}: {c}");
    }
    for (what, m) in [("reserved", &n.reserved), ("retired", &n.retired)] {
        for (id, note) in list(m) {
            if note.is_empty() { println!("{what} {id}") } else { println!("{what} {id} ({note})") }
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Trusted automation (D42): a dry run without `--apply`; with it, within the project's
/// automation scope, recorded and saved.
fn automate(dir: &str, op: &str, v: serde_json::Value, a: &Args, args: &[String]) -> Result<ExitCode, String> {
    if a.apply {
        before_save(dir, a.accept_conversion)?;
    }
    let was = ecad_project::format_of(Path::new(dir)).ok();
    let done = ecad_editor::change::automate(Path::new(dir), op, &v, a.apply, ecad_editor::change::Actor::cli(args))?;
    print_format_upgrade(dir, was);
    if a.json {
        println!(
            "{}",
            serde_json::json!({ "applied": done.record.is_some(), "result": done.result, "impact": done.impact })
        );
    } else {
        if let Some(notes) = done.result.get("notes").and_then(|n| n.as_array()) {
            for n in notes.iter().filter_map(|n| n.as_str()) {
                println!("{n}");
            }
        }
        if let Some(updated) = done.result.get("updated") {
            println!(
                "updated {updated} PLC channels, {} already matched, {} tags not inputs or outputs",
                done.result["unchanged"], done.result["other"]
            );
        }
        if let Some(m) = done.result.get("message").and_then(|m| m.as_str()) {
            println!("{m}");
        }
        for verb in ["reserve", "unreserve", "retire", "reclaim"] {
            if let Some(list) = done.result.get(verb).and_then(|l| l.as_array()) {
                let names: Vec<&str> = list.iter().filter_map(|v| v.as_str()).collect();
                let done = if verb == "reclaim" { "reclaimed".to_owned() } else { format!("{verb}d") };
                println!("{done} {}", names.join(", "));
            }
        }
        for item in &done.impact.relabelled {
            println!("relabels {} → {}", item.before, item.after);
        }
        println!("{}", done.impact.summary());
        match &done.record {
            Some(r) => println!("applied; change record {}", r.id),
            None => eprintln!("dry run: nothing changed (add --apply, within the project's automation scope)"),
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn print_format_upgrade(dir: &str, previous: Option<u32>) {
    if let (Some(previous), Ok(current)) = (previous, ecad_project::format_of(Path::new(dir)))
        && let Some(note) = ecad_project::format_upgrade_note(previous, current)
    {
        eprintln!("{dir}: {note}");
    }
}

/// `name=value` arguments for an operation, typed by its registry entry.
fn op_args(op: &str, kv: &[&str]) -> Result<serde_json::Value, String> {
    let def = ecad_editor::registry::find(op)
        .ok_or_else(|| format!("unknown operation `{op}` (`ecad operations` lists them)"))?;
    let mut map = serde_json::Map::new();
    for item in kv {
        let (k, v) = item.split_once('=').ok_or_else(|| format!("`{item}`: write name=value"))?;
        let arg = def.args.iter().find(|x| x.name == k).ok_or_else(|| format!("`{op}` has no argument `{k}`"))?;
        let value = match arg.kind {
            ecad_editor::registry::Kind::Number => {
                serde_json::json!(v.parse::<f64>().map_err(|_| format!("`{k}` must be a number"))?)
            }
            ecad_editor::registry::Kind::Structured(_) => {
                let text = match v.strip_prefix('@') {
                    Some(file) => std::fs::read_to_string(file).map_err(|e| format!("`{k}`: {file}: {e}"))?,
                    None => v.to_owned(),
                };
                serde_json::from_str(&text).map_err(|e| format!("`{k}` must be a JSON record: {e}"))?
            }
            _ => serde_json::json!(v),
        };
        map.insert(k.to_owned(), value);
    }
    Ok(serde_json::Value::Object(map))
}

/// `ecad structure`: the trees, the convention and every device's designation (read-only).
fn structure(dir: &str, json: bool) -> Result<ExitCode, String> {
    let p = ecad_project::load(Path::new(dir)).map_err(|e| e.to_string())?;
    let mut tree = ecad_editor::registry::query(&p, "list_structure", &serde_json::json!({}))?;
    let mut devices: Vec<(String, String)> =
        p.devices.values().map(|d| (d.tag.clone(), p.full_designation(d.id))).collect();
    devices.sort();
    if json {
        tree["designations"] = serde_json::json!(
            devices.iter().map(|(t, d)| serde_json::json!({ "tag": t, "designation": d })).collect::<Vec<_>>()
        );
        println!("{tree}");
        return Ok(ExitCode::SUCCESS);
    }
    for (heading, key) in [("sections", "sections"), ("locations", "locations")] {
        println!("{heading}:");
        for row in tree[key].as_array().into_iter().flatten() {
            let depth = row["depth"].as_u64().unwrap_or(0) as usize;
            let mut line = format!("  {}{}", "  ".repeat(depth), row["designation"].as_str().unwrap_or_default());
            if row["safety_related"].as_bool() == Some(true) {
                line.push_str(" [safety-related]");
            }
            if let Some(d) = row["description"].as_str().filter(|d| !d.is_empty()) {
                line.push_str(&format!("  {d}"));
            }
            println!("{line}");
        }
    }
    println!("devices:");
    for (tag, designation) in devices {
        println!("  {tag}  {designation}");
    }
    Ok(ExitCode::SUCCESS)
}

fn operations(json: bool) -> Result<ExitCode, String> {
    let defs: Vec<&ecad_editor::registry::Def> = ecad_editor::registry::defs().collect();
    if json {
        let list: Vec<serde_json::Value> = defs
            .iter()
            .map(|d| serde_json::json!({ "name": d.name, "title": d.title, "class": d.class, "mcp": d.mcp, "schema": ecad_editor::registry::schema(d) }))
            .collect();
        println!("{}", serde_json::json!({ "registry": list }));
    } else {
        for d in defs {
            let args: Vec<String> =
                d.args.iter().map(|x| if x.required { x.name.to_owned() } else { format!("[{}]", x.name) }).collect();
            println!("{:<22} {:<9} {}", d.name, format!("{:?}", d.class).to_lowercase(), args.join(" "));
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn release(dir: &Path, json: bool) -> Result<ExitCode, String> {
    let project = load(dir)?;
    let r = ecad_editor::documents::release(&project, Some(dir));
    let revision = ecad_project::state::committed(dir).map_err(|e| e.to_string())?;
    if json {
        println!(
            "{}",
            serde_json::json!({ "revision": revision.to_string(), "releasable": r.releasable(), "blocking": r.blocking, "note": ecad_rules::release::NOTE })
        );
    } else {
        println!("release check at {revision}: {}", r.summary());
    }
    Ok(if r.releasable() { ExitCode::SUCCESS } else { ExitCode::from(1) })
}

fn load(dir: &Path) -> Result<Project, String> {
    ecad_project::load(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

/// The arguments, split into positionals and `--flags` (with the value of `--only`).
struct Args {
    positional: Vec<String>,
    json: bool,
    strict: bool,
    only: Option<String>,
    units: Option<String>,
    scale: Option<String>,
    model: Option<String>,
    endpoint: Option<String>,
    exclude: Option<String>,
    accept_conversion: bool,
    apply: bool,
    note: Option<String>,
    expect: Option<String>,
    title: Option<String>,
    rationale: Option<String>,
    release: bool,
}

fn assist_options(a: &Args) -> assist::Options<'_> {
    assist::Options {
        json: a.json,
        model: a.model.as_deref(),
        endpoint: a.endpoint.as_deref(),
        exclude: a.exclude.as_deref(),
    }
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut out = Args {
        positional: Vec::new(),
        json: false,
        strict: false,
        only: None,
        units: None,
        scale: None,
        model: None,
        endpoint: None,
        exclude: None,
        accept_conversion: false,
        apply: false,
        note: None,
        expect: None,
        title: None,
        rationale: None,
        release: false,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => out.json = true,
            "--strict" => out.strict = true,
            "--accept-conversion" => out.accept_conversion = true,
            "--apply" => out.apply = true,
            "--note" => out.note = Some(it.next().ok_or("--note needs a text")?.clone()),
            "--expect" => {
                out.expect = Some(it.next().ok_or("--expect needs a revision (`ecad revision <dir>`)")?.clone())
            }
            "--title" => out.title = Some(it.next().ok_or("--title needs a text")?.clone()),
            "--rationale" => out.rationale = Some(it.next().ok_or("--rationale needs a text")?.clone()),
            "--release" => out.release = true,
            "--only" => out.only = Some(it.next().ok_or("--only needs a list, e.g. --only pdf,reports")?.clone()),
            "--scale" => out.scale = Some(it.next().ok_or("--scale needs a factor")?.clone()),
            "--model" => out.model = Some(it.next().ok_or("--model needs a model name")?.clone()),
            "--endpoint" => {
                out.endpoint =
                    Some(it.next().ok_or("--endpoint needs an address, e.g. http://127.0.0.1:11434")?.clone())
            }
            "--exclude" => {
                out.exclude =
                    Some(it.next().ok_or("--exclude needs a list: customer,plant,notes,people or none")?.clone())
            }
            "--units" => out.units = Some(it.next().ok_or("--units needs a unit: mm, cm, m, inch or feet")?.clone()),
            flag if flag.starts_with("--") => return Err(format!("unknown option `{flag}`")),
            _ => out.positional.push(a.clone()),
        }
    }
    Ok(out)
}

/// The formats and whether to write reports, from `--only` (everything without it).
fn selection(only: Option<&str>) -> Result<(Formats, bool), String> {
    let Some(list) = only else { return Ok((Formats::ALL, true)) };
    let mut formats = Formats::NONE;
    let mut reports = false;
    for part in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        match part {
            "pdf" => formats.pdf = true,
            "dxf" => formats.dxf = true,
            "dwg" => formats.dwg = true,
            "png" => formats.png = true,
            "svg" => formats.svg = true,
            "reports" => reports = true,
            other => return Err(format!("unknown format `{other}` in --only (use {})", PARTS.join(", "))),
        }
    }
    if formats == Formats::NONE && !reports {
        return Err("--only names nothing to export".into());
    }
    Ok((formats, reports))
}

fn export(project: &Project, out: &Path, formats: Formats, reports: bool) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let write = |name: &str, bytes: &[u8]| {
        let path = out.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("wrote {}", path.display());
        Ok::<(), String>(())
    };
    for (name, bytes) in ecad_view::drawing_files(project, formats).map_err(|e| e.to_string())? {
        write(&name, &bytes)?;
    }
    if reports {
        for (name, csv) in ecad_reports::all_csv(project).map_err(|e| e.to_string())? {
            write(name, csv.as_bytes())?;
        }
        let tia = ecad_exchange::tia::export_to(project, out).map_err(|e| e.to_string())?;
        if let Some(file) = &tia.file {
            println!("wrote {}", file.display());
        }
        for s in &tia.skipped {
            println!("not in the TIA tag table: {} ({})", s.channel, s.reason);
        }
        if tia.removed {
            println!("removed the older {}: the project has no PLC channels", ecad_exchange::tia::FILE_NAME);
        }
    }
    Ok(())
}

fn check(project: &Project, json: bool, strict: bool) -> Result<ExitCode, String> {
    let checks = ecad_rules::check(project);
    let errors = checks.iter().filter(|c| c.severity == ecad_rules::Severity::Error).count();
    let warnings = checks.len() - errors;
    if json {
        let value = serde_json::json!({
            "project": project.name,
            "pages": project.pages.len(),
            "devices": project.devices.len(),
            "symbols": project.functions.len(),
            "wires": project.connections.len(),
            "errors": errors,
            "warnings": warnings,
            "checks": checks,
        });
        println!("{}", serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?);
    } else {
        println!(
            "{}: {} pages, {} devices, {} symbols placed, {} wires",
            project.name,
            project.pages.len(),
            project.devices.len(),
            project.functions.len(),
            project.connections.len()
        );
        print!("{}", ecad_rules::summary(&checks));
        println!("{errors} errors, {warnings} warnings");
    }
    let failed = errors > 0 || (strict && warnings > 0);
    Ok(if failed { ExitCode::from(1) } else { ExitCode::SUCCESS })
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    if args.iter().any(|a| a == "--help" || a == "-h") || args.first().is_some_and(|a| a == "help") {
        println!("{USAGE}\n\n{}\n\n{}", library::USAGE, lifecycle::USAGE);
        return Ok(ExitCode::SUCCESS);
    }
    if args.first().is_some_and(|a| a == "library") {
        return library::run(&args[1..], args);
    }
    if args.first().is_some_and(|a| lifecycle::handles(a)) {
        return lifecycle::run(args, args);
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("ecad {}", env!("CARGO_PKG_VERSION"));
        return Ok(ExitCode::SUCCESS);
    }
    let a = parse(args)?;
    let flags = |allowed: &[&str]| -> Result<(), String> {
        for (set, name) in [
            (a.json, "--json"),
            (a.strict, "--strict"),
            (a.only.is_some(), "--only"),
            (a.units.is_some(), "--units"),
            (a.scale.is_some(), "--scale"),
            (a.model.is_some(), "--model"),
            (a.endpoint.is_some(), "--endpoint"),
            (a.exclude.is_some(), "--exclude"),
            (a.apply, "--apply"),
            (a.note.is_some(), "--note"),
        ] {
            if set && !allowed.contains(&name) {
                return Err(format!("{name} doesn't apply to `{}`", a.positional.first().map_or("", String::as_str)));
            }
        }
        Ok(())
    };
    let p: Vec<&str> = a.positional.iter().map(String::as_str).collect();
    match p.as_slice() {
        ["template", "list"] => {
            flags(&[])?;
            for name in ecad_model::templates::standard::NAMES {
                let t = ecad_model::templates::standard::get(name, 1).map_err(|e| e.to_string())?;
                println!("{}@{}  {}", t.name, t.revision, t.title);
            }
            Ok(ExitCode::SUCCESS)
        }
        ["template", "show", name, revision] | ["template", "show", name, revision, _] => {
            flags(&[])?;
            let revision = revision.parse::<u32>().map_err(|e| e.to_string())?;
            let t = if let Some(root) = p.get(4) {
                ecad_project::circuit_library::load(Path::new(root), name, revision)?
            } else {
                ecad_model::templates::standard::get(name, revision).map_err(|e| e.to_string())?
            };
            println!("{}", serde_json::to_string_pretty(&t).map_err(|e| e.to_string())?);
            Ok(ExitCode::SUCCESS)
        }
        ["template", "publish", root, file] => {
            flags(&[])?;
            let t = ecad_project::circuit_library::read(Path::new(file))?;
            println!("{}", ecad_project::circuit_library::publish(Path::new(root), &t)?.display());
            Ok(ExitCode::SUCCESS)
        }
        ["module", "list", root] => {
            flags(&["--json"])?;
            let (entries, rejected) = ecad_project::module_library::list(Path::new(root))?;
            if a.json {
                println!("{}", serde_json::json!({"modules": entries, "rejected": rejected}));
            } else {
                for e in &entries {
                    println!("{}@{}  {}  ({} templates, {})", e.name, e.revision, e.title, e.templates.len(), e.digest);
                }
                for r in &rejected {
                    println!("rejected: {r}");
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        ["module", "show", name, revision, root] => {
            flags(&[])?;
            let revision = revision.parse::<u32>().map_err(|e| e.to_string())?;
            let m = ecad_project::module_library::load(Path::new(root), name, revision)?;
            println!("{}", serde_json::to_string_pretty(&m).map_err(|e| e.to_string())?);
            Ok(ExitCode::SUCCESS)
        }
        ["module", "publish", root, file] | ["module", "publish", root, file, _] => {
            flags(&[])?;
            let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
            let resolved = match (serde_json::from_str::<ecad_model::modules::Resolved>(&text), p.get(4)) {
                (Ok(resolved), _) => resolved,
                (Err(_), Some(circuits)) => {
                    let definition: ecad_model::modules::Definition =
                        serde_json::from_str(&text).map_err(|e| format!("{file}: {e}"))?;
                    ecad_project::module_library::assemble(definition, Path::new(circuits))?
                }
                (Err(e), None) => {
                    return Err(format!(
                        "{file}: not a complete module ({e}); give a circuit library to resolve a bare definition"
                    ));
                }
            };
            println!("{}", ecad_project::module_library::publish(Path::new(root), &resolved)?.display());
            Ok(ExitCode::SUCCESS)
        }
        ["check", dir] => {
            flags(&["--json", "--strict", "--release"])?;
            if a.release {
                return release(Path::new(dir), a.json);
            }
            check(&load(Path::new(dir))?, a.json, a.strict)
        }
        ["export", dir, out] => {
            flags(&["--only", "--release"])?;
            let (formats, reports) = selection(a.only.as_deref())?;
            let project = load(Path::new(dir))?;
            if a.release {
                let r = ecad_editor::documents::release(&project, Some(Path::new(dir)));
                if !r.releasable() {
                    return Err(format!("not exported for release: {}", r.summary()));
                }
                eprintln!(
                    "release export at {}: {}",
                    ecad_project::state::committed(Path::new(dir)).map_err(|e| e.to_string())?,
                    ecad_rules::release::NOTE
                );
            } else {
                eprintln!("draft export (unreleased); `--release` validates for release");
            }
            export(&project, Path::new(out), formats, reports)?;
            Ok(ExitCode::SUCCESS)
        }
        ["report", dir, name] => {
            flags(&[])?;
            let project = load(Path::new(dir))?;
            let csv = ecad_reports::csv(&project, name)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("unknown report `{name}` (use {})", ecad_reports::REPORTS.join(", ")))?;
            print!("{csv}");
            Ok(ExitCode::SUCCESS)
        }
        ["import-tia", dir, file] => {
            flags(&["--apply", "--json"])?;
            automate(dir, "import_tia", serde_json::json!({ "file": file }), &a, args)
        }
        ["import-dxf", dir, page, file] => {
            flags(&["--units", "--apply", "--json"])?;
            let mut v = serde_json::json!({ "page": page, "file": file });
            if let Some(u) = &a.units {
                v["units"] = serde_json::json!(u);
            }
            automate(dir, "import_dxf", v, &a, args)
        }
        ["import-geometry", file] => {
            flags(&["--scale", "--json"])?;
            let scale = match &a.scale {
                None => None,
                Some(v) => Some(
                    v.replace(',', ".")
                        .parse::<f64>()
                        .ok()
                        .filter(|x| x.is_finite() && *x > 0.0)
                        .ok_or_else(|| format!("--scale `{v}`: a positive factor"))?,
                ),
            };
            let bytes = ecad_editor::registry::geometry_read_file(file)?;
            let name =
                Path::new(file).file_name().map_or_else(|| file.to_string(), |n| n.to_string_lossy().into_owned());
            let imported = ecad_editor::geometry_import::import(&bytes, &name, scale)?;
            if a.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &serde_json::json!({ "report": imported.report, "shapes": imported.items.len() })
                    )
                    .map_err(|e| e.to_string())?
                );
            } else {
                let r = &imported.report;
                println!("{}", r.summary());
                println!("sha256 {}", r.sha256);
                if let Some((lo, hi)) = r.bounds {
                    println!("bounds ({}; {}) - ({}; {}) mm", lo.x, lo.y, hi.x, hi.y);
                }
                for (title, items) in [("lossy", &r.lossy), ("disabled", &r.disabled), ("warning", &r.warnings)] {
                    for i in items {
                        println!("{title}: {i}");
                    }
                }
                for (kind, n) in &r.unsupported {
                    println!("left out: {kind} x{n}");
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        ["remove-underlay", dir, page] => {
            flags(&["--apply", "--json"])?;
            automate(dir, "remove_underlay", serde_json::json!({ "page": page }), &a, args)
        }
        ["new-sample", dir, rest @ ..] if rest.len() <= 1 => {
            flags(&[])?;
            use ecad_model::sample;
            let project = match rest.first().copied() {
                None | Some("start") => sample::start_circuit(),
                Some("contacts") => sample::with_contacts(),
                Some("potentials") => sample::with_potentials(),
                Some("terminals") => sample::with_terminals(),
                Some("plc") => sample::with_plc(),
                Some("power") => sample::with_power(),
                Some("library") => sample::library_overview(),
                Some("reference") => ecad_model::reference::reference_project(),
                Some("conveyor") => ecad_model::conveyor::conveyor(),
                Some("cad") => sample::with_cad(),
                Some(other) => {
                    return Err(format!(
                        "unknown sample `{other}` (use start, contacts, potentials, terminals, plc, power, library, reference, conveyor, cad)"
                    ));
                }
            }
            .map_err(|e| e.to_string())?;
            let path = Path::new(dir);
            std::fs::create_dir_all(path).map_err(|e| e.to_string())?;
            let _lock = ecad_project::store::Lock::take(path).map_err(|e| e.to_string())?;
            // Creation is not an edit operation. Never use it to replace an existing
            // project (including format 1), pending recovery, or any user's files.
            for entry in std::fs::read_dir(path).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                if entry.file_name() != ecad_project::store::LOCK {
                    return Err("new-sample requires a new or empty project folder".into());
                }
            }
            ecad_project::save_locked(&project, path, Default::default()).map_err(|e| e.to_string())?;
            println!("wrote project {dir}");
            Ok(ExitCode::SUCCESS)
        }
        ["numbering", dir] => {
            flags(&["--json"])?;
            let project = load(Path::new(dir))?;
            numbering(&project, a.json)
        }
        [cmd @ ("reserve" | "unreserve" | "retire" | "reclaim"), dir, specs @ ..] if !specs.is_empty() => {
            flags(if matches!(*cmd, "reserve" | "retire") {
                &["--note", "--apply", "--json"]
            } else {
                &["--apply", "--json"]
            })?;
            let mut v = serde_json::json!({ "identifiers": specs.join(" ") });
            if let Some(n) = &a.note {
                v["note"] = serde_json::json!(n);
            }
            automate(dir, cmd, v, &a, args)
        }
        ["renumber", dir, what] => {
            flags(&["--json", "--apply"])?;
            if a.apply {
                return Err(format!(
                    "renumbering is a global operation, outside any automation scope: `ecad prepare {dir} renumber_{} …`, approve it in the app, then `ecad apply`",
                    what.split(':').next().unwrap_or(what)
                ));
            }
            let project = load(Path::new(dir))?;
            let scope = match *what {
                "wires" => ecad_model::renumber::Scope::Wires,
                "devices" => ecad_model::renumber::Scope::Devices,
                "pages" => ecad_model::renumber::Scope::Pages,
                other => match other.strip_prefix("terminals:") {
                    Some(tag) => {
                        ecad_model::renumber::Scope::Terminals(ecad_editor::script::find_device(&project, tag)?)
                    }
                    None => return Err(format!("renumber wires, devices, pages or terminals:<strip>, not `{other}`")),
                },
            };
            let r = project.preview_renumbering(scope).map_err(|e| e.to_string())?;
            if a.json {
                let changes: Vec<serde_json::Value> = r
                    .changes
                    .iter()
                    .map(|c| serde_json::json!({ "what": c.what, "from": c.from, "to": c.to }))
                    .collect();
                println!("{}", serde_json::json!({ "changes": changes, "applied": false }));
            } else {
                for c in &r.changes {
                    println!("{}: {} -> {}", c.what, c.from, c.to);
                }
                eprintln!("{} changes previewed; nothing changed", r.changes.len());
            }
            Ok(ExitCode::SUCCESS)
        }
        ["run", dir, op, kv @ ..] => {
            flags(&["--apply", "--json"])?;
            let v = op_args(op, kv)?;
            automate(dir, op, v, &a, args)
        }
        ["layout", dir] => {
            flags(&["--json"])?;
            layout_status(Path::new(dir), a.json)
        }
        ["docs", dir] => {
            flags(&["--json"])?;
            docs_status(Path::new(dir), a.json)
        }
        ["assist", "status"] => {
            flags(&["--json", "--endpoint"])?;
            assist::status(&assist_options(&a))
        }
        ["assist", which @ ("enable" | "disable"), dir] => {
            flags(&["--model", "--endpoint", "--exclude"])?;
            assist::set(dir, *which == "enable", &assist_options(&a))
        }
        ["assist", "ask", dir, question @ ..] if !question.is_empty() => {
            flags(&["--json", "--model", "--endpoint"])?;
            assist::ask(dir, &question.join(" "), &assist_options(&a))
        }
        ["operations"] => {
            flags(&["--json"])?;
            operations(a.json)
        }
        ["structure", dir] => {
            flags(&["--json"])?;
            structure(dir, a.json)
        }
        ["query", dir, name, kv @ ..] => {
            flags(&["--json"])?;
            let project = load(Path::new(dir))?;
            let result = ecad_editor::registry::query(&project, name, &op_args(name, kv)?)?;
            println!("{}", serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?);
            Ok(ExitCode::SUCCESS)
        }
        ["requirements", dir, kv @ ..] => {
            flags(&["--json"])?;
            let query = "list_requirements";
            let project = load(Path::new(dir))?;
            let result = ecad_editor::registry::query(&project, query, &op_args(query, kv)?)?;
            if a.json {
                println!("{result}");
            } else {
                println!("{result:#}");
            }
            Ok(ExitCode::SUCCESS)
        }
        ["prepare", dir, op, kv @ ..] => {
            flags(&["--title", "--rationale", "--json"])?;
            let v = op_args(op, kv)?;
            let d = Path::new(dir);
            let (project, _) = ecad_project::load_checked(d).map_err(|e| e.to_string())?;
            let base = ecad_editor::change::adopt(d, ecad_editor::change::Actor::cli(args))?;
            let call = ecad_editor::change::OpCall { op: (*op).to_owned(), args: v };
            let ctx = ecad_editor::library::Context::load(d, &project, &ecad_editor::change::Actor::cli(args));
            let cs = ecad_editor::change::prepare_with(
                &ctx,
                &project,
                base,
                ecad_editor::change::Actor::cli(args),
                a.title.as_deref().unwrap_or_default(),
                a.rationale.as_deref().unwrap_or_default(),
                vec![call],
            )?;
            let impact = ecad_editor::change::preview(&project, &cs, &ecad_project::state::Quiet)?;
            ecad_editor::change::save_proposal(d, &cs)?;
            if a.json {
                println!(
                    "{}",
                    serde_json::json!({ "proposal": cs.id, "hash": cs.hash(), "base": cs.base.to_string(), "impact": impact, "notes": cs.notes })
                );
            } else {
                println!("proposal {} ({})", cs.id, cs.title);
                println!("hash {}", cs.hash());
                println!("base {}", cs.base);
                println!("impact: {}", impact.summary());
                for note in &cs.notes {
                    println!("  {note}");
                }
                println!(
                    "next: review and approve it for the CLI in the app, then `ecad apply {dir} {} --expect {}`",
                    cs.id, cs.base
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        ["proposals", dir] => {
            flags(&["--json"])?;
            let list = ecad_editor::change::proposals(Path::new(dir))?;
            if a.json {
                let rows: Vec<serde_json::Value> = list
                    .iter()
                    .map(|l| serde_json::json!({ "id": l.change_set.id, "title": l.change_set.title, "actor": l.change_set.actor.label(), "status": l.status, "hash": l.hash, "base": l.change_set.base.to_string() }))
                    .collect();
                println!("{}", serde_json::json!({ "proposals": rows }));
            } else {
                for l in &list {
                    println!(
                        "{} {:?} {} ({})",
                        l.change_set.id,
                        l.status,
                        l.change_set.title,
                        l.change_set.actor.label()
                    );
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        ["preview", dir, id] => {
            flags(&["--json"])?;
            let d = Path::new(dir);
            let cs = ecad_editor::change::read_proposal(d, id)?;
            let project = load(d)?;
            let impact = ecad_editor::change::preview(&project, &cs, &ecad_project::state::Quiet)?;
            if a.json {
                println!(
                    "{}",
                    serde_json::json!({ "proposal": cs.id, "hash": cs.hash(), "base": cs.base.to_string(), "impact": impact, "notes": cs.notes })
                );
            } else {
                println!("{} ({}), by {}", cs.title, cs.id, cs.actor.label());
                for i in impact.devices.iter().chain(&impact.terminals).chain(&impact.wires).chain(&impact.requirements)
                {
                    println!("  {} {}: {} -> {}", i.change, i.id, i.before, i.after);
                }
                for note in &cs.notes {
                    println!("  {note}");
                }
                println!("impact: {}", impact.summary());
            }
            Ok(ExitCode::SUCCESS)
        }
        ["apply", dir, id] => {
            flags(&["--expect"])?;
            let expect: ecad_project::Revision = a
                .expect
                .as_deref()
                .ok_or("`ecad apply` needs --expect <revision> (`ecad revision <dir>` prints it)")?
                .parse()?;
            before_save(dir, a.accept_conversion)?;
            let previous = ecad_project::format_of(Path::new(dir)).ok();
            let record = ecad_editor::change::apply_approved(
                Path::new(dir),
                id,
                &expect,
                ecad_editor::change::Actor::cli(args),
            )?;
            print_format_upgrade(dir, previous);
            println!("applied {} ({}); change record {}", record.title, id, record.id);
            println!("revision {}", ecad_project::state::committed(Path::new(dir)).map_err(|e| e.to_string())?);
            Ok(ExitCode::SUCCESS)
        }
        ["revision", dir] => {
            flags(&[])?;
            println!("{}", ecad_project::state::committed(Path::new(dir)).map_err(|e| e.to_string())?);
            Ok(ExitCode::SUCCESS)
        }
        ["verify", dir] => {
            flags(&["--json"])?;
            let v =
                ecad_project::state::verify(Path::new(dir), &ecad_project::state::Quiet).map_err(|e| e.to_string())?;
            if a.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "committed": v.committed.as_ref().map(ToString::to_string),
                        "clean": v.clean(),
                        "modified": v.modified, "missing": v.missing, "added": v.added,
                        "unexpected": v.unexpected, "damaged": v.damaged_objects, "unsafe": v.unsafe_paths,
                    })
                );
            } else {
                println!("{}", v.summary());
            }
            Ok(if v.committed.is_some() && !v.clean() { ExitCode::from(1) } else { ExitCode::SUCCESS })
        }
        ["demo", out] => {
            flags(&[])?;
            let project = ecad_model::sample::start_circuit().map_err(|e| e.to_string())?;
            export(&project, &PathBuf::from(out), Formats::ALL, true)?;
            Ok(ExitCode::SUCCESS)
        }
        [] => Err(format!("no command\n\n{USAGE}")),
        [cmd, ..]
            if [
                "check",
                "export",
                "report",
                "import-tia",
                "import-dxf",
                "import-geometry",
                "remove-underlay",
                "new-sample",
                "demo",
                "numbering",
                "reserve",
                "unreserve",
                "retire",
                "reclaim",
                "renumber",
                "run",
                "structure",
                "operations",
                "assist",
                "prepare",
                "proposals",
                "preview",
                "apply",
                "revision",
                "verify",
            ]
            .contains(cmd) =>
        {
            Err(format!("wrong arguments for `{cmd}`\n\n{USAGE}"))
        }
        [cmd, ..] => Err(format!("unknown command `{cmd}`\n\n{USAGE}")),
    }
}

fn main() -> ExitCode {
    // A copy of this program started to read an outside drawing does that and nothing else.
    if let Some(code) = ecad_view::worker::serve_if_asked() {
        return ExitCode::from(u8::try_from(code).unwrap_or(2));
    }
    // And one started to read a workbook (M9).
    if let Some(code) = ecad_exchange::worker::serve_if_asked() {
        return ExitCode::from(u8::try_from(code).unwrap_or(2));
    }
    ecad_view::worker::use_own_worker();
    ecad_exchange::worker::use_own_worker();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The work runs on a thread with a stack of its own: an unoptimised build's deepest
    // model operations need more than Windows' 1 MB main-thread stack.
    let worker = std::thread::Builder::new().name("ecad".into()).stack_size(STACK).spawn(move || run(&args));
    let result = match worker {
        Ok(handle) => handle.join().unwrap_or_else(|_| Err("internal error: the command panicked".into())),
        Err(e) => Err(format!("can't start: {e}")),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("ecad: {e}");
            ExitCode::from(2)
        }
    }
}

/// The command thread's stack, bytes.
const STACK: usize = 32 * 1024 * 1024;

/// `ecad layout`: the layouts, the not-placed equipment, the findings and the cable lengths
/// (kept out of the dispatch so its frame stays small on Windows' 1 MB main stack).
#[inline(never)]
fn layout_status(d: &Path, json: bool) -> Result<ExitCode, String> {
    let project = load(d)?;
    let status = ecad_editor::registry::query(&project, "layout_status", &serde_json::json!({}))?;
    let lengths = ecad_editor::registry::query(&project, "cable_lengths", &serde_json::json!({}))?;
    let blocking = status["blocking"].as_u64().unwrap_or(0);
    if json {
        println!("{}", serde_json::json!({ "layouts": status, "cables": lengths["cables"] }));
    } else {
        for l in status["layouts"].as_array().into_iter().flatten() {
            println!(
                "{:<6} {:<8} {} x {} mm  {}",
                l["page"].as_str().unwrap_or(""),
                l["kind"].as_str().unwrap_or(""),
                l["width"],
                l["height"],
                l["location"].as_str().unwrap_or("(no location)")
            );
        }
        for n in status["not_placed"].as_array().into_iter().flatten() {
            println!(
                "not placed: {} → {}",
                n["device"].as_str().unwrap_or(""),
                n["layout"].as_str().unwrap_or("no layout")
            );
        }
        for f in status["findings"].as_array().into_iter().flatten() {
            let sev = if f["blocking"] == true { "error" } else { "warning" };
            println!(
                "{sev}: {}: {}: {}",
                f["page"].as_str().unwrap_or(""),
                f["rule"].as_str().unwrap_or(""),
                f["message"].as_str().unwrap_or("")
            );
        }
        for c in lengths["cables"].as_array().into_iter().flatten().filter(|c| c["state"] != "not routed") {
            let m = |v: &serde_json::Value| {
                v.as_f64().map(|v| format!("{:.2} m", v / 1000.0)).unwrap_or_else(|| "unknown".into())
            };
            println!(
                "cable {} {}: route {}, total {}, installed {}",
                c["cable"].as_str().unwrap_or(""),
                c["state"].as_str().unwrap_or(""),
                m(&c["route_mm"]),
                m(&c["total_mm"]),
                m(&c["installed_mm"])
            );
        }
    }
    Ok(if blocking == 0 { ExitCode::SUCCESS } else { ExitCode::from(1) })
}

/// `ecad docs`: the documentation set's state (out of the dispatch, as `ecad layout`).
#[inline(never)]
fn docs_status(d: &Path, json: bool) -> Result<ExitCode, String> {
    let project = load(d)?;
    let s = ecad_editor::documents::status(&project, Some(d), &ecad_project::state::Quiet)?;
    if json {
        println!("{}", serde_json::to_value(&s).map_err(|e| e.to_string())?);
    } else {
        for sheet in &s.sheets {
            println!("{:<8} {:<10} {}", sheet.page.as_deref().unwrap_or("-"), sheet.state, sheet.key);
        }
        for f in &s.findings {
            println!("{}: {}: {}", if f.blocking { "error" } else { "warning" }, f.rule, f.message);
        }
        for n in &s.notes {
            println!("note: {n}");
        }
        println!("{}", if s.consistent { "documentation consistent" } else { "documentation not consistent" });
    }
    Ok(if s.consistent { ExitCode::SUCCESS } else { ExitCode::from(1) })
}
