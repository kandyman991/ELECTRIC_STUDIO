//! Importing outside geometry (C2.4 DXF, C2.5 SVG) through the contained worker.
//!
//! The file's bytes go to a copy of the program started as the geometry worker
//! ([`ecad_view::worker::GEOMETRY_ARG`]). It contains itself with [`ecad_isolation`] before it
//! reads a byte (resource limits, no file system, no network, a system-call allowlist on Linux;
//! an AppContainer and a job object on Windows), parses with CADCraft, and answers once. The
//! parent supervises it with the same bounded exchange as the workbook worker
//! ([`ecad_exchange::worker::exchange_as`]: one deadline, a reply cap, kill and reap) and checks
//! the reply again as untrusted data. Where containment isn't available the import is refused;
//! in production there is no in-process parse.
//!
//! An import changes nothing: it is a preview ([`ecad_view::import::Report`]) and shapes that a
//! person adapts in a symbol or component workspace before saving anything.

use ecad_view::import::{Imported, MAX_FILE, MAX_SHAPES};
use std::time::Duration;

/// The whole exchange with the worker.
pub const TIMEOUT: Duration = Duration::from_secs(60);
/// The reply's bytes.
pub const MAX_REPLY: u64 = 128 << 20;
/// The worker's memory and CPU time.
pub const LIMITS: ecad_isolation::Limits = ecad_isolation::Limits { memory: 1 << 30, cpu: Duration::from_secs(60) };

/// Import `bytes` (a DXF or SVG called `name`) at `scale`, in the contained worker.
pub fn import(bytes: &[u8], name: &str, scale: Option<f64>) -> Result<Imported, String> {
    import_with(bytes, name, scale, TIMEOUT, Vec::new())
}

/// [`import`] with an explicit deadline and extra worker arguments (tests).
pub fn import_with(
    bytes: &[u8],
    name: &str,
    scale: Option<f64>,
    deadline: Duration,
    args: Vec<String>,
) -> Result<Imported, String> {
    if bytes.len() > MAX_FILE {
        return Err(format!("{name}: over {} MB", MAX_FILE >> 20));
    }
    let request = ecad_view::worker::geometry_request(bytes, name, scale);
    let imported = match ecad_view::worker::program() {
        Some(_) if !ecad_isolation::supported() => {
            return Err("DXF and SVG import needs a contained worker, which this system doesn't support".into());
        }
        Some(program) => {
            let bounds = ecad_exchange::worker::Bounds {
                deadline,
                max_reply: MAX_REPLY,
                limits: LIMITS,
                args: [vec![LIMITS.arg()], args].concat(),
                ..ecad_exchange::worker::Bounds::default()
            };
            let x = ecad_exchange::worker::exchange_as(&program, ecad_view::worker::GEOMETRY_ARG, &request, &bounds)?;
            let reply = x.reply?;
            let parsed = parse_reply(&reply);
            match x.exit {
                Some(e) if e.success => parsed?,
                Some(e) => {
                    if let Err(why) = &parsed
                        && why.contains("can't be contained")
                    {
                        return Err(why.clone());
                    }
                    return Err(format!(
                        "the geometry import worker failed ({}); its reply is not used",
                        e.description
                    ));
                }
                None => return Err("the geometry import worker didn't exit; its reply is not used".into()),
            }
        }
        #[cfg(test)]
        None => ecad_view::import::import(bytes, name, scale)?,
        #[cfg(not(test))]
        None => return Err("no geometry import worker is set: import refused".into()),
    };
    check(&imported)?;
    Ok(imported)
}

fn parse_reply(reply: &[u8]) -> Result<Imported, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Reply {
        ok: Option<Imported>,
        error: Option<String>,
    }
    if reply.is_empty() {
        return Err("the geometry import worker gave no reply".into());
    }
    let r: Reply =
        serde_json::from_slice(reply).map_err(|e| format!("the geometry import worker's reply is invalid: {e}"))?;
    match (r.ok, r.error) {
        (Some(i), None) => Ok(i),
        (None, Some(e)) => Err(e.chars().take(2_000).collect()),
        _ => Err("the geometry import worker's reply is invalid".into()),
    }
}

/// The reply checked again as untrusted: bounded counts, valid shapes, bounded text.
fn check(i: &Imported) -> Result<(), String> {
    if i.items.len() > MAX_SHAPES {
        return Err("the import worker's reply is over the shape bound".into());
    }
    for item in &i.items {
        item.shape.validate().map_err(|e| format!("the import worker's reply holds an invalid shape: {e}"))?;
        if item.layer.len() > 256 {
            return Err("the import worker's reply holds an over-long layer name".into());
        }
    }
    let r = &i.report;
    let texts = r.lossy.iter().chain(&r.disabled).chain(&r.warnings);
    if texts.map(String::len).sum::<usize>() > 1 << 20 || r.layers.len() > 10_000 {
        return Err("the import worker's report is over its bounds".into());
    }
    if !(r.scale.is_finite() && r.scale > 0.0 && r.mm_per_unit.is_finite() && r.mm_per_unit > 0.0) {
        return Err("the import worker's report has an invalid scale".into());
    }
    Ok(())
}
