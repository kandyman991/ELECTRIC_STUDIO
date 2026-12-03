//! `ecad assist`: the read-only local assistant (AI1) from the command line. The same engine as
//! the app's panel: allowlisted read-only queries, the project's policy from the person's
//! settings (off by default), a local Ollama only. Nothing here writes to a project.

use ecad_assist::engine::{self, Event, Snapshot};
use ecad_assist::http::Cancel;
use ecad_assist::provider::Provider;
use ecad_assist::settings::{Excluded, ProjectPolicy, Settings, default_path, project_key, project_settings_path};
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

pub struct Options<'a> {
    pub json: bool,
    pub model: Option<&'a str>,
    pub endpoint: Option<&'a str>,
    pub exclude: Option<&'a str>,
}

fn settings() -> Result<(Settings, std::path::PathBuf), String> {
    let path = default_path().map_err(|e| e.to_string())?;
    Ok((Settings::load(&path).map_err(|e| e.to_string())?, path))
}

fn provider(s: &Settings, o: &Options) -> Result<ecad_assist::ollama::Ollama, String> {
    ecad_assist::ollama(o.endpoint.unwrap_or(&s.endpoint)).map_err(|e| e.to_string())
}

/// `ecad assist status`: the provider, its version and models with their tool support.
pub fn status(o: &Options) -> Result<ExitCode, String> {
    let (s, path) = settings()?;
    let p = provider(&s, o)?;
    let cancel = Cancel::new();
    let deadline = Instant::now() + Duration::from_secs(15);
    let st = p.status(deadline, &cancel).map_err(|e| e.to_string())?;
    let models = p.models(deadline, &cancel).map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    for m in &models {
        let caps = p.capabilities(&m.name, deadline, &cancel).map_err(|e| e.to_string())?;
        rows.push((m, caps));
    }
    if o.json {
        let v = serde_json::json!({
            "provider": st,
            "settings": path,
            "model": s.model,
            "models": rows.iter().map(|(m, c)| serde_json::json!({"model": m, "capabilities": c})).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?);
    } else {
        println!("{} {} at {}", st.provider, st.version, st.endpoint);
        println!("settings: {}", path.display());
        if rows.is_empty() {
            println!("no models installed (Electric Studio never downloads models)");
        }
        for (m, c) in rows {
            let chosen = if s.model.as_deref() == Some(m.name.as_str()) { " (chosen)" } else { "" };
            println!(
                "  {}{chosen}: {} {} tools={} context={}",
                m.name,
                m.parameters.as_deref().unwrap_or("?"),
                m.quantization.as_deref().unwrap_or(""),
                c.tools,
                c.context.map_or("?".into(), |n| n.to_string())
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// `ecad assist enable|disable <dir>`: a person's explicit choice for one project folder,
/// stored in their own settings (no project file changes). `--model` also chooses the model.
pub fn set(dir: &str, enabled: bool, o: &Options) -> Result<ExitCode, String> {
    let dir = Path::new(dir);
    ecad_project::load_read_only(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = project_settings_path(&default_path().map_err(|e| e.to_string())?, dir).map_err(|e| e.to_string())?;
    let mut s = Settings::load(&path).map_err(|e| e.to_string())?;
    let key = project_key(dir);
    let mut policy = s.policy(&key);
    policy.enabled = enabled;
    if let Some(list) = o.exclude {
        policy.exclude.clear();
        for item in list.split(',').map(str::trim).filter(|i| !i.is_empty() && *i != "none") {
            let e = Excluded::ALL
                .into_iter()
                .find(|e| e.label().starts_with(item) || format!("{e:?}").eq_ignore_ascii_case(item))
                .ok_or_else(|| format!("--exclude `{item}`: customer, plant, notes, people or none"))?;
            policy.exclude.insert(e);
        }
    }
    if let Some(m) = o.model {
        s.model = Some(m.to_owned());
    }
    if let Some(e) = o.endpoint {
        ecad_assist::Endpoint::parse(e).map_err(|e| e.to_string())?;
        s.endpoint = e.to_owned();
    }
    s.set_policy(&key, policy.clone());
    s.save(&path).map_err(|e| e.to_string())?;
    let excluded: Vec<&str> = policy.exclude.iter().map(|e| e.label()).collect();
    println!(
        "assistant {} for {key} (never sent: {}); settings {}",
        if enabled { "on" } else { "off" },
        if excluded.is_empty() { "nothing".into() } else { excluded.join(", ") },
        path.display()
    );
    Ok(ExitCode::SUCCESS)
}

/// `ecad assist ask <dir> <question>`: answer from the project's read-only queries.
pub fn ask(dir: &str, question: &str, o: &Options) -> Result<ExitCode, String> {
    let dir = Path::new(dir);
    let path = project_settings_path(&default_path().map_err(|e| e.to_string())?, dir).map_err(|e| e.to_string())?;
    let s = Settings::load(&path).map_err(|e| e.to_string())?;
    let key = project_key(dir);
    let policy: ProjectPolicy = s.policy(&key);
    if !policy.enabled {
        return Err(format!(
            "{}; run `ecad assist enable {}` to turn it on for this project",
            ecad_assist::AssistError::Disabled,
            dir.display()
        ));
    }
    let model = o
        .model
        .map(str::to_owned)
        .or(s.model.clone())
        .ok_or("no model chosen: pass --model or choose one with `ecad assist enable <dir> --model <name>`")?;
    let project = ecad_project::load_read_only(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let p = provider(&s, o)?;
    let snapshot = Snapshot::new(dir.to_owned(), project, 0, policy);
    let mut out = std::io::stdout();
    let json = o.json;
    let mut round = None;
    let r = engine::ask(&p, &model, &snapshot, &[], question, &engine::Limits::default(), &Cancel::new(), &mut |e| {
        if json {
            return;
        }
        match e {
            Event::Text { round: r, delta } => {
                if round != Some(r) {
                    round = Some(r);
                }
                let _ = write!(out, "{delta}");
                let _ = out.flush();
            }
            Event::Working { .. } => {
                let _ = writeln!(out);
            }
            Event::Query { name, arguments, ok, detail } => {
                let _ = writeln!(
                    std::io::stderr(),
                    "[{} {name} {arguments}: {detail}]",
                    if ok { "read" } else { "failed" }
                );
            }
            Event::Refused { name, reason } => {
                let _ = writeln!(std::io::stderr(), "[refused {name}: {reason}]");
            }
        }
    });
    let answer = r.map_err(|e| e.to_string())?;
    if json {
        println!("{}", serde_json::to_string_pretty(&answer).map_err(|e| e.to_string())?);
    } else {
        println!();
        let ungrounded: Vec<&str> = answer.references.iter().filter(|r| !r.grounded).map(|r| r.text.as_str()).collect();
        if !ungrounded.is_empty() {
            println!("not found in the project data it read: {}", ungrounded.join(", "));
        }
        println!(
            "({} on {}: {} queries, {} refused, {} ms)",
            answer.model,
            p.name(),
            answer.evidence.len(),
            answer.refusals.len(),
            answer.elapsed_ms
        );
    }
    Ok(ExitCode::SUCCESS)
}
