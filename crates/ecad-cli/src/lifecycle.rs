//! `ecad` commands for baselines, modification packages, change reports, archives and objects
//! (S1f). Everything a person must decide (approving, releasing, confirming installation,
//! cancelling and reopening a package) is in the app; the CLI reads every state and does what
//! trusted automation may (draft baselines, opening a package, archives, verification, a
//! reviewed cleanup).

use ecad_editor::change::Actor;
use ecad_editor::lifecycle::{self, BaselineOptions, Target};
use ecad_project::lifecycle as lc;
use ecad_project::state::Quiet;
use std::path::Path;
use std::process::ExitCode;

pub const USAGE: &str = "\
Baselines, modification packages and archives (S1):
  ecad states <project> [--json]              Baselines, packages, the open package, the latest
                                              as-built and releases awaiting installation
  ecad baseline list <project> [--json]
  ecad baseline create <project> [--name N] [--note T] [--index I] [--issue]
                                              A draft baseline of the committed project
  ecad baseline show <project> <baseline> [--json]
  ecad baseline verify <project> [<baseline>] [--json]
                                              Every object present and intact (exit 1 if not)
  ecad baseline issued <project> <baseline> [<dir>]
                                              List the documents issued with it and their
                                              SHA-256, or hand them out to <dir> byte for byte
                                              as issued (all checked first; never regenerated)
  ecad change-report <project> --since <baseline> [--to <baseline>] [--json|--csv]
                                              The change report against a baseline
  ecad package open <project> --title T [--reason R]
  ecad package status <project> [--json]
  ecad archive <project> <file>               One file with the project and every object it needs
  ecad restore <file> <new-folder>            Verified before it is put in place
  ecad objects verify <project> [--repair] [--json]
                                              Missing, damaged (--repair quarantines) and
                                              unreferenced objects
  ecad objects cleanup <project> [--grace-days N] [--apply]
                                              Unreferenced objects older than the grace period
                                              (7 days by default); listed, deleted only with --apply
Approving, releasing, confirming installation, cancelling and reopening a package are a
person's acts in the app.";

struct Opts {
    positional: Vec<String>,
    json: bool,
    csv: bool,
    issue: bool,
    repair: bool,
    apply: bool,
    name: Option<String>,
    note: Option<String>,
    index: Option<String>,
    since: Option<String>,
    to: Option<String>,
    title: Option<String>,
    reason: Option<String>,
    grace_days: u64,
}

fn parse(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        positional: Vec::new(),
        json: false,
        csv: false,
        issue: false,
        repair: false,
        apply: false,
        name: None,
        note: None,
        index: None,
        since: None,
        to: None,
        title: None,
        reason: None,
        grace_days: 7,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |flag: &str| it.next().cloned().ok_or_else(|| format!("{flag} needs a value"));
        match a.as_str() {
            "--json" => o.json = true,
            "--csv" => o.csv = true,
            "--issue" => o.issue = true,
            "--repair" => o.repair = true,
            "--apply" => o.apply = true,
            "--name" => o.name = Some(value("--name")?),
            "--note" => o.note = Some(value("--note")?),
            "--index" => o.index = Some(value("--index")?),
            "--since" => o.since = Some(value("--since")?),
            "--to" => o.to = Some(value("--to")?),
            "--title" => o.title = Some(value("--title")?),
            "--reason" => o.reason = Some(value("--reason")?),
            "--grace-days" => {
                o.grace_days = value("--grace-days")?.parse().map_err(|_| "--grace-days needs a whole number")?
            }
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            other => o.positional.push(other.to_owned()),
        }
    }
    Ok(o)
}

fn print_json(v: &impl serde::Serialize) -> Result<(), String> {
    println!("{}", serde_json::to_string_pretty(v).map_err(|e| e.to_string())?);
    Ok(())
}

/// Whether `ecad <first>` is one of these commands.
pub fn handles(first: &str) -> bool {
    matches!(first, "states" | "baseline" | "change-report" | "package" | "archive" | "restore" | "objects")
}

pub fn run(args: &[String], all: &[String]) -> Result<ExitCode, String> {
    let o = parse(args)?;
    let p: Vec<&str> = o.positional.iter().map(String::as_str).collect();
    let actor = Actor::cli(all);
    match p.as_slice() {
        ["states", dir] => states(Path::new(dir), o.json),
        ["baseline", "list", dir] => states(Path::new(dir), o.json),
        ["baseline", "create", dir] => {
            let opts = BaselineOptions {
                name: o.name.clone().unwrap_or_default(),
                note: o.note.clone().unwrap_or_default(),
                index: o.index.clone(),
                issue: o.issue,
            };
            let (b, r) = lifecycle::create_baseline(Path::new(dir), &actor, &opts)?;
            println!("created {} ({}), record {}", b.label(), b.kind.label(), r.hash);
            Ok(ExitCode::SUCCESS)
        }
        ["baseline", "show", dir, which] => {
            let project = ecad_project::load(Path::new(dir)).map_err(|e| e.to_string())?;
            let v = ecad_editor::registry::lifecycle::query(
                Path::new(dir),
                &project,
                "baseline_details",
                &serde_json::json!({ "baseline": which }),
            )?;
            if o.json {
                print_json(&v)?;
            } else {
                println!(
                    "{} {} ({})",
                    v["kind"].as_str().unwrap_or(""),
                    v["name"].as_str().unwrap_or(""),
                    v["id"].as_str().unwrap_or("")
                );
                println!("  created {} by {}", v["created"].as_str().unwrap_or(""), v["by"].as_str().unwrap_or(""));
                println!("  from {}", v["source"].as_str().unwrap_or(""));
                if let Some(f) = v["installed_from"].as_str() {
                    println!("  installed from {f}");
                }
                println!("  {} files, {} issued documents", v["files"], v["issued"].as_array().map_or(0, Vec::len));
                println!("  {}", v["integrity"].as_str().unwrap_or(""));
            }
            Ok(ExitCode::SUCCESS)
        }
        ["baseline", "verify", dir, rest @ ..] if rest.len() <= 1 => {
            let dir = Path::new(dir);
            let list = match rest.first() {
                Some(w) => vec![lc::find_baseline(dir, w).map_err(|e| e.to_string())?],
                None => lc::baselines(dir).map_err(|e| e.to_string())?,
            };
            let mut ok = true;
            let mut out = Vec::new();
            for (b, _) in &list {
                let i = lc::verify_baseline(dir, b, false).map_err(|e| e.to_string())?;
                ok &= i.complete();
                if !o.json {
                    println!("{}", i.summary());
                }
                out.push(i);
            }
            if o.json {
                print_json(&out)?;
            }
            Ok(if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE })
        }
        ["baseline", "issued", dir, which, rest @ ..] if rest.len() <= 1 => {
            // M14: retrieved exactly as issued, every document checked against its record
            // before anything is written; never regenerated.
            let dir = Path::new(dir);
            let (label, listed) = ecad_editor::documents::issued(dir, which)?;
            if listed.is_empty() {
                return Err(format!("{label} has no issued documents"));
            }
            match rest.first() {
                Some(out) => {
                    for f in ecad_editor::documents::retrieve_issued(dir, which, Path::new(out))? {
                        println!(
                            "wrote {} (as issued with {label}, sha256 {})",
                            Path::new(out).join(&f.name).display(),
                            f.sha256
                        );
                    }
                }
                None => {
                    println!("{label}");
                    for f in &listed {
                        println!("  {}  {:>9}  {}", f.sha256, f.size, f.name);
                    }
                }
            }
            Ok(ExitCode::SUCCESS)
        }
        ["change-report", dir] => {
            let since = o.since.as_deref().ok_or("--since <baseline> is needed")?;
            let to = match o.to.as_deref() {
                Some(b) => Target::Baseline(b),
                None => Target::Working,
            };
            let r = lifecycle::change_report_since(Path::new(dir), since, to, &Quiet)?;
            if o.json {
                print_json(&r)?;
            } else if o.csv {
                print!("{}", r.csv());
            } else {
                print!("{}", r.text());
            }
            Ok(ExitCode::SUCCESS)
        }
        ["package", "open", dir] => {
            let title = o.title.as_deref().ok_or("--title is needed")?;
            let p = lifecycle::open_package(Path::new(dir), &actor, title, o.reason.as_deref().unwrap_or_default())?;
            println!("opened {} from {}", p.label(), p.base);
            Ok(ExitCode::SUCCESS)
        }
        ["package", "status", dir] => states(Path::new(dir), o.json),
        ["package", act @ ("approve" | "release" | "install" | "cancel" | "reopen"), ..] => Err(format!(
            "`package {act}` is a person's act in the app (Engineering states panel): the CLI can't approve, release, confirm installation, cancel or reopen"
        )),
        ["archive", dir, file] => {
            let s = ecad_editor::archive::archive(Path::new(dir), Path::new(file))?;
            println!(
                "archived {} at {}: {} files, {} objects, {} baselines, {} bytes",
                dir, s.revision, s.files, s.objects, s.baselines, s.bytes
            );
            Ok(ExitCode::SUCCESS)
        }
        ["restore", file, dir] => {
            let s = ecad_editor::archive::restore(Path::new(file), Path::new(dir))?;
            println!(
                "restored {} at {}: {} files, {} objects and {} baselines verified",
                dir, s.revision, s.files, s.objects, s.baselines
            );
            Ok(ExitCode::SUCCESS)
        }
        ["objects", "verify", dir] => {
            let r = ecad_editor::archive::verify_objects(Path::new(dir), o.repair)?;
            if o.json {
                print_json(&r)?;
            } else {
                for (n, what) in &r.missing {
                    println!("missing  {n}  needed by {what}");
                }
                for (n, what) in &r.damaged {
                    let moved = if o.repair { " (moved to objects/damaged/)" } else { "" };
                    println!("damaged  {n}  needed by {what}{moved}");
                }
                for n in &r.unreferenced {
                    println!("unreferenced  {n}  (kept)");
                }
                println!("{}", r.summary());
            }
            Ok(if r.intact() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
        }
        ["objects", "cleanup", dir] => {
            let dir = Path::new(dir);
            let grace = std::time::Duration::from_secs(o.grace_days * 86_400);
            let plan = lc::plan_cleanup(dir, grace).map_err(|e| e.to_string())?;
            if !plan.problems.intact() {
                return Err(format!(
                    "not cleaned: referenced objects are missing or damaged ({})",
                    plan.problems.summary()
                ));
            }
            for n in &plan.removable {
                println!("unreferenced  {n}");
            }
            println!(
                "{} referenced objects kept; {} unreferenced older than {} days; {} more recent kept",
                plan.referenced,
                plan.removable.len(),
                o.grace_days,
                plan.recent.len()
            );
            if o.apply {
                let deleted = lc::cleanup(dir, &plan, grace).map_err(|e| e.to_string())?;
                println!("deleted {} unreferenced objects", deleted.len());
            } else if !plan.removable.is_empty() {
                println!("nothing deleted: repeat with --apply to delete the unreferenced objects listed");
            }
            Ok(ExitCode::SUCCESS)
        }
        _ => Err(format!("unknown command\n\n{USAGE}")),
    }
}

fn states(dir: &Path, json: bool) -> Result<ExitCode, String> {
    let s = lifecycle::status(dir)?;
    if json {
        print_json(&s)?;
        return Ok(ExitCode::SUCCESS);
    }
    println!("revision {}", s.revision);
    match &s.as_built {
        Some(b) => println!("as built: {} ({}); engineering changes need an open package", b.name, b.id),
        None => println!("no as-built baseline yet"),
    }
    match &s.open {
        Some(p) => println!(
            "open package: {} ({}), {}{}",
            p.title,
            p.id,
            p.status,
            if s.approval_valid { ", approval valid" } else { "" }
        ),
        None => println!("no package open"),
    }
    for b in &s.awaiting_installation {
        println!("awaiting installation: {} {} ({}#{})", b.kind, b.name, b.id, b.hash.get(..12).unwrap_or(""));
    }
    println!("baselines:");
    for b in &s.baselines {
        println!("  {:<16} {:<24} {} {} by {}", b.kind, b.name, b.id, b.created, b.by);
    }
    if !s.packages.is_empty() {
        println!("packages:");
        for p in &s.packages {
            println!("  {:<26} {} ({})", p.status, p.title, p.id);
        }
    }
    Ok(ExitCode::SUCCESS)
}
