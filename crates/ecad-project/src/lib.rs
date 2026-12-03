//! A project on disk is a folder of pretty-printed JSON files, so it diffs cleanly in git and
//! scripts or agents can read it:
//!
//! ```text
//! my-panel/
//!   project.json          format version, name, pages (with sparse sort keys)
//!   devices.json          all devices, sorted by tag; their products by id, number beside
//!   products.json         the project's products (the parts catalogue), by id
//!   terminals.json        the devices' terminals (D2): id, device, group, point, designation
//!   nodes.json            junctions, potentials and interruptions (D1), with scoped names
//!   bridges.json          internal bridges between terminals of one device (R7)
//!   cables.json           cables, sorted by tag
//!   numbering.json        numbering policies, reserved and retired identifiers, capacities
//!   requirements.json     equipment requirements and their device links (format 5)
//!   circuit-templates.json  circuit instances and pinned definitions (format 6)
//!   cad.json              native CAD layers and block definitions (format 10, C0); page
//!                         annotations are in the page files and images in objects/
//!   modules.json          functional module instances with their pinned definitions and
//!                         template dependencies (format 9, M16)
//!   documentation.json    the documentation set (format 7, M14): settings, languages,
//!                         generated pages' last content, deletion overrides, translations
//!   cable-routes.json     cable routes on machine layouts and entered cable lengths
//!                         (format 8, M15); format 8 also marks door and machine layouts,
//!                         layout locations, margins, turned items, mechanical and location
//!                         items in the page files and product cut-outs
//!   device-schematics.json last-generated representations of standalone devices (optional)
//!                         (S0); optional: a project saved before S0 has the defaults
//!   structure.json        sections, locations and the designation convention (M8); only
//!                         when there are some: devices refer to them in `devices.json`, boxes
//!                         in the page files
//!   symbols/<id>.json     one file per symbol used by the project
//!   wires.json            every wire (D1): id, its two ends (terminal or node), number, make
//!   pages/<page-id>.json  the drawings on that page, and the wire graphics drawn there
//!   underlays/<page-id>.json  a drawing shown behind that page, if any (compact)
//!   libraries.json        the components libraries used, in order of preference (M9); only
//!                         when there are some
//!   objects/<sha256>      immutable objects products depend on (M9): pinned library
//!                         revisions and assets, never deleted (see [`objects`])
//! ```
//!
//! Format 2 is written; format 1 is read and converted on load (docs/PLATFORM-ARCHITECTURE.md
//! section 9): `parts.json` becomes `products.json` with ids from [`ProductId::for_number`],
//! devices' parts are found by number, the dense page order becomes sparse keys, and each
//! drawing's designations become terminals with the ids M7 derived (`terminal/<drawing>/<point>`). The first
//! save of a format 1 project writes format 2, which older versions can't open:
//! [`format_of`] lets a program say so first.
//!
//! Loading replays everything through the model's commands, so a hand-edited file that breaks
//! a rule (duplicate tag, wire to a missing point) is rejected with the file named.
//!
//! Saving writes the whole folder as one step, one program at a time, and can refuse to save
//! over someone else's save ([`save_checked`]): see [`store`].

use ecad_model::{
    Cable, Command, Connection, Device, DeviceId, Function, LocationBox, ModelError, Naming, NodeEntry, NodeId,
    NodeKind, PAGE_STEP, Page, Part, PartRef, Point, ProductId, Project, ProjectInfo, Sheet, SymbolDef, SymbolId,
    TerminalEntry,
};

pub mod circuit_library;
pub mod library;
pub mod lifecycle;
pub mod module_library;
pub mod objects;
pub mod state;
pub mod store;
use serde::{Deserialize, Serialize};
pub use state::{Revision, Verification};
use std::path::{Path, PathBuf};

/// The newest supported format. Format 6 adds circuit template instances, format 7 the
/// documentation set (M14), format 8 cabinet, door and machine layouts (M15), format 9
/// functional module instances (M16), format 10 native CAD geometry (C0), and
/// format 13 an optional common size on a physical cable.
pub const FORMAT: u32 = 15;
pub const FORMAT_MOTOR_RATINGS: u32 = 15;
pub const FORMAT_MACHINE_BLOCK_SIZES: u32 = 14;
pub const FORMAT_CABLE_CORE_SIZE: u32 = 13;
pub const FORMAT_WORKSPACE_DETAILS: u32 = 12;
pub const FORMAT_PLANNED_PATHS: u32 = 11;
pub const FORMAT_CAD: u32 = 10;
pub const FORMAT_MODULES: u32 = 9;
pub const FORMAT_LAYOUTS: u32 = 8;
pub const FORMAT_DOCUMENTATION: u32 = 7;
const FORMAT_TEMPLATES: u32 = 6;
const FORMAT_REQUIREMENTS: u32 = 5;
const FORMAT_SCOPED_TAGS: u32 = 4;
const FORMAT_LIBRARY: u32 = 3;
/// The format written for a project without M9 data, never upgraded needlessly.
pub const FORMAT_BASE: u32 = 2;

/// Whether a project carries M9 component-library data that a format 2 reader would drop.
pub fn uses_m9(project: &Project) -> bool {
    let legacy = |p: &Part| {
        let plain = Part {
            id: p.id,
            number: p.number.clone(),
            manufacturer: p.manufacturer.clone(),
            description: p.description.clone(),
            code: p.code.clone(),
            contacts: p.contacts.clone(),
            width: p.width,
            height: p.height,
            depth: p.depth,
            ..Part::new("")
        };
        plain == *p
    };
    !project.objects.is_empty()
        || !project.libraries.is_empty()
        || !project.verification.is_default()
        || project.parts.values().any(|p| !legacy(p))
        || project.devices.values().any(|d| d.selection.is_some())
        || project.terminals.values().any(|t| t.unreconciled)
        || project.structure.locations.values().any(|l| !l.products.is_empty())
        || project.panel_items.values().any(|i| i.product.is_some())
}

/// Whether the project has native CAD data (C0) a format 9 reader would drop silently (page
/// files don't refuse unknown fields).
pub fn uses_cad(project: &Project) -> bool {
    !project.cad.is_empty() || !project.annotations.is_empty()
}

/// Whether the project uses M15 layout data a format 7 reader would drop.
pub fn uses_m15(project: &Project) -> bool {
    !project.cable_routes.is_empty()
        || project.panels.values().any(|p| p.is_extended())
        || project.panel_items.values().any(|i| i.is_extended())
        || project.parts.values().any(|p| p.cutout.is_some())
}

fn uses_workspace_details(project: &Project) -> bool {
    !project.layout_symbols.is_empty() || project.planned_paths.values().any(|p| !p.spec.is_empty())
}

/// The format a save writes: the lowest format that supports the content, never below
/// the folder's existing format.
pub fn written_format(project: &Project, dir: &Path) -> u32 {
    let minimum = if project.devices.values().any(|d| d.motor_nameplate.is_some()) {
        FORMAT_MOTOR_RATINGS
    } else if !project.machine_block_sizes.is_empty() {
        FORMAT_MACHINE_BLOCK_SIZES
    } else if project.cables.values().any(|c| !c.core_size.is_empty()) {
        FORMAT_CABLE_CORE_SIZE
    } else if uses_workspace_details(project) {
        FORMAT_WORKSPACE_DETAILS
    } else if !project.planned_paths.is_empty() {
        FORMAT_PLANNED_PATHS
    } else if uses_cad(project) {
        FORMAT_CAD
    } else if !project.module_instances.is_empty() {
        FORMAT_MODULES
    } else if uses_m15(project) {
        FORMAT_LAYOUTS
    } else if !project.documentation.is_empty() {
        FORMAT_DOCUMENTATION
    } else if !project.template_instances.is_empty() {
        FORMAT_TEMPLATES
    } else if !project.requirements.is_empty() {
        FORMAT_REQUIREMENTS
    } else if !project.tag_scope.is_project() || project.devices.values().any(|d| d.qualified_label) {
        FORMAT_SCOPED_TAGS
    } else if uses_m9(project) {
        FORMAT_LIBRARY
    } else {
        FORMAT_BASE
    };
    minimum.max(format_of(dir).unwrap_or(FORMAT_BASE))
}

/// Where the first format 3 save keeps the folder's previous files, recoverable.
pub const BACKUP: &str = ".ecad/backup-before-format-3";

#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("{path}: {source}")]
    Json { path: PathBuf, source: serde_json::Error },
    #[error("{path}: {source}")]
    Model { path: PathBuf, source: ModelError },
    #[error("{path}: project format {found} is newer than this program understands ({FORMAT})")]
    Format { path: PathBuf, found: u32 },
    #[error("symbol id `{0}` can't be used as a file name (letters, digits, `.`, `_`, `-` only)")]
    BadSymbolId(String),
    #[error("{0}: the project changed on disk since it was opened (saved by another program?); not saved")]
    Changed(PathBuf),
    #[error("{0}: another program is saving this project right now; try again")]
    Busy(PathBuf),
    #[error("{path}: over {limit} MB, too big to read")]
    TooBig { path: PathBuf, limit: usize },
    #[error("{path}: invalid format-2 record: {reason}")]
    Canonical { path: PathBuf, reason: String },
    #[error(
        "{dir}: changed outside Electric Studio ({summary}); reconcile first: restore the committed files or accept the changes"
    )]
    External { dir: PathBuf, summary: String },
    #[error("{0}: transaction outcome uncertain; reopen and recover the project before another operation")]
    CommitUncertain(PathBuf),
    #[error("cancelled")]
    Cancelled,
    #[error(
        "{dir}: the library changed since this was prepared (generation {expected}, now {found}); prepare it again"
    )]
    StaleLibrary { dir: PathBuf, expected: u64, found: u64 },
    #[error("{dir}: {reason}")]
    Library { dir: PathBuf, reason: String },
    #[error(
        "{0}: an as-built baseline exists, so engineering changes belong to a modification package: open one first (title and reason), then make the change"
    )]
    PackageRequired(PathBuf),
    #[error("{dir}: {reason}")]
    Lifecycle { dir: PathBuf, reason: String },
}

/// Largest underlay file read back: a little over what [`ecad_model::underlay::MAX_POINTS`]
/// points can take.
pub const MAX_UNDERLAY_FILE: usize = 96 << 20;

/// Read at most `limit` bytes of a file: one more and it is refused, before anything larger is
/// held in memory (the file's stated size isn't trusted; it can grow while being read).
pub fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(io(path))?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes).map_err(io(path))?;
    if bytes.len() > limit {
        return Err(ProjectError::TooBig { path: path.to_owned(), limit: limit >> 20 });
    }
    Ok(bytes)
}

pub type Result<T> = std::result::Result<T, ProjectError>;

#[derive(Serialize, Deserialize)]
struct ProjectFile {
    format: u32,
    name: String,
    #[serde(default, skip_serializing_if = "ecad_model::numbering::TagScope::is_project")]
    tag_scope: ecad_model::numbering::TagScope,
    /// Missing in projects saved before M2a; such projects get a sheet around their drawing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sheet: Option<Sheet>,
    /// Title-block fields; missing in projects saved before G1.
    #[serde(default, skip_serializing_if = "is_default")]
    info: ProjectInfo,
    /// Tag and wire number formats; missing in projects saved before G1b.
    #[serde(default, skip_serializing_if = "is_default_naming")]
    naming: Naming,
    #[serde(default, skip_serializing_if = "is_default_wire_lengths")]
    wire_lengths: ecad_model::WireLengthSettings,
    /// Devices marked safety-related (AI0, D19).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    safety_related: Vec<DeviceId>,
    /// Operation classes trusted automation may apply (AI0, D42).
    #[serde(default, skip_serializing_if = "ecad_model::policy::Automation::is_empty")]
    automation: ecad_model::policy::Automation,
    /// What a release needs verified besides safety data (M9, format 3).
    #[serde(default, skip_serializing_if = "ecad_model::product::VerificationPolicy::is_default")]
    verification: ecad_model::product::VerificationPolicy,
    pages: Vec<Page>,
}

fn is_default_wire_lengths(s: &ecad_model::WireLengthSettings) -> bool {
    *s == ecad_model::WireLengthSettings::default()
}

fn is_default_naming(n: &Naming) -> bool {
    *n == Naming::default()
}

fn is_default(info: &ProjectInfo) -> bool {
    *info == ProjectInfo::default()
}

/// How one wire is drawn on one page: the drawn points it joins and its bend.
#[derive(Serialize, Deserialize)]
struct WireGraphics {
    wire: ecad_model::ConnectionId,
    from: ecad_model::ConnectionRef,
    to: ecad_model::ConnectionRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bend: Option<f64>,
}

/// A wire as saved in `wires.json`. Both canonical endpoints must resolve before save or load.
#[derive(Serialize, Deserialize)]
struct WireFile {
    id: ecad_model::ConnectionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from: Option<ecad_model::Endpoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    to: Option<ecad_model::Endpoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wire_number: Option<String>,
    #[serde(default, flatten)]
    spec: ecad_model::WireSpec,
}

/// A device as saved: its products by id, with each product's number beside it for people
/// reading the file (format 1 had the number only).
#[derive(Serialize, Deserialize)]
struct DeviceFile {
    id: DeviceId,
    tag: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    qualified_label: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    parts: Vec<PartRefFile>,
    /// M8: missing before it, and for a device in no section or location.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    section: Option<ecad_model::SectionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    location: Option<ecad_model::LocationId>,
    /// M9 (format 3): its design definition and selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selection: Option<ecad_model::product::Selection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    motor_nameplate: Option<ecad_model::motor_ratings::MotorNameplate>,
}

/// `structure.json` (M8): written only when the project has sections, locations or a
/// convention of its own, so a project without structure saves exactly as before.
#[derive(Serialize, Deserialize, Default)]
struct StructureFile {
    #[serde(default, skip_serializing_if = "is_default_convention")]
    convention: ecad_model::structure::Convention,
    /// In tree order: parents before children.
    #[serde(default)]
    sections: Vec<ecad_model::structure::Section>,
    #[serde(default)]
    locations: Vec<ecad_model::structure::Location>,
    /// Ids of removed sections and locations, never given again.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    retired: std::collections::BTreeSet<uuid::Uuid>,
}

fn is_default_convention(c: &ecad_model::structure::Convention) -> bool {
    *c == ecad_model::structure::Convention::default()
}

#[derive(Serialize, Deserialize)]
struct PartRefFile {
    /// Missing in format 1, which names the product by number only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    product: Option<ProductId>,
    #[serde(default)]
    number: String,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    quantity: u32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    per_strip: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    only: Option<SymbolId>,
}

fn one() -> u32 {
    1
}

fn is_one(q: &u32) -> bool {
    *q == 1
}

impl DeviceFile {
    fn of(project: &Project, d: &Device) -> Self {
        let parts = d
            .parts
            .iter()
            .map(|r| PartRefFile {
                product: Some(r.product),
                number: project.parts.get(&r.product).map(|p| p.number.clone()).unwrap_or_default(),
                quantity: r.quantity,
                per_strip: r.per_strip,
                only: r.only.clone(),
            })
            .collect();
        DeviceFile {
            id: d.id,
            tag: d.tag.clone(),
            qualified_label: d.qualified_label,
            description: d.description.clone(),
            parts,
            section: d.section,
            location: d.location,
            selection: d.selection.clone(),
            motor_nameplate: d.motor_nameplate.clone(),
        }
    }

    /// The device; a format 1 reference by number is the product [`ProductId::for_number`] gives it.
    fn into_device(self) -> Device {
        let parts = self
            .parts
            .into_iter()
            .map(|r| PartRef {
                product: r.product.unwrap_or_else(|| ProductId::for_number(&r.number)),
                quantity: r.quantity,
                per_strip: r.per_strip,
                only: r.only,
            })
            .collect();
        Device {
            parts,
            qualified_label: self.qualified_label,
            section: self.section,
            location: self.location,
            selection: self.selection,
            motor_nameplate: self.motor_nameplate,
            ..Device::new(self.id, &self.tag, &self.description)
        }
    }
}

/// A format 1 catalogue entry: a part without an id (its number was unique).
#[derive(Deserialize)]
struct PartV1 {
    number: String,
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

#[derive(Serialize, Deserialize, Default)]
struct PageFile {
    functions: Vec<Function>,
    /// Format 1: the wires drawn on the page, with their electrical data.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    connections: Vec<Connection>,
    /// Format 2: how wires are drawn on the page; the wires themselves are in `wires.json`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    wires: Vec<WireGraphics>,
    /// Location boxes; missing in projects saved before G4b.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    boxes: Vec<LocationBox>,
    /// A layout page's mounting plate and what is on it; missing before M5a.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    panel: Option<ecad_model::Panel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    panel_items: Vec<ecad_model::PanelItem>,
    /// Topology for planning only, independent of the electrical cable schedule (format 11).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    planned_paths: Vec<ecad_model::PlannedCablePath>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    layout_symbols: std::collections::BTreeMap<ecad_model::PanelItemId, SymbolId>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    machine_block_sizes: std::collections::BTreeMap<ecad_model::PanelItemId, ecad_model::panel::MachineBlockSize>,
    /// Native CAD annotations (format 10, C0), in rendering order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    annotations: Vec<ecad_model::cad::Annotation>,
}

/// An underlay's file: compact, as it is geometry nobody reads by hand. Points are `[x, y]`,
/// fills six numbers per triangle.
#[derive(Serialize, Deserialize)]
struct UnderlayFile {
    source: String,
    at: [f64; 2],
    scale: f64,
    visible: bool,
    width: f64,
    height: f64,
    #[serde(default)]
    units: ecad_model::underlay::Units,
    #[serde(default)]
    units_from: ecad_model::underlay::UnitsFrom,
    lines: Vec<Vec<[f64; 2]>>,
    fills: Vec<[f64; 6]>,
}

impl UnderlayFile {
    fn of(u: &ecad_model::underlay::Underlay) -> UnderlayFile {
        let xy = |p: &Point| [p.x, p.y];
        UnderlayFile {
            source: u.source.clone(),
            at: xy(&u.at),
            scale: u.scale,
            visible: u.visible,
            width: u.shapes.width,
            height: u.shapes.height,
            units: u.units,
            units_from: u.units_from,
            lines: u.shapes.lines.iter().map(|l| l.iter().map(xy).collect()).collect(),
            fills: u.shapes.fills.iter().map(|[a, b, c]| [a.x, a.y, b.x, b.y, c.x, c.y]).collect(),
        }
    }

    fn into_underlay(self) -> ecad_model::underlay::Underlay {
        let pt = |[x, y]: [f64; 2]| Point::new(x, y);
        let shapes = ecad_model::underlay::UnderlayShapes {
            lines: self.lines.into_iter().map(|l| l.into_iter().map(pt).collect()).collect(),
            fills: self.fills.into_iter().map(|f| [pt([f[0], f[1]]), pt([f[2], f[3]]), pt([f[4], f[5]])]).collect(),
            width: self.width,
            height: self.height,
        };
        ecad_model::underlay::Underlay {
            source: self.source,
            shapes: std::sync::Arc::new(shapes),
            at: pt(self.at),
            scale: self.scale,
            visible: self.visible,
            units: self.units,
            units_from: self.units_from,
        }
    }
}

pub(crate) fn io(path: &Path) -> impl FnOnce(std::io::Error) -> ProjectError + '_ {
    move |source| ProjectError::Io { path: path.to_owned(), source }
}

fn model(path: &Path) -> impl FnOnce(ModelError) -> ProjectError + '_ {
    move |source| ProjectError::Model { path: path.to_owned(), source }
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T> {
    let text = std::fs::read_to_string(path).map_err(io(path))?;
    serde_json::from_str(&text).map_err(|source| ProjectError::Json { path: path.to_owned(), source })
}

fn render_json<T: Serialize>(path: &Path, value: &T) -> Result<Vec<u8>> {
    let mut text =
        serde_json::to_string_pretty(value).map_err(|source| ProjectError::Json { path: path.to_owned(), source })?;
    text.push('\n');
    Ok(text.into_bytes())
}

fn symbol_file_name(id: &str) -> Result<String> {
    let ok = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok { Ok(format!("{id}.json")) } else { Err(ProjectError::BadSymbolId(id.to_owned())) }
}

/// Every file of a project, as (path inside the folder, contents).
pub(crate) fn render(project: &Project, format: u32) -> Result<Vec<(String, Vec<u8>)>> {
    for d in project.devices.values() {
        if let Some(ratings) = &d.motor_nameplate {
            if format < FORMAT_MOTOR_RATINGS || ratings.is_empty() {
                return Err(ProjectError::Canonical {
                    path: PathBuf::from("devices.json"),
                    reason: "a motor nameplate must be nonempty and saved in format 15 or newer".into(),
                });
            }
            ratings.validate().map_err(model(Path::new("devices.json")))?;
        }
    }
    if format < FORMAT_MACHINE_BLOCK_SIZES && !project.machine_block_sizes.is_empty() {
        return Err(ProjectError::Canonical {
            path: PathBuf::from("pages"),
            reason: "machine layout block sizes require format 14".into(),
        });
    }
    for (&id, &size) in &project.machine_block_sizes {
        project.check_machine_block_size(id, size).map_err(model(Path::new("pages")))?;
    }
    if format < FORMAT_CABLE_CORE_SIZE && project.cables.values().any(|c| !c.core_size.is_empty()) {
        return Err(ProjectError::Canonical {
            path: PathBuf::from("cables.json"),
            reason: "a cable with a saved core size requires format 13".into(),
        });
    }
    if format < FORMAT_WORKSPACE_DETAILS && uses_workspace_details(project) {
        return Err(ProjectError::Canonical {
            path: PathBuf::from("pages"),
            reason: "machine workspace details require format 12".into(),
        });
    }
    for (id, symbol) in &project.layout_symbols {
        project.check_layout_symbol(*id, symbol).map_err(model(Path::new("pages")))?;
    }
    if format < FORMAT_PLANNED_PATHS && !project.planned_paths.is_empty() {
        return Err(ProjectError::Canonical {
            path: PathBuf::from("pages"),
            reason: "planned cable paths require format 11".into(),
        });
    }
    let mut files = Vec::new();
    if !project.device_schematics.is_empty() {
        let path = Path::new("device-schematics.json");
        ecad_model::generation::validate_device_schematics(&project.device_schematics)
            .map_err(|error| model(path)(error.into()))?;
        files.push(("device-schematics.json".into(), render_json(path, &project.device_schematics)?));
    }
    let path = Path::new("cad.json");
    if format >= FORMAT_CAD {
        project.validate_cad().map_err(|e| model(path)(e.into()))?;
        if !project.cad.is_empty() {
            files.push(("cad.json".into(), render_json(path, &CadFile::of(&project.cad))?));
        }
    } else if uses_cad(project) {
        return Err(ProjectError::Canonical {
            path: path.into(),
            reason: "native CAD geometry needs format 10".into(),
        });
    }
    let path = Path::new("modules.json");
    if format >= FORMAT_MODULES {
        ecad_model::modules::validate_instances(&project.module_instances).map_err(|e| model(path)(e.into()))?;
        ecad_model::modules::check_project(project).map_err(|e| model(path)(e.into()))?;
        files.push(("modules.json".into(), render_json(path, &ModulesFile::from(&project.module_instances))?));
    } else if !project.module_instances.is_empty() {
        return Err(ProjectError::Canonical { path: path.into(), reason: "functional modules need format 9".into() });
    }
    let path = Path::new("cable-routes.json");
    if format >= FORMAT_LAYOUTS {
        let routes: Vec<&ecad_model::CableRoute> = project.cable_routes.values().collect();
        files.push(("cable-routes.json".into(), render_json(path, &routes)?));
    } else if uses_m15(project) {
        return Err(ProjectError::Canonical { path: path.into(), reason: "M15 layouts need format 8".into() });
    }
    let path = Path::new("documentation.json");
    if format >= FORMAT_DOCUMENTATION {
        project.validate_documentation().map_err(model(path))?;
        files.push(("documentation.json".into(), render_json(path, &project.documentation)?));
    } else if !project.documentation.is_empty() {
        return Err(ProjectError::Canonical {
            path: path.into(),
            reason: "the documentation set needs format 7".into(),
        });
    }
    let path = Path::new("circuit-templates.json");
    if format >= FORMAT_TEMPLATES {
        ecad_model::templates::validate_instances(&project.template_instances).map_err(|e| model(path)(e.into()))?;
        files.push(("circuit-templates.json".into(), render_json(path, &project.template_instances)?));
    } else if !project.template_instances.is_empty() {
        return Err(ProjectError::Canonical { path: path.into(), reason: "circuit templates need format 6".into() });
    }
    let path = Path::new("requirements.json");
    if format >= FORMAT_REQUIREMENTS {
        project.requirements.validate(project).map_err(|e| model(path)(e.into()))?;
        files.push(("requirements.json".into(), render_json(path, &project.requirements)?));
    } else if !project.requirements.is_empty() {
        return Err(ProjectError::Canonical {
            path: path.into(),
            reason: "equipment requirements need format 5".into(),
        });
    }
    let pages: Vec<Page> = project.pages_in_order().into_iter().cloned().collect();
    let head = ProjectFile {
        format,
        name: project.name.clone(),
        tag_scope: project.tag_scope,
        sheet: Some(project.sheet),
        info: project.info.clone(),
        naming: project.naming.clone(),
        wire_lengths: project.wire_length_settings,
        safety_related: project.safety_related.iter().copied().collect(),
        automation: project.automation.clone(),
        verification: project.verification,
        pages,
    };
    files.push(("project.json".to_owned(), render_json(Path::new("project.json"), &head)?));

    let mut parts: Vec<&Part> = project.parts.values().collect();
    parts.sort_by(|a, b| a.key().cmp(&b.key()).then(a.id.cmp(&b.id)));
    files.push(("products.json".to_owned(), render_json(Path::new("products.json"), &parts)?));
    if !project.libraries.is_empty() {
        files.push(("libraries.json".to_owned(), render_json(Path::new("libraries.json"), &project.libraries)?));
    }

    let mut cables: Vec<&Cable> = project.cables.values().collect();
    cables.sort_by(|a, b| a.tag.cmp(&b.tag));
    files.push(("cables.json".to_owned(), render_json(Path::new("cables.json"), &cables)?));

    project.validate_bridges().map_err(model(Path::new("bridges.json")))?;
    let bridges: Vec<&ecad_model::connectivity::Bridge> = project.bridges.iter().collect();
    files.push(("bridges.json".to_owned(), render_json(Path::new("bridges.json"), &bridges)?));

    let mut nodes: Vec<&NodeEntry> = project.nodes.values().collect();
    nodes.sort_by(|a, b| (a.kind, &a.scope, &a.name, a.id).cmp(&(b.kind, &b.scope, &b.name, b.id)));
    files.push(("nodes.json".to_owned(), render_json(Path::new("nodes.json"), &nodes)?));

    let tag = |d| project.device(d).map(|d| d.tag.as_str()).unwrap_or("");
    let mut terminals: Vec<&TerminalEntry> = project.terminals.values().collect();
    terminals.sort_by(|a, b| {
        (tag(a.device), &a.designation, &a.point, a.id).cmp(&(tag(b.device), &b.designation, &b.point, b.id))
    });
    files.push(("terminals.json".to_owned(), render_json(Path::new("terminals.json"), &terminals)?));

    // What load would refuse is never written (F01, F02): every committed project reopens.
    project
        .check_designations()
        .map_err(|source| ProjectError::Model { path: PathBuf::from("devices.json"), source })?;
    if !project.structure.is_empty() {
        let file = StructureFile {
            convention: project.structure.convention.clone(),
            sections: project.sections_in_order().into_iter().map(|(_, s)| s.clone()).collect(),
            locations: project.locations_in_order().into_iter().map(|(_, l)| l.clone()).collect(),
            retired: project.structure.retired.clone(),
        };
        if file.sections.len() != project.structure.sections.len()
            || file.locations.len() != project.structure.locations.len()
        {
            return Err(ProjectError::Canonical {
                path: PathBuf::from("structure.json"),
                reason: "a section or location is not reachable from the top of its tree".into(),
            });
        }
        files.push(("structure.json".to_owned(), render_json(Path::new("structure.json"), &file)?));
    }

    let mut devices: Vec<DeviceFile> = project.devices.values().map(|d| DeviceFile::of(project, d)).collect();
    devices.sort_by(|a, b| a.tag.cmp(&b.tag).then(a.id.cmp(&b.id)));
    files.push(("devices.json".to_owned(), render_json(Path::new("devices.json"), &devices)?));

    for s in project.symbols.values() {
        let name = format!("symbols/{}", symbol_file_name(&s.id.0)?);
        let bytes = render_json(Path::new(&name), s)?;
        files.push((name, bytes));
    }
    // Every wire with its ends; drawn ones' ends from their drawings.
    let c = project.connectivity();
    let mut wires: Vec<WireFile> = project
        .connections
        .values()
        .map(|w| WireFile {
            id: w.id,
            from: c.endpoint(&w.from),
            to: c.endpoint(&w.to),
            wire_number: w.wire_number.clone(),
            spec: w.spec.clone(),
        })
        .chain(project.undrawn.values().map(|w| WireFile {
            id: w.id,
            from: Some(w.from),
            to: Some(w.to),
            wire_number: w.wire_number.clone(),
            spec: w.spec.clone(),
        }))
        .collect();
    if wires.iter().any(|w| w.from.is_none() || w.to.is_none()) {
        return Err(model(Path::new("wires.json"))(ModelError::BadWireEnds));
    }
    wires.sort_by_key(|w| w.id);
    files.push(("wires.json".to_owned(), render_json(Path::new("wires.json"), &wires)?));
    files.push(("numbering.json".to_owned(), render_json(Path::new("numbering.json"), &project.numbering)?));

    project.validate_planned_paths().map_err(model(Path::new("pages")))?;
    for page in project.pages.keys() {
        let file = PageFile {
            functions: project.functions_on(*page).cloned().collect(),
            connections: Vec::new(),
            wires: project
                .connections_on(*page)
                .map(|w| WireGraphics { wire: w.id, from: w.from.clone(), to: w.to.clone(), bend: w.bend })
                .collect(),
            boxes: project.boxes_on(*page).cloned().collect(),
            panel: project.panels.get(page).copied(),
            panel_items: project.panel_items_on(*page).into_iter().cloned().collect(),
            planned_paths: project.planned_paths_on(*page).cloned().collect(),
            layout_symbols: project
                .panel_items_on(*page)
                .into_iter()
                .filter_map(|item| project.layout_symbols.get(&item.id).map(|s| (item.id, s.clone())))
                .collect(),
            machine_block_sizes: project
                .panel_items_on(*page)
                .into_iter()
                .filter_map(|item| project.machine_block_sizes.get(&item.id).map(|&size| (item.id, size)))
                .collect(),
            annotations: project.annotations_on(*page).into_iter().cloned().collect(),
        };
        let name = format!("pages/{}.json", page.0);
        let bytes = render_json(Path::new(&name), &file)?;
        files.push((name, bytes));
    }
    for (page, u) in &project.underlays {
        let name = format!("underlays/{}.json", page.0);
        let mut bytes = serde_json::to_vec(&UnderlayFile::of(u))
            .map_err(|source| ProjectError::Json { path: PathBuf::from(&name), source })?;
        bytes.push(b'\n');
        files.push((name, bytes));
    }
    Ok(files)
}

/// Write the project into `dir` (created if needed). Files for removed pages or symbols are
/// deleted; nothing else in the folder is touched.
///
/// The save is all or nothing: if it stops part way (a full disk, a crash), the folder loads
/// as the project before the save, or once the save's journal is written, as the project after
/// it. See [`store`].
pub fn save(project: &Project, dir: &Path) -> Result<()> {
    save_checked(project, dir, None).map(|_| ())
}

/// Save, but only if the folder is still as it was when it had `expected` (a
/// [`fingerprint`]): another program's save in between is refused with
/// [`ProjectError::Changed`], and the folder is left alone. Returns the new fingerprint.
pub fn save_checked(project: &Project, dir: &Path, expected: Option<Fingerprint>) -> Result<Fingerprint> {
    save_with(project, dir, expected, state::Extras::default()).map(|(f, _)| f)
}

/// [`save_checked`], committing `extras` (workflow files: change records, consumed approvals)
/// in the same transaction, with the manifest (D43). Refused over outside changes (the folder
/// differs from its committed manifest): those are reconciled first. Returns the new
/// fingerprint and committed revision.
pub fn save_with(
    project: &Project,
    dir: &Path,
    expected: Option<Fingerprint>,
    extras: state::Extras,
) -> Result<(Fingerprint, Revision)> {
    for d in [dir.to_owned(), dir.join("pages"), dir.join("symbols"), dir.join("underlays")] {
        std::fs::create_dir_all(&d).map_err(io(&d))?;
    }
    let _lock = store::Lock::take(dir)?;
    store::recover(dir)?;
    if let Some(expected) = expected
        && fingerprint(dir)? != expected
    {
        return Err(ProjectError::Changed(dir.to_owned()));
    }
    let files = render(project, written_format(project, dir))?;
    commit_rendered(dir, &files, &extras, project)
}

/// [`save_with`] for a caller that holds the folder's [`store::Lock`] and has recovered it
/// (an apply that checked the folder, the proposal and its approval under the same lock).
pub fn save_locked(project: &Project, dir: &Path, extras: state::Extras) -> Result<(Fingerprint, Revision)> {
    let files = render(project, written_format(project, dir))?;
    for d in [dir.to_owned(), dir.join("pages"), dir.join("symbols"), dir.join("underlays")] {
        std::fs::create_dir_all(&d).map_err(io(&d))?;
    }
    match commit_rendered(dir, &files, &extras, project) {
        Ok(outcome) => Ok(outcome),
        Err(error) => {
            // Once the journal is published, an error is not proof of rollback.
            // Finish it under the same lock, then verify the exact intended commit.
            let journaled = dir.join(store::JOURNAL).exists();
            let recorded = !extras.workflow.is_empty()
                && extras
                    .workflow
                    .iter()
                    .all(|(path, bytes)| state::read_workflow(dir, path).is_ok_and(|actual| actual == *bytes));
            if !journaled && !recorded {
                return Err(error);
            }
            let uncertain = || ProjectError::CommitUncertain(dir.to_owned());
            store::recover(dir).map_err(|_| uncertain())?;
            let verification = state::verify(dir, &state::Quiet).map_err(|_| uncertain())?;
            let expected = content_digest(project, dir).map_err(|_| uncertain())?;
            let revision = verification.committed.clone().ok_or_else(uncertain)?;
            if !verification.clean()
                || revision.content != expected
                || extras
                    .workflow
                    .iter()
                    .any(|(path, bytes)| !state::read_workflow(dir, path).is_ok_and(|actual| actual == *bytes))
            {
                return Err(uncertain());
            }
            Ok((fingerprint(dir).map_err(|_| uncertain())?, revision))
        }
    }
}

fn commit_rendered(
    dir: &Path,
    files: &[(String, Vec<u8>)],
    extras: &state::Extras,
    project: &Project,
) -> Result<(Fingerprint, Revision)> {
    let v = state::verify_files(dir)?;
    if !v.unsafe_paths.is_empty() || (v.committed.is_some() && !v.clean()) {
        return Err(ProjectError::External { dir: dir.to_owned(), summary: v.summary() });
    }
    // Durable objects first (M9): staged before the products that name them are published;
    // an interrupted save leaves unreferenced objects at most, never a dangling reference.
    if !project.objects.is_empty() {
        let written = objects::write_all(dir, project.objects.values().map(|o| o.bytes()))?;
        if let Some((name, _)) = project.objects.keys().zip(&written).find(|(n, w)| n != w) {
            return Err(ProjectError::Canonical {
                path: dir.join(objects::DIR).join(name),
                reason: "object name".into(),
            });
        }
    }
    let revision = state::commit(dir, files, extras, v.committed.is_some())?;
    Ok((fingerprint(dir)?, revision))
}

/// Keep the previous engineering files recoverable before an authorized format upgrade. Copied to a
/// staging folder and moved into place in one rename; an interrupted copy leaves no backup and
/// no change, and the commit that follows is the journalled transaction as always.
fn backup_before_format_upgrade(dir: &Path, files: &[(String, Vec<u8>)]) -> Result<()> {
    let Some(target) = files.iter().find(|(n, _)| n == "project.json").and_then(|(_, b)| format_in(b)) else {
        return Ok(());
    };
    let Ok(old) = format_of(dir) else { return Ok(()) };
    let name = format_backup(target);
    let backup = dir.join(name);
    if target < FORMAT_LIBRARY || old >= target || backup.exists() {
        return Ok(());
    }
    let staging = dir.join(format!("{name}.ecad-new"));
    if staging.exists() {
        std::fs::remove_dir_all(&staging).map_err(io(&staging))?;
    }
    for name in store::project_files(dir)? {
        state::check_on_disk(dir, &name).map_err(|reason| ProjectError::Canonical { path: dir.join(&name), reason })?;
        let to = staging.join(&name);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(io(parent))?;
        }
        std::fs::copy(dir.join(&name), &to).map_err(io(&to))?;
    }
    let note = format!(
        "The project as it was in format {old}, before its first format {target} save. To go back, copy these files over the project's.\n"
    );
    std::fs::write(staging.join("README.txt"), note).map_err(io(&staging))?;
    std::fs::rename(&staging, &backup).map_err(io(&backup))?;
    store::sync_dir(&dir.join(".ecad"));
    Ok(())
}

fn format_backup(target: u32) -> &'static str {
    match target {
        FORMAT_MOTOR_RATINGS => ".ecad/backup-before-format-15",
        FORMAT_MACHINE_BLOCK_SIZES => ".ecad/backup-before-format-14",
        FORMAT_CABLE_CORE_SIZE => ".ecad/backup-before-format-13",
        FORMAT_WORKSPACE_DETAILS => ".ecad/backup-before-format-12",
        FORMAT_PLANNED_PATHS => ".ecad/backup-before-format-11",
        FORMAT_CAD => ".ecad/backup-before-format-10",
        FORMAT_MODULES => ".ecad/backup-before-format-9",
        FORMAT_LAYOUTS => ".ecad/backup-before-format-8",
        FORMAT_DOCUMENTATION => ".ecad/backup-before-format-7",
        FORMAT_TEMPLATES => ".ecad/backup-before-format-6",
        FORMAT_REQUIREMENTS => ".ecad/backup-before-format-5",
        FORMAT_SCOPED_TAGS => ".ecad/backup-before-format-4",
        _ => BACKUP,
    }
}

fn format_in(project_json: &[u8]) -> Option<u32> {
    serde_json::from_slice::<serde_json::Value>(project_json).ok()?.get("format")?.as_u64().map(|f| f as u32)
}

/// What a project folder holds now, to tell whether someone else saved over it: a hash of
/// every project file's name and contents. An empty or missing folder has one too.
pub type Fingerprint = u64;

/// The folder's [`Fingerprint`].
/// The engineering content identity of `project` as a committed revision names it (the digest
/// of its rendered files): what the folder's revision would say if `project` were saved.
pub fn content_digest(project: &Project, dir: &Path) -> Result<String> {
    let hashed: Vec<(String, String)> =
        render(project, written_format(project, dir))?.into_iter().map(|(n, b)| (n, state::sha256(&b))).collect();
    Ok(state::digest(hashed.iter().map(|(n, h)| (n.as_str(), h.as_str()))))
}

pub fn fingerprint(dir: &Path) -> Result<Fingerprint> {
    use std::hash::{Hash, Hasher};
    let mut names = store::project_files(dir)?;
    names.sort();
    // The same in every run of this program (fixed keys), which is all a comparison needs.
    let mut h = std::hash::DefaultHasher::new();
    for name in names {
        let path = dir.join(&name);
        name.hash(&mut h);
        // In pieces, so a large file (an underlay) is never held whole just to be hashed.
        store::each_chunk(&path, |chunk| chunk.hash(&mut h))?;
    }
    Ok(h.finish())
}

/// Load, and the folder's fingerprint as loaded, for a later [`save_checked`]. If another
/// program saves while this loads, it loads again, so the fingerprint is that of what loaded.
pub fn load_checked(dir: &Path) -> Result<(Project, Fingerprint)> {
    let mut before = fingerprint(dir)?;
    for _ in 0..3 {
        let project = load(dir)?;
        let after = fingerprint(dir)?;
        if after == before {
            return Ok((project, after));
        }
        before = after;
    }
    Err(ProjectError::Busy(dir.to_owned()))
}

/// The format of the project in `dir`, as its `project.json` says. A program saving a project
/// whose format is older than [`FORMAT`] should say first that older versions won't open it.
pub fn format_of(dir: &Path) -> Result<u32> {
    #[derive(Deserialize)]
    struct Head {
        format: u32,
    }
    Ok(read_json::<Head>(&dir.join("project.json"))?.format)
}

/// What to tell a person before a save upgrades the project in `dir` to this format: `Some` when
/// the folder holds a project of an older format (it then no longer opens in older versions).
pub fn upgrade_note(dir: &Path) -> Option<String> {
    let found = format_of(dir).ok()?;
    (found < FORMAT_BASE).then(|| {
        format!(
            "this saves the project in format {FORMAT_BASE}; versions of Electric Studio that read only format {found} can't open it any more"
        )
    })
}

/// What to tell a person before saving a project in a format newer than the existing folder.
pub fn format_3_note(project: &Project, dir: &Path) -> Option<String> {
    format_upgrade_note(format_of(dir).ok()?, written_format(project, dir))
}

/// What a format upgrade changes and where it keeps the original files.
pub fn format_upgrade_note(found: u32, target: u32) -> Option<String> {
    let reason = match target {
        FORMAT_MOTOR_RATINGS => "motor nameplate and operating ratings",
        FORMAT_MACHINE_BLOCK_SIZES => "custom machine block sizes",
        FORMAT_CABLE_CORE_SIZE => "physical cable core sizes",
        FORMAT_WORKSPACE_DETAILS => "machine layout symbol overrides and planned cable details",
        FORMAT_PLANNED_PATHS => "planned machine cable paths",
        FORMAT_CAD => "native CAD geometry",
        FORMAT_MODULES => "functional modules",
        FORMAT_LAYOUTS => "door and machine layouts, cable routes and product cut-outs",
        FORMAT_DOCUMENTATION => "the documentation set",
        FORMAT_TEMPLATES => "circuit templates",
        FORMAT_REQUIREMENTS => "equipment requirements",
        FORMAT_SCOPED_TAGS => "section-scoped numbering",
        _ => "component-library data",
    };
    let backup = format_backup(target);
    (target >= FORMAT_LIBRARY && found < target).then(|| {
        format!(
            "format {target} ({reason}) requires a version of Electric Studio that supports it. The original format {found} files are kept in {backup}"
        )
    })
}

/// An ambiguous format 1 mapping found while converting (section 9, D33): the nodes are kept
/// apart, nothing is merged or reconnected, and a person decides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConversionFinding {
    pub kind: FindingKind,
    /// The format 1 device's tag.
    pub name: String,
    /// The pages its drawings are on.
    pub pages: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindingKind {
    /// Drawn both as a potential point and as an interruption point: now a potential and an
    /// interruption of that name.
    PotentialAndInterruption,
    /// An interruption whose drawings joined differently named potentials: each drawing is now
    /// its own interruption, so none of those potentials is joined.
    InterruptionJoinsPotentials,
    /// A junction device drawn more than once: each drawing is its own junction.
    JunctionDrawnTwice,
}

impl std::fmt::Display for ConversionFinding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match self.kind {
            FindingKind::PotentialAndInterruption => {
                "is drawn as a potential and as an interruption; kept as two nodes"
            }
            FindingKind::InterruptionJoinsPotentials => {
                "joins differently named potentials; each of its drawings is now its own interruption"
            }
            FindingKind::JunctionDrawnTwice => "is a junction drawn more than once; each drawing is its own junction",
        };
        write!(f, "{} {what} (pages {})", self.name, self.pages.join(", "))
    }
}

/// The ambiguous mappings converting the project in `dir` finds: none for this format.
pub fn conversion_findings(dir: &Path) -> Result<Vec<ConversionFinding>> {
    Ok(load_with_findings(dir)?.1)
}

/// Read a project folder written by [`save`], in this format or format 1.
/// Replay `structure.json` through the commands: duplicate ids, duplicate designations, bad
/// names, missing parents and cycles are refused with the file named. Parents come first in a
/// saved file; a hand-edited one in another order still loads, as long as it is a tree.
fn load_structure(project: &mut Project, path: &Path, file: StructureFile) -> Result<()> {
    project.apply(Command::SetConvention(file.convention)).map_err(model(path))?;
    let mut ids = std::collections::BTreeSet::new();
    for id in file.sections.iter().map(|s| s.id.0).chain(file.locations.iter().map(|l| l.id.0)) {
        if !ids.insert(id) {
            return Err(model(path)(ModelError::DuplicateId(id)));
        }
    }
    let mut pending = file.sections;
    while !pending.is_empty() {
        let (ready, rest): (Vec<_>, Vec<_>) =
            pending.into_iter().partition(|s| s.parent.is_none_or(|p| project.structure.sections.contains_key(&p)));
        if ready.is_empty() {
            let s = &rest[0];
            let parent = s.parent.unwrap_or_default();
            let why = if rest.iter().any(|o| o.id == parent) {
                ModelError::CircularStructure(format!("={}", s.name))
            } else {
                ModelError::NoSection(parent)
            };
            return Err(model(path)(why));
        }
        for s in ready {
            project.apply(Command::AddSection(s)).map_err(model(path))?;
        }
        pending = rest;
    }
    let mut pending = file.locations;
    while !pending.is_empty() {
        let (ready, rest): (Vec<_>, Vec<_>) =
            pending.into_iter().partition(|l| l.parent.is_none_or(|p| project.structure.locations.contains_key(&p)));
        if ready.is_empty() {
            let l = &rest[0];
            let parent = l.parent.unwrap_or_default();
            let why = if rest.iter().any(|o| o.id == parent) {
                ModelError::CircularStructure(format!("+{}", l.name))
            } else {
                ModelError::NoLocation(parent)
            };
            return Err(model(path)(why));
        }
        for l in ready {
            project.apply(Command::AddLocation(l)).map_err(model(path))?;
        }
        pending = rest;
    }
    if !file.retired.is_empty() {
        project.apply(Command::SetRetiredStructure(file.retired)).map_err(model(path))?;
    }
    Ok(())
}

pub fn load(dir: &Path) -> Result<Project> {
    Ok(load_with_findings(dir)?.0)
}

/// [`load`], with what converting a format 1 project found ambiguous.
pub fn load_with_findings(dir: &Path) -> Result<(Project, Vec<ConversionFinding>)> {
    // A save that stopped part way is finished (if it got as far as its journal) or undone.
    if dir.join(store::JOURNAL).exists() || store::has_staged(dir)? {
        let _lock = store::Lock::take(dir)?;
        store::recover(dir)?;
    }
    read_project(dir)
}

/// Load engineering files without running save recovery or acquiring a write lock.
pub fn load_read_only(dir: &Path) -> Result<Project> {
    let pending = || -> Result<bool> { Ok(dir.join(store::JOURNAL).exists() || store::has_staged(dir)?) };
    let busy = || ProjectError::Canonical {
        path: dir.to_owned(),
        reason: "a save is pending; reopen the project normally to recover it".into(),
    };
    if pending()? {
        return Err(busy());
    }
    let before = state::committed(dir)?;
    let (project, _) = read_project(dir)?;
    if pending()? || state::committed(dir)? != before {
        return Err(busy());
    }
    Ok(project)
}

fn read_project(dir: &Path) -> Result<(Project, Vec<ConversionFinding>)> {
    let path = dir.join("project.json");
    let head: ProjectFile = read_json(&path)?;
    if head.format > FORMAT {
        return Err(ProjectError::Format { path, found: head.format });
    }
    let mut project = Project::new(&head.name);
    if !head.tag_scope.is_project() && head.format < FORMAT_SCOPED_TAGS {
        return Err(ProjectError::Canonical { path, reason: "section-scoped numbering requires format 4".into() });
    }
    project.tag_scope = head.tag_scope;
    project.info = head.info;
    // Before the wires load, so per-potential numbering allows shared numbers.
    project.naming = head.naming;
    // Through the command, so a hand-edited file can't bring in settings the editor would refuse.
    project.apply(Command::SetWireLengthSettings(head.wire_lengths)).map_err(model(&path))?;
    project.apply(Command::SetAutomation(head.automation.clone())).map_err(model(&path))?;
    project.apply(Command::SetVerificationPolicy(head.verification)).map_err(model(&path))?;
    let legacy = head.format < 2;
    let mut pages = head.pages;
    if legacy {
        // Format 1's dense order becomes sparse keys, in the same order.
        pages.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.name.cmp(&b.name)));
        for (i, page) in pages.iter_mut().enumerate() {
            page.order = PAGE_STEP * (i as u64 + 1);
        }
    }
    for page in pages {
        project.apply(Command::AddPage(page)).map_err(model(&path))?;
    }
    let sheet = head.sheet;

    let symbols_dir = dir.join("symbols");
    let mut symbol_paths: Vec<PathBuf> = std::fs::read_dir(&symbols_dir)
        .map_err(io(&symbols_dir))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    symbol_paths.sort();
    for p in symbol_paths {
        project.apply(Command::AddSymbol(read_json::<SymbolDef>(&p)?)).map_err(model(&p))?;
    }

    // The catalogue comes before the devices that use it; projects saved before M3a have none.
    let path = dir.join(if legacy { "parts.json" } else { "products.json" });
    if path.exists() && legacy {
        for part in read_json::<Vec<PartV1>>(&path)? {
            let mut fields = part.rest;
            fields.insert("id".into(), serde_json::to_value(ProductId::for_number(&part.number)).unwrap_or_default());
            fields.insert("number".into(), part.number.into());
            let part: Part = serde_json::from_value(fields.into())
                .map_err(|source| ProjectError::Json { path: path.clone(), source })?;
            project.apply(Command::AddPart(part)).map_err(model(&path))?;
        }
    } else if !legacy {
        for part in read_json::<Vec<Part>>(&path)? {
            project.apply(Command::AddPart(part)).map_err(model(&path))?;
        }
    }

    // Objects the products reference (M9), each checked against its name. A missing or damaged
    // one is left out: checks and release validation report it, and what depends on it (a
    // refresh) is refused; the project still opens.
    load_closure(dir, &mut project)?;
    let path = dir.join("libraries.json");
    if path.exists() {
        let libraries: Vec<ecad_model::product::LibraryRef> = read_json(&path)?;
        project.apply(Command::SetLibraries(libraries)).map_err(model(&path))?;
    }

    // Cables before the wires that run in them; projects saved before G4 have none.
    let path = dir.join("cables.json");
    if path.exists() {
        for c in read_json::<Vec<Cable>>(&path)? {
            if head.format < FORMAT_CABLE_CORE_SIZE && !c.core_size.is_empty() {
                return Err(ProjectError::Canonical {
                    path,
                    reason: "a cable with a saved core size requires format 13".into(),
                });
            }
            project.apply(Command::AddCable(c)).map_err(model(&path))?;
        }
    }

    // Sections and locations before the devices in them; projects saved before M8 have none.
    let path = dir.join("structure.json");
    if path.exists() {
        load_structure(&mut project, &path, read_json(&path)?)?;
    }

    let path = dir.join("devices.json");
    let records = read_json::<Vec<DeviceFile>>(&path)?;
    if head.format < FORMAT_MOTOR_RATINGS && records.iter().any(|d| d.motor_nameplate.is_some()) {
        return Err(ProjectError::Canonical { path, reason: "motor ratings require format 15".into() });
    }

    let mut device_ids = std::collections::BTreeSet::new();
    for d in &records {
        if !device_ids.insert(d.id) {
            return Err(model(&path)(ModelError::DuplicateId(d.id.0)));
        }
        if !legacy && d.parts.iter().any(|r| r.product.is_none()) {
            return Err(ProjectError::Canonical {
                path: path.clone(),
                reason: "product reference has no canonical id".into(),
            });
        }
    }
    let mut devices: Vec<Device> = records.into_iter().map(DeviceFile::into_device).collect();
    if head.format < FORMAT_SCOPED_TAGS && devices.iter().any(|d| d.qualified_label) {
        return Err(ProjectError::Canonical { path, reason: "qualified drawing labels require format 4".into() });
    }
    if !project.tag_scope.is_project() {
        // Early format 4 drafts derived both labels from duplicate tags. Preserve those printed
        // labels on the first load. Projects written with stable labels have at least one
        // explicitly qualified record in every group with a repeated tag.
        let mut groups = std::collections::BTreeMap::<String, (usize, bool)>::new();
        for d in &devices {
            let group = groups.entry(d.tag.clone()).or_default();
            group.0 += 1;
            group.1 |= d.qualified_label;
        }
        for d in &mut devices {
            let (count, has_style) = groups[&d.tag];
            if count > 1 && !has_style {
                d.qualified_label = true;
            }
        }
    }
    let mut page_files: Vec<(ecad_model::PageId, PathBuf, PageFile)> = Vec::new();
    for id in project.pages.keys().copied().collect::<Vec<_>>() {
        let path = dir.join("pages").join(format!("{}.json", id.0));
        let file: PageFile = read_json(&path)?;
        page_files.push((id, path, file));
    }
    let (node_only, mut findings) =
        if legacy { legacy_nodes(&mut project, &devices, &mut page_files)? } else { Default::default() };
    for d in devices {
        if !node_only.contains(&d.id) {
            project.apply(Command::AddDevice(d)).map_err(model(&path))?;
        }
    }
    let head_path = dir.join("project.json");
    let mut marked = std::collections::BTreeSet::new();
    for device in &head.safety_related {
        if !marked.insert(*device) {
            return Err(ProjectError::Canonical {
                path: head_path,
                reason: "a safety-related device is listed twice".into(),
            });
        }
        project.apply(Command::SetSafetyRelated { device: *device, related: true }).map_err(model(&head_path))?;
    }
    let path = dir.join("nodes.json");
    if !legacy {
        for n in read_json::<Vec<NodeEntry>>(&path)? {
            project.apply(Command::AddNode(n)).map_err(model(&path))?;
        }
    }

    // Terminals before the drawings that show them (format 2); format 1 has none: placing a
    // drawing gives it terminals from its designations.
    let path = dir.join("terminals.json");
    if !legacy {
        for t in read_json::<Vec<TerminalEntry>>(&path)? {
            project.apply(Command::AddTerminal(t)).map_err(model(&path))?;
        }
        // Internal bridges, canonical (R7): before the drawings that depict them.
        let path = dir.join("bridges.json");
        for b in read_json::<Vec<ecad_model::connectivity::Bridge>>(&path)? {
            if b.a >= b.b {
                return Err(ProjectError::Canonical { path: path.clone(), reason: "bridge ends out of order".into() });
            }
            project.apply(Command::AddBridge(b)).map_err(model(&path))?;
        }
    }

    // Place every page's functions before any connection, then connect.
    let mut pages = Vec::new();
    // Native CAD annotations (C0) are loaded with `cad.json`, after everything else.
    let page_annotations: Vec<PageAnnotations> = page_files
        .iter_mut()
        .map(|(id, path, file)| (*id, path.clone(), std::mem::take(&mut file.annotations)))
        .collect();
    for (id, path, file) in page_files {
        for f in &file.functions {
            if !legacy {
                let sym = project.symbol(&f.symbol).map_err(model(&path))?;
                let valid = f.designations.is_empty()
                    && if project.node_kind_of(&f.symbol).is_some() {
                        f.terminals.is_empty()
                    } else {
                        f.terminals.len() == sym.connection_points.len()
                            && sym
                                .connection_points
                                .iter()
                                .all(|cp| f.terminals.get(&cp.name).is_some_and(|t| project.terminals.contains_key(t)))
                    };
                if !valid
                    || (matches!(sym.role, ecad_model::Role::PlcChannel { .. })
                        && [ecad_model::ADDRESS, ecad_model::SYMBOL, ecad_model::COMMENT]
                            .iter()
                            .any(|k| f.properties.contains_key(*k)))
                {
                    return Err(model(&path)(ModelError::InvalidTerminalBindings(f.id)));
                }
            }
            if f.page != id {
                return Err(ProjectError::Canonical {
                    path: path.clone(),
                    reason: "drawing belongs to another page".into(),
                });
            }
            project.apply(Command::Place(f.clone())).map_err(model(&path))?;
        }
        for b in &file.boxes {
            project.apply(Command::AddBox(b.clone())).map_err(model(&path))?;
        }
        if let Some(panel) = file.panel {
            project.apply(Command::SetPanel { page: id, panel: Some(panel) }).map_err(model(&path))?;
        }
        for item in &file.panel_items {
            if item.page != id {
                return Err(ProjectError::Canonical {
                    path: path.clone(),
                    reason: "layout block belongs to another page".into(),
                });
            }
            project.apply(Command::AddPanelItem(item.clone())).map_err(model(&path))?;
        }
        for planned in file.planned_paths {
            if head.format < FORMAT_PLANNED_PATHS
                || planned.page != id
                || (head.format < FORMAT_WORKSPACE_DETAILS && !planned.spec.is_empty())
            {
                return Err(ProjectError::Canonical {
                    path: path.clone(),
                    reason: "planned cable path is in the wrong page or format".into(),
                });
            }
            project.apply(Command::AddPlannedPath(planned)).map_err(model(&path))?;
        }
        for (item, symbol) in file.layout_symbols {
            if head.format < FORMAT_WORKSPACE_DETAILS || project.panel_items.get(&item).map(|p| p.page) != Some(id) {
                return Err(ProjectError::Canonical {
                    path: path.clone(),
                    reason: "workspace symbol is in the wrong page or format".into(),
                });
            }
            project.apply(Command::SetLayoutSymbol { item, symbol: Some(symbol) }).map_err(model(&path))?;
        }
        for (item, size) in file.machine_block_sizes {
            if head.format < FORMAT_MACHINE_BLOCK_SIZES || project.panel_items.get(&item).map(|p| p.page) != Some(id) {
                return Err(ProjectError::Canonical {
                    path: path.clone(),
                    reason: "workspace block size is in the wrong page or format".into(),
                });
            }
            project.apply(Command::SetMachineBlockSize { item, size: Some(size) }).map_err(model(&path))?;
        }
        // A drawing behind the page; projects saved before M6c have none.
        let underlay = dir.join("underlays").join(format!("{}.json", id.0));
        if underlay.exists() {
            // Read with a limit, so a huge file is refused before it is held or decoded.
            let bytes = read_bounded(&underlay, MAX_UNDERLAY_FILE)?;
            let file: UnderlayFile = serde_json::from_slice(&bytes)
                .map_err(|source| ProjectError::Json { path: underlay.clone(), source })?;
            drop(bytes);
            let points = file.lines.iter().map(Vec::len).sum::<usize>() + 3 * file.fills.len();
            if points > ecad_model::underlay::MAX_POINTS {
                return Err(model(&underlay)(ModelError::InvalidUnderlay));
            }
            let u = file.into_underlay();
            project.apply(Command::SetUnderlay { page: id, underlay: Some(Box::new(u)) }).map_err(model(&underlay))?;
        }
        if (!legacy && !file.connections.is_empty()) || (legacy && !file.wires.is_empty()) {
            return Err(ProjectError::Canonical {
                path,
                reason: "mixed legacy connections and canonical wire graphics".into(),
            });
        }
        pages.push((id, path, file.connections, file.wires));
    }
    // Format 2: the wires, then how each drawn one is drawn.
    let wires_path = dir.join("wires.json");
    let mut wires = std::collections::BTreeMap::new();
    if !legacy {
        for w in read_json::<Vec<WireFile>>(&wires_path)? {
            let id = w.id;
            if w.from.is_none() || w.to.is_none() {
                return Err(model(&wires_path)(ModelError::BadWireEnds));
            }
            if wires.insert(id, w).is_some() {
                return Err(model(&wires_path)(ModelError::DuplicateId(id.0)));
            }
        }
    }
    let mut drawn = Vec::new();
    for (page_id, path, connections, graphics) in pages {
        for c in connections {
            project.apply(Command::Connect(c)).map_err(model(&path))?;
        }
        for g in graphics {
            if project.function(g.from.function).map_err(model(&path))?.page != page_id
                || project.function(g.to.function).map_err(model(&path))?.page != page_id
            {
                return Err(ProjectError::Canonical {
                    path: path.clone(),
                    reason: "wire graphics belong to another page".into(),
                });
            }
            let w = wires.remove(&g.wire).ok_or_else(|| model(&path)(ModelError::NoConnection(g.wire)))?;
            let c = Connection {
                id: g.wire,
                from: g.from,
                to: g.to,
                wire_number: w.wire_number.clone(),
                spec: w.spec.clone(),
                bend: g.bend,
            };
            project.apply(Command::Connect(c)).map_err(model(&path))?;
            drawn.push(w);
        }
    }
    // A drawn wire's graphics must show its ends: they are the wire's identity, the drawing
    // only shows it.
    if !drawn.is_empty() {
        let c = project.connectivity();
        for w in &drawn {
            let Ok(conn) = project.connection(w.id) else { continue };
            let shown = (c.endpoint(&conn.from), c.endpoint(&conn.to));
            let saved = (w.from, w.to);
            let swapped = (w.to, w.from);
            if shown != saved && shown != swapped {
                return Err(model(&wires_path)(ModelError::WireDrawnElsewhere(w.id.0)));
            }
        }
    }
    for (_, w) in wires {
        let (Some(from), Some(to)) = (w.from, w.to) else {
            return Err(model(&wires_path)(ModelError::BadWireEnds));
        };
        let wire = ecad_model::Wire { id: w.id, from, to, wire_number: w.wire_number, spec: w.spec };
        project.apply(Command::AddWire(wire)).map_err(model(&wires_path))?;
    }
    if legacy {
        findings.extend(split_joining_interruptions(&mut project).map_err(model(dir))?);
    }
    // Numbering last, through its commands, so a reservation or retirement that conflicts with
    // an assignment (in use, both reserved and retired, out of a capacity) is refused, never
    // silently dropped or reallocated. Optional: projects saved before S0 have the defaults.
    let path = dir.join("numbering.json");
    if path.exists() {
        let n: ecad_model::Numbering = read_json(&path)?;
        project.apply(Command::SetNumberingPolicies(n.policies)).map_err(model(&path))?;
        for (device, capacity) in n.capacities {
            project.apply(Command::SetCapacity { device, capacity: Some(capacity) }).map_err(model(&path))?;
        }
        let records = |m: std::collections::BTreeMap<ecad_model::Identifier, String>| {
            m.into_iter().map(|(id, note)| ecad_model::Record { id, note }).collect::<Vec<_>>()
        };
        project.apply(Command::Reserve(records(n.reserved))).map_err(model(&path))?;
        project.apply(Command::Retire(records(n.retired))).map_err(model(&path))?;
    }
    project.sheet = match sheet {
        Some(s) => s,
        None => legacy_sheet(&project),
    };
    let name = "requirements.json";
    let path = dir.join(name);
    state::check_on_disk(dir, name).map_err(|reason| ProjectError::Canonical { path: path.clone(), reason })?;
    if head.format >= FORMAT_REQUIREMENTS {
        let requirements = read_json(&path)?;
        project.apply(Command::SetRequirements(requirements)).map_err(model(&path))?;
    } else if path.try_exists().map_err(io(&path))? {
        return Err(ProjectError::Canonical { path, reason: "equipment requirements need format 5".into() });
    }
    let name = "circuit-templates.json";
    let path = dir.join(name);
    state::check_on_disk(dir, name).map_err(|reason| ProjectError::Canonical { path: path.clone(), reason })?;
    if head.format >= FORMAT_TEMPLATES {
        let instances = read_json(&path)?;
        project.apply(Command::SetTemplateInstances(instances)).map_err(model(&path))?;
    } else if path.try_exists().map_err(io(&path))? {
        return Err(ProjectError::Canonical { path, reason: "circuit templates need format 6".into() });
    }
    let name = "device-schematics.json";
    let path = dir.join(name);
    state::check_on_disk(dir, name).map_err(|reason| ProjectError::Canonical { path: path.clone(), reason })?;
    if path.try_exists().map_err(io(&path))? {
        let records: ecad_model::generation::DeviceSchematics = read_json(&path)?;
        for (id, generated) in records {
            project
                .apply(Command::SetDeviceGeneration { id, generated: Some(Box::new(generated)) })
                .map_err(model(&path))?;
        }
    }
    load_cable_routes(dir, head.format, &mut project)?;
    load_modules(dir, head.format, &mut project)?;
    load_cad(dir, head.format, &mut project, page_annotations)?;
    let name = "documentation.json";
    let path = dir.join(name);
    state::check_on_disk(dir, name).map_err(|reason| ProjectError::Canonical { path: path.clone(), reason })?;
    if head.format >= FORMAT_DOCUMENTATION {
        let doc: ecad_model::documentation::Documentation = read_json(&path)?;
        // Replayed through the commands, so a hand-edited record that breaks a rule (a
        // documentation page with drawings, a sheet on two pages) is refused with the file.
        project.apply(Command::SetDocumentationSettings(Box::new(doc.settings))).map_err(model(&path))?;
        for (page, record) in doc.pages {
            project.apply(Command::PutDocumentPage { page, document: Some(Box::new(record)) }).map_err(model(&path))?;
        }
        project.documentation.suppressed = doc.suppressed;
        // A translation of something since removed is kept (and reported), never dropped.
        project.documentation.translations = doc.translations;
    } else if path.try_exists().map_err(io(&path))? {
        return Err(ProjectError::Canonical { path, reason: "the documentation set needs format 7".into() });
    }
    Ok((project, findings))
}

type Pages = [(ecad_model::PageId, PathBuf, PageFile)];

fn page_names(project: &Project, pages: impl IntoIterator<Item = ecad_model::PageId>) -> Vec<String> {
    let mut names: Vec<String> =
        pages.into_iter().filter_map(|p| project.page(p).ok()).map(|p| p.name.clone()).collect();
    names.sort();
    names.dedup();
    names
}

/// Format 1 drew potentials, interruptions and junctions as devices. Each becomes a node (D1):
/// a potential or interruption device the node [`NodeId::for_device`] gives it, named after its
/// tag; each junction drawing its own node ([`NodeId::for_junction`]), the ids M7 derived. The
/// drawings are rewritten to show their node. A device drawn both ways becomes a potential and
/// an interruption ([`NodeId::interruption_of`]), and a junction drawn twice two junctions: both
/// reported, never merged. Returns the devices that only stood for nodes.
fn legacy_nodes(
    project: &mut Project,
    devices: &[Device],
    pages: &mut Pages,
) -> Result<(std::collections::BTreeSet<DeviceId>, Vec<ConversionFinding>)> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut kinds: BTreeMap<DeviceId, BTreeSet<NodeKind>> = BTreeMap::new();
    let mut on_pages: BTreeMap<DeviceId, BTreeSet<ecad_model::PageId>> = BTreeMap::new();
    let mut as_device: BTreeSet<DeviceId> = BTreeSet::new();
    let mut junctions: BTreeMap<DeviceId, usize> = BTreeMap::new();
    for (page, _, file) in pages.iter() {
        for f in &file.functions {
            match project.node_kind_of(&f.symbol) {
                Some(kind) => {
                    kinds.entry(f.device).or_default().insert(kind);
                    on_pages.entry(f.device).or_default().insert(*page);
                    if kind == NodeKind::Junction {
                        *junctions.entry(f.device).or_default() += 1;
                    }
                }
                None => {
                    as_device.insert(f.device);
                }
            }
        }
    }
    let by_id: BTreeMap<DeviceId, &Device> = devices.iter().map(|d| (d.id, d)).collect();
    for (_, path, file) in pages.iter_mut() {
        for f in &mut file.functions {
            let Some(kind) = project.node_kind_of(&f.symbol) else { continue };
            let device = f.device;
            let (tag, description) =
                by_id.get(&device).map_or((String::new(), String::new()), |d| (d.tag.clone(), d.description.clone()));
            let mixed = kinds
                .get(&device)
                .is_some_and(|k| k.contains(&NodeKind::Potential) && k.contains(&NodeKind::Interruption));
            let id = match kind {
                NodeKind::Junction => NodeId::for_junction(f.id),
                NodeKind::Interruption if mixed => NodeId::interruption_of(device),
                _ => NodeId::for_device(device),
            };
            if !project.nodes.contains_key(&id) {
                // Tags become display names, junctions' included (section 9).
                let node = NodeEntry { description, ..NodeEntry::new(id, kind, &tag) };
                project.apply(Command::AddNode(node)).map_err(model(path))?;
            }
            f.device = DeviceId::NONE;
            f.node = Some(id);
        }
    }
    let mut findings = Vec::new();
    for (device, k) in &kinds {
        let tag = by_id.get(device).map_or_else(String::new, |d| d.tag.clone());
        let pages = page_names(project, on_pages.get(device).into_iter().flatten().copied());
        if k.contains(&NodeKind::Potential) && k.contains(&NodeKind::Interruption) {
            findings.push(ConversionFinding {
                kind: FindingKind::PotentialAndInterruption,
                name: tag.clone(),
                pages: pages.clone(),
            });
        }
        if junctions.get(device).is_some_and(|n| *n > 1) {
            findings.push(ConversionFinding { kind: FindingKind::JunctionDrawnTwice, name: tag, pages });
        }
    }
    let node_only = kinds.keys().filter(|d| !as_device.contains(d)).copied().collect();
    Ok((node_only, findings))
}

/// An interruption whose drawings, taken one by one, reach more than one potential name joined
/// those potentials in format 1. Converted, each of its drawings becomes its own interruption
/// ([`NodeId::split`]), so nothing is joined that a label alone joined; reported.
fn split_joining_interruptions(project: &mut Project) -> std::result::Result<Vec<ConversionFinding>, ModelError> {
    let mut findings = Vec::new();
    let interruptions: Vec<NodeEntry> =
        project.nodes.values().filter(|n| n.kind == NodeKind::Interruption).cloned().collect();
    for node in interruptions {
        let drawings: Vec<ecad_model::Function> = project.drawings_of_node(node.id).cloned().collect();
        if drawings.len() < 2 {
            continue;
        }
        // Each drawing on its own node, to see which potentials it reaches by itself.
        let mut undo = Vec::new();
        for f in &drawings {
            let split = NodeEntry { id: node.id.split(f.id), ..node.clone() };
            undo.push(project.apply(Command::AddNode(split.clone()))?);
            undo.push(project.apply(Command::Rebind { id: f.id, node: split.id })?);
        }
        let netlist = project.netlist();
        let names: std::collections::BTreeSet<&String> = netlist
            .nets
            .iter()
            .filter(|n| {
                n.endpoints
                    .iter()
                    .any(|e| drawings.iter().any(|f| *e == ecad_model::Endpoint::Node(node.id.split(f.id))))
            })
            .flat_map(|n| n.names.iter())
            .collect();
        if names.len() > 1 {
            project.apply(Command::RemoveNode(node.id))?;
            let pages = page_names(project, drawings.iter().map(|f| f.page));
            findings.push(ConversionFinding {
                kind: FindingKind::InterruptionJoinsPotentials,
                name: node.name.clone(),
                pages,
            });
        } else {
            for cmd in undo.into_iter().rev() {
                project.apply(cmd)?;
            }
        }
    }
    Ok(findings)
}

/// A sheet for a project saved before sheets existed: placed around everything drawn, so no
/// page content ends up outside the frame.
fn legacy_sheet(project: &Project) -> Sheet {
    let boxes: Vec<_> = project.pages.keys().filter_map(|p| project.content_bounds(*p)).collect();
    let Some(&(mut lo, mut hi)) = boxes.first() else { return Sheet::default() };
    for (a, b) in &boxes[1..] {
        lo = Point::new(lo.x.min(a.x), lo.y.min(a.y));
        hi = Point::new(hi.x.max(b.x), hi.y.max(b.y));
    }
    Sheet::around(lo, hi)
}

/// Load the canonical object closure of `project`'s products from `dir` (F08): the pinned
/// revisions first, then the assets they name (which a revision only reveals once read), until
/// nothing new is referenced. Missing or damaged objects are left out for checks to report.
pub(crate) fn load_closure(dir: &Path, project: &mut Project) -> Result<()> {
    loop {
        let mut loaded = std::collections::BTreeMap::new();
        for name in project.referenced_objects() {
            if project.objects.contains_key(&name) {
                continue;
            }
            if let Ok(Some(bytes)) = objects::read(dir, &name) {
                loaded.insert(name, ecad_model::product::Object::new(bytes));
            }
        }
        if loaded.is_empty() {
            return Ok(());
        }
        project
            .apply(Command::AddObjects(loaded))
            .map_err(|source| ProjectError::Model { path: dir.join(objects::DIR), source })?;
    }
}

/// `cable-routes.json` (format 8, M15), replayed through the commands; out of line to keep
/// the loader's frame small.
#[inline(never)]
fn load_cable_routes(dir: &Path, format: u32, project: &mut Project) -> Result<()> {
    let name = "cable-routes.json";
    let path = dir.join(name);
    state::check_on_disk(dir, name).map_err(|reason| ProjectError::Canonical { path: path.clone(), reason })?;
    if format >= FORMAT_LAYOUTS {
        let routes: Vec<ecad_model::CableRoute> = read_json(&path)?;
        let mut seen = std::collections::BTreeSet::new();
        for route in routes {
            if !seen.insert(route.cable) {
                return Err(ProjectError::Canonical { path, reason: "a cable has two routes".into() });
            }
            // Replayed through the command: a route on a missing page or cable is refused.
            project
                .apply(Command::SetCableRoute { cable: route.cable, route: Some(Box::new(route)) })
                .map_err(model(&path))?;
        }
    } else if path.try_exists().map_err(io(&path))? {
        return Err(ProjectError::Canonical { path, reason: "cable routes need format 8".into() });
    } else if uses_m15(project) {
        return Err(ProjectError::Canonical {
            path: dir.join("project.json"),
            reason: "M15 layouts need format 8".into(),
        });
    }
    Ok(())
}

type PageAnnotations = (ecad_model::PageId, PathBuf, Vec<ecad_model::cad::Annotation>);

/// `cad.json` (C0): layers and blocks, sorted by identity.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CadFile {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    layers: Vec<ecad_model::cad::Layer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    blocks: Vec<ecad_model::cad::Block>,
}

impl CadFile {
    fn of(cad: &ecad_model::cad::Cad) -> Self {
        CadFile { layers: cad.layers.values().cloned().collect(), blocks: cad.blocks.values().cloned().collect() }
    }
}

/// `cad.json` and the page files' annotations (format 10, C0), validated together with their
/// image objects loaded from the store; out of line to keep the loader's frame small. A format
/// 9 or older folder with either is refused rather than read partially.
#[inline(never)]
fn load_cad(dir: &Path, format: u32, project: &mut Project, pages: Vec<PageAnnotations>) -> Result<()> {
    let name = "cad.json";
    let path = dir.join(name);
    state::check_on_disk(dir, name).map_err(|reason| ProjectError::Canonical { path: path.clone(), reason })?;
    let exists = path.try_exists().map_err(io(&path))?;
    let mut annotations = std::collections::BTreeMap::new();
    for (page, file_path, list) in pages {
        for a in list {
            if format < FORMAT_CAD {
                return Err(ProjectError::Canonical {
                    path: file_path.clone(),
                    reason: "native CAD annotations need format 10".into(),
                });
            }
            if a.page != page || annotations.insert(a.id, a).is_some() {
                return Err(ProjectError::Canonical {
                    path: file_path.clone(),
                    reason: "an annotation belongs to another page or is repeated".into(),
                });
            }
        }
    }
    let cad = if exists {
        if format < FORMAT_CAD {
            return Err(ProjectError::Canonical { path, reason: "native CAD geometry needs format 10".into() });
        }
        let file: CadFile = read_json(&path)?;
        let mut cad = ecad_model::cad::Cad::default();
        for layer in file.layers {
            if cad.layers.insert(layer.id, layer).is_some() {
                return Err(ProjectError::Canonical { path, reason: "a layer is repeated".into() });
            }
        }
        for block in file.blocks {
            if cad.blocks.insert(block.id, block).is_some() {
                return Err(ProjectError::Canonical { path, reason: "a block is repeated".into() });
            }
        }
        cad
    } else {
        ecad_model::cad::Cad::default()
    };
    if cad.is_empty() && annotations.is_empty() {
        return Ok(());
    }
    project.apply(Command::SetCad { cad: Box::new(cad), annotations }).map_err(model(&dir.join("pages")))?;
    // The images now referenced, from the object store (missing ones are reported by checks).
    load_closure(dir, project)
}

/// `modules.json` (format 9, M16): each pinned definition once, by its content digest, and the
/// instances that use it by that digest, with their configuration.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModulesFile {
    definitions: std::collections::BTreeMap<String, ecad_model::modules::Resolved>,
    instances: std::collections::BTreeMap<uuid::Uuid, StoredModule>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredModule {
    digest: String,
    configuration: ecad_model::modules::Configuration,
}

impl From<&ecad_model::modules::Instances> for ModulesFile {
    fn from(instances: &ecad_model::modules::Instances) -> Self {
        let mut file = ModulesFile { definitions: Default::default(), instances: Default::default() };
        for (id, instance) in instances {
            file.definitions.entry(instance.digest.clone()).or_insert_with(|| instance.resolved());
            file.instances.insert(
                *id,
                StoredModule { digest: instance.digest.clone(), configuration: instance.configuration.clone() },
            );
        }
        file
    }
}

impl ModulesFile {
    /// The instances, each with its definition; every definition under its own digest and used.
    fn instances(self) -> std::result::Result<ecad_model::modules::Instances, String> {
        for (digest, resolved) in &self.definitions {
            if resolved.digest().map_err(|e| e.to_string())? != *digest {
                return Err(format!(
                    "module definition {} is stored under the wrong digest",
                    resolved.definition.key()
                ));
            }
            if !self.instances.values().any(|i| &i.digest == digest) {
                return Err(format!("module definition {} is used by no instance", resolved.definition.key()));
            }
        }
        self.instances
            .into_iter()
            .map(|(id, stored)| {
                let resolved = self
                    .definitions
                    .get(&stored.digest)
                    .ok_or_else(|| format!("module instance {id} names a missing definition"))?
                    .clone();
                let instance = ecad_model::modules::Instance {
                    id,
                    digest: stored.digest,
                    definition: resolved.definition,
                    templates: resolved.templates,
                    configuration: stored.configuration,
                };
                Ok((id, instance))
            })
            .collect()
    }
}

/// `modules.json` (format 9, M16): the instances with their pinned definitions, checked
/// against the sections and circuits they created; out of line to keep the loader's frame small.
#[inline(never)]
fn load_modules(dir: &Path, format: u32, project: &mut Project) -> Result<()> {
    let name = "modules.json";
    let path = dir.join(name);
    state::check_on_disk(dir, name).map_err(|reason| ProjectError::Canonical { path: path.clone(), reason })?;
    if format >= FORMAT_MODULES {
        let file: ModulesFile = read_json(&path)?;
        let instances = file.instances().map_err(|reason| ProjectError::Canonical { path: path.clone(), reason })?;
        project.apply(Command::SetModuleInstances(instances)).map_err(model(&path))?;
        ecad_model::modules::check_project(project).map_err(|e| model(&path)(e.into()))?;
    } else if path.try_exists().map_err(io(&path))? {
        return Err(ProjectError::Canonical { path, reason: "functional modules need format 9".into() });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requirement_upgrade_preserves_existing_files_and_fails_closed() {
        use ecad_model::requirements::{Requirement, RequirementId, RequirementKind, Requirements};

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut project = ecad_model::conveyor::conveyor().unwrap();
        save(&project, root).unwrap();
        let (old_revision, old_files) = lifecycle::committed_engineering(root).unwrap();
        let section = *project.structure.sections.keys().next().unwrap();
        let id = RequirementId::new();
        let requirement = Requirement {
            id,
            kind: RequirementKind::Motor,
            section,
            location: None,
            description: "Conveyor motor".into(),
            quantity: 1,
            etim_class: None,
            parameters: Default::default(),
        };
        let mut requirements = Requirements::default();
        requirements.items.insert(id, requirement);
        let undo = project.apply(Command::SetRequirements(requirements)).unwrap();
        assert!(format_3_note(&project, root).unwrap().contains("equipment requirements"));
        save(&project, root).unwrap();
        assert_eq!(format_of(root).unwrap(), FORMAT_REQUIREMENTS);
        assert_eq!(load(root).unwrap(), project);
        let (revision, files) = lifecycle::committed_engineering(root).unwrap();
        assert_ne!(revision.content, old_revision.content);
        assert!(files.iter().any(|(name, _)| name == "requirements.json"));
        for (name, bytes) in old_files {
            assert_eq!(std::fs::read(root.join(format_backup(FORMAT_REQUIREMENTS)).join(&name)).unwrap(), bytes);
            if name != "project.json" {
                assert_eq!(std::fs::read(root.join(name)).unwrap(), bytes);
            }
        }

        project.apply(undo).unwrap();
        save(&project, root).unwrap();
        assert_eq!(format_of(root).unwrap(), FORMAT_REQUIREMENTS);
        assert_eq!(load(root).unwrap(), project);
        let path = root.join("requirements.json");
        std::fs::write(&path, br#"{"unknown": true}"#).unwrap();
        assert!(matches!(load(root), Err(ProjectError::Json { path: error_path, .. }) if error_path == path));
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(load(root), Err(ProjectError::Io { path: error_path, .. }) if error_path == path));

        let legacy = tempfile::tempdir().unwrap();
        save(&project, legacy.path()).unwrap();
        assert!(!legacy.path().join("requirements.json").exists());
        let legacy_path = legacy.path().join("requirements.json");
        std::fs::write(&legacy_path, b"{}").unwrap();
        assert!(matches!(load(legacy.path()), Err(ProjectError::Canonical { path, .. }) if path == legacy_path));
    }

    #[test]
    fn two_makers_products_with_one_number_save_and_load_by_id() {
        let mut p = ecad_model::sample::start_circuit().unwrap();
        let other = Part {
            id: ProductId::new(),
            manufacturer: "Other".into(),
            ..p.part_by_number("EX-CT-24DC").unwrap().clone()
        };
        p.apply(Command::AddPart(other.clone())).unwrap();
        let k1 = p.device_by_tag("-K1").unwrap().id;
        let mut parts = p.device(k1).unwrap().parts.clone();
        parts.push(PartRef::to(other.id, 2));
        p.apply(Command::SetDeviceParts { id: k1, parts }).unwrap();
        let dir = tempfile::tempdir().unwrap();
        save(&p, dir.path()).unwrap();
        assert!(!dir.path().join("parts.json").exists());
        let devices = std::fs::read_to_string(dir.path().join("devices.json")).unwrap();
        assert!(devices.contains(&format!("\"product\": \"{}\"", other.id.0)), "by id");
        assert!(devices.contains("\"number\": \"EX-CT-24DC\""), "the number beside it");
        let q = load(dir.path()).unwrap();
        assert_eq!(q, p);
        assert_eq!(q.parts_numbered("EX-CT-24DC").len(), 2);
        // No M9 data: written as format 2, readable by older versions (D45).
        assert_eq!(format_of(dir.path()).unwrap(), FORMAT_BASE);
    }

    #[test]
    fn only_a_saved_physical_cable_size_requires_format_13() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = ecad_model::sample::start_circuit().unwrap();
        save(&p, dir.path()).unwrap();
        let original_format = format_of(dir.path()).unwrap();
        assert!(original_format <= FORMAT_WORKSPACE_DETAILS);
        let id = ecad_model::CableId::new();
        let cable = Cable {
            id,
            tag: "-TEST-CABLE".into(),
            kind: "Fixture cable".into(),
            cores: 4,
            shielded: true,
            core_size: "1,5".into(),
        };
        assert!(p.apply(Command::AddCable(Cable { core_size: "-2".into(), ..cable.clone() })).is_err());
        p.apply(Command::AddCable(cable.clone())).unwrap();
        assert!(render(&p, FORMAT_WORKSPACE_DETAILS).is_err());
        save(&p, dir.path()).unwrap();
        assert_eq!(format_of(dir.path()).unwrap(), FORMAT_CABLE_CORE_SIZE);
        assert!(dir.path().join(".ecad/backup-before-format-13/cables.json").is_file());
        assert_eq!(load(dir.path()).unwrap().cables[&id], cable);
    }

    /// D45: format 2 projects stay format 2 until M9 data is saved; then format 3, with the
    /// format 2 files kept recoverable; never downgraded; a newer format refused.
    #[test]
    fn format_3_only_with_m9_data_with_a_backup_never_downgraded() {
        let p = ecad_model::conveyor::conveyor().unwrap();
        let dir = tempfile::tempdir().unwrap();
        save(&p, dir.path()).unwrap();
        assert_eq!(format_of(dir.path()).unwrap(), FORMAT_BASE);
        let untouched = std::fs::read(dir.path().join("project.json")).unwrap();
        save(&load(dir.path()).unwrap(), dir.path()).unwrap();
        assert_eq!(std::fs::read(dir.path().join("project.json")).unwrap(), untouched, "not rewritten");
        assert!(!dir.path().join(BACKUP).exists());
        assert!(format_3_note(&p, dir.path()).is_none());
        // M9 data: a library listed. The note comes first; the save upgrades, keeping the
        // original files.
        let mut m9 = load(dir.path()).unwrap();
        m9.apply(Command::SetLibraries(vec![ecad_model::product::LibraryRef {
            id: ecad_model::product::LibraryId(uuid::Uuid::new_v4()),
            name: "Company".into(),
            path: "../lib".into(),
        }]))
        .unwrap();
        assert!(format_3_note(&m9, dir.path()).unwrap().contains("format 3"));
        let before = committed_digest(dir.path());
        // An interrupted earlier migration left a staging folder: cleaned, then completed.
        std::fs::create_dir_all(dir.path().join(format!("{BACKUP}.ecad-new"))).unwrap();
        save(&m9, dir.path()).unwrap();
        assert_eq!(format_of(dir.path()).unwrap(), FORMAT_LIBRARY);
        assert_eq!(std::fs::read(dir.path().join(BACKUP).join("project.json")).unwrap(), untouched);
        assert!(dir.path().join(BACKUP).join("README.txt").exists());
        assert!(!dir.path().join(format!("{BACKUP}.ecad-new")).exists());
        assert_eq!(load(dir.path()).unwrap(), m9, "identities and content kept");
        // The revision changed: an approval of the format 2 revision can't be used.
        assert_ne!(committed_digest(dir.path()), before);
        // Never downgraded, even with the M9 data gone.
        save(&p, dir.path()).unwrap();
        assert_eq!(format_of(dir.path()).unwrap(), FORMAT_LIBRARY);
        // A newer format is refused, not read.
        let path = dir.path().join("project.json");
        let mut head: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        head["format"] = (FORMAT + 1).into();
        let text = serde_json::to_vec(&head).unwrap();
        std::fs::write(&path, text).unwrap();
        assert!(load(dir.path()).unwrap_err().to_string().contains("newer"));
    }

    fn committed_digest(dir: &Path) -> String {
        format!("{:?}", state::committed(dir).unwrap())
    }

    #[test]
    fn a_format_1_project_converts_on_load_and_is_saved_as_format_2() {
        let p = ecad_model::sample::with_plc().unwrap();
        let dir = tempfile::tempdir().unwrap();
        save(&p, dir.path()).unwrap();
        // Write it back as format 1 would have: parts.json without ids, devices by number,
        // dense page order, and no committed manifest (format 1 had none).
        let root = dir.path();
        std::fs::remove_dir_all(root.join(".ecad")).unwrap();
        let products: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(root.join("products.json")).unwrap()).unwrap();
        let parts: Vec<serde_json::Value> = products
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                let mut v = v.clone();
                v.as_object_mut().unwrap().remove("id");
                v
            })
            .collect();
        std::fs::write(root.join("parts.json"), serde_json::to_string_pretty(&parts).unwrap()).unwrap();
        std::fs::remove_file(root.join("products.json")).unwrap();
        let mut devices: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(root.join("devices.json")).unwrap()).unwrap();
        for d in devices.as_array_mut().unwrap() {
            for r in d.get_mut("parts").and_then(|v| v.as_array_mut()).into_iter().flatten() {
                r.as_object_mut().unwrap().remove("product");
            }
        }
        // Nodes back as the devices format 1 drew them with: a device per potential or
        // interruption, one per junction drawing; no nodes file.
        let nodes: Vec<NodeEntry> =
            serde_json::from_str(&std::fs::read_to_string(root.join("nodes.json")).unwrap()).unwrap();
        std::fs::remove_file(root.join("nodes.json")).unwrap();
        let stand_in = |n: &NodeEntry| DeviceId::from_u128(n.id.0.as_u128() ^ 1);
        for n in &nodes {
            devices
                .as_array_mut()
                .unwrap()
                .push(serde_json::json!({ "id": stand_in(n), "tag": n.name, "description": n.description }));
        }
        std::fs::write(root.join("devices.json"), serde_json::to_string_pretty(&devices).unwrap()).unwrap();
        // Wires back in the page files with their numbers and make, no wires file.
        let wires: Vec<serde_json::Value> =
            serde_json::from_str(&std::fs::read_to_string(root.join("wires.json")).unwrap()).unwrap();
        std::fs::remove_file(root.join("wires.json")).unwrap();
        // Designations back on the drawings, no terminals file.
        let terminals: Vec<TerminalEntry> =
            serde_json::from_str(&std::fs::read_to_string(root.join("terminals.json")).unwrap()).unwrap();
        std::fs::remove_file(root.join("terminals.json")).unwrap();
        for entry in std::fs::read_dir(root.join("pages")).unwrap() {
            let path = entry.unwrap().path();
            let mut page: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let graphics = page.as_object_mut().unwrap().remove("wires").unwrap_or_default();
            let connections: Vec<serde_json::Value> = graphics
                .as_array()
                .into_iter()
                .flatten()
                .map(|g| {
                    let w = wires.iter().find(|w| w["id"] == g["wire"]).unwrap();
                    let mut c = w.as_object().unwrap().clone();
                    c.remove("from");
                    c.remove("to");
                    c.insert("from".into(), g["from"].clone());
                    c.insert("to".into(), g["to"].clone());
                    if let Some(b) = g.get("bend") {
                        c.insert("bend".into(), b.clone());
                    }
                    serde_json::Value::Object(c)
                })
                .collect();
            page["connections"] = connections.into();
            for f in page["functions"].as_array_mut().unwrap() {
                if let Some(node) = f.as_object_mut().unwrap().remove("node") {
                    let n = nodes.iter().find(|n| serde_json::to_value(n.id).unwrap() == node).unwrap();
                    f["device"] = serde_json::to_value(stand_in(n)).unwrap();
                }
                let Some(map) = f.as_object_mut().unwrap().remove("terminals") else { continue };
                let mut designations = serde_json::Map::new();
                for (point, id) in map.as_object().unwrap() {
                    let t = terminals.iter().find(|t| serde_json::to_value(t.id).unwrap() == *id).unwrap();
                    if t.designation != *point {
                        designations.insert(point.clone(), t.designation.clone().into());
                    }
                }
                if !designations.is_empty() {
                    f["designations"] = designations.into();
                }
                // A channel's typed data back as the drawing's properties.
                for (_, id) in map.as_object().unwrap() {
                    let t = terminals.iter().find(|t| serde_json::to_value(t.id).unwrap() == *id).unwrap();
                    if let Some(c) = &t.channel {
                        for (k, v) in [("address", &c.address), ("symbol", &c.symbol), ("comment", &c.comment)] {
                            if !v.is_empty() {
                                f["properties"][k] = v.clone().into();
                            }
                        }
                    }
                }
            }
            std::fs::write(&path, serde_json::to_string_pretty(&page).unwrap()).unwrap();
        }
        let mut head: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(root.join("project.json")).unwrap()).unwrap();
        head["format"] = 1.into();
        let n = head["pages"].as_array().unwrap().len();
        for (i, page) in head["pages"].as_array_mut().unwrap().iter_mut().enumerate() {
            page["order"] = (n - 1 - i).into();
        }
        std::fs::write(root.join("project.json"), serde_json::to_string_pretty(&head).unwrap()).unwrap();
        assert_eq!(format_of(root).unwrap(), 1);
        assert!(upgrade_note(root).is_some_and(|n| n.contains("format 2")));

        let q = load(root).unwrap();
        // Same products (ids from their numbers), same device parts, pages in format 1's order
        // with sparse keys.
        assert_eq!(q.parts, p.parts);
        assert_eq!(q.devices, p.devices);
        assert_eq!(q.terminals, p.terminals, "terminals from the drawings' designations, same ids");
        // Node drawings show nodes again, now with the ids of their stand-in devices; every
        // other drawing is as it was, and the potentials are the same.
        let devices_only = |p: &Project| -> Vec<ecad_model::Function> {
            p.functions.values().filter(|f| f.node.is_none()).cloned().collect()
        };
        assert_eq!(devices_only(&q), devices_only(&p));
        assert_eq!(q.nodes.len(), p.nodes.len());
        let names = |p: &Project| {
            let mut n: Vec<Vec<String>> = p.potentials().into_iter().map(|p| p.names).collect();
            n.sort();
            n
        };
        assert_eq!(names(&q), names(&p));
        let names: Vec<_> = q.pages_in_order().iter().map(|pg| pg.name.clone()).collect();
        let mut want: Vec<_> = p.pages_in_order().iter().map(|pg| pg.name.clone()).collect();
        want.reverse();
        assert_eq!(names, want);
        assert!(q.pages.values().all(|pg| pg.order % PAGE_STEP == 0 && pg.order > 0));
        // Converting twice gives the same project.
        assert_eq!(load(root).unwrap(), q);
        save(&q, root).unwrap();
        assert_eq!(format_of(root).unwrap(), 2);
        assert_eq!(upgrade_note(root), None);
        assert!(!root.join("parts.json").exists(), "format 1's catalogue file is replaced");
        assert_eq!(load(root).unwrap(), q);
    }

    /// Two revisions of one project: `a`, then `b` with a page, its devices and wires gone
    /// and a device added, so a mix of their files would not load as either.
    fn two_revisions() -> (Project, Project) {
        let a = ecad_model::sample::with_plc().unwrap();
        let mut b = a.clone();
        let last = b.pages_in_order().last().unwrap().id;
        let on_last: Vec<_> = b.functions_on(last).map(|f| (f.id, f.device)).collect();
        let mut cmds: Vec<Command> = on_last.iter().map(|(f, _)| Command::Unplace(*f)).collect();
        cmds.push(Command::RemovePage(last));
        b.apply(Command::Batch(cmds)).unwrap();
        let orphans: Vec<_> = on_last.iter().map(|(_, d)| *d).filter(|d| b.functions_of(*d).next().is_none()).collect();
        for d in orphans {
            if b.devices.contains_key(&d) {
                b.apply(Command::RemoveDevice(d)).unwrap();
            }
        }
        b.apply(Command::AddDevice(ecad_model::Device::new(ecad_model::DeviceId::new(), "-K77", "added"))).unwrap();
        // And an underlay behind the first page: its file is part of the same save.
        let first = b.pages_in_order()[0].id;
        let shapes = ecad_model::underlay::UnderlayShapes {
            lines: vec![vec![Point::new(0.0, 0.0), Point::new(10.0, 10.0)]],
            fills: Vec::new(),
            width: 10.0,
            height: 10.0,
        };
        let u = ecad_model::underlay::Underlay {
            source: "old.dwg".into(),
            shapes: std::sync::Arc::new(shapes),
            at: Point::new(0.0, 0.0),
            scale: 1.0,
            visible: true,
            units: Default::default(),
            units_from: Default::default(),
        };
        b.apply(Command::SetUnderlay { page: first, underlay: Some(Box::new(u)) }).unwrap();
        (a, b)
    }

    /// A project with a functional module instance (M16) bound to two potentials.
    fn with_module() -> (Project, Project) {
        use ecad_model::modules::{Configuration, Resolved, TemplateRef, instantiate};
        use ecad_model::{Endpoint, NodeEntry, NodeId, NodeKind};
        let mut a = Project::new("Modules");
        a.apply(Command::AddPage(ecad_model::Page::new("1", 0))).unwrap();
        let (command, common) = (NodeId(uuid::Uuid::from_u128(1)), NodeId(uuid::Uuid::from_u128(2)));
        a.apply(Command::AddNode(NodeEntry::new(command, NodeKind::Potential, "Command"))).unwrap();
        a.apply(Command::AddNode(NodeEntry::new(common, NodeKind::Potential, "Common"))).unwrap();
        let lamp = ecad_model::templates::standard::get("iec.lamp", 1).unwrap();
        let definition = serde_json::from_value(serde_json::json!({
            "name": "example.signal", "revision": 1, "title": "Signal lamp unit",
            "interfaces": {"command": {"kind": "either"}, "m": {"kind": "either"}},
            "circuits": {"lamp": {"template": TemplateRef::to(&lamp).unwrap(), "ports": {
                "command": {"type": "interface", "name": "command"}, "M": {"type": "interface", "name": "m"}}}}
        }))
        .unwrap();
        let resolved = Resolved { definition, templates: [("iec.lamp@1".to_owned(), lamp)].into() };
        let configuration = Configuration {
            designation: "S1".into(),
            bindings: [("command".to_owned(), Endpoint::Node(command)), ("m".to_owned(), Endpoint::Node(common))]
                .into(),
            ..Default::default()
        };
        let (cmd, _) = instantiate(&a, resolved, uuid::Uuid::from_u128(0x16), configuration).unwrap();
        let mut b = a.clone();
        b.apply(cmd).unwrap();
        (a, b)
    }

    #[test]
    fn native_cad_needs_format_10_saves_atomically_and_reloads_identically() {
        let a = ecad_model::sample::start_circuit().unwrap();
        let b = ecad_model::sample::with_cad().unwrap();
        let dir = tempfile::tempdir().unwrap();
        save(&a, dir.path()).unwrap();
        let old_format = format_of(dir.path()).unwrap();
        assert!(old_format < FORMAT_CAD, "no CAD, no upgrade");
        save(&b, dir.path()).unwrap();
        assert_eq!(format_of(dir.path()).unwrap(), FORMAT_CAD);
        assert!(dir.path().join(format_backup(FORMAT_CAD)).join("project.json").is_file());
        assert!(dir.path().join("cad.json").is_file());
        let loaded = load(dir.path()).unwrap();
        assert!(loaded == b);
        assert_eq!(loaded.content_hash().unwrap(), b.content_hash().unwrap());
        // The image is in the object store, named by its SHA-256, nowhere else.
        let image = b.cad.image_objects(&b.annotations).into_iter().next().unwrap();
        assert!(objects::read(dir.path(), &image).unwrap().is_some());
        // Deterministic bytes.
        let again = tempfile::tempdir().unwrap();
        save(&loaded, again.path()).unwrap();
        for f in store::project_files(dir.path()).unwrap() {
            assert_eq!(
                std::fs::read(dir.path().join(&f)).unwrap(),
                std::fs::read(again.path().join(&f)).unwrap(),
                "{f}"
            );
        }
        // Removing every annotation, layer and block deletes cad.json; the format stays.
        let mut emptied = loaded.clone();
        emptied.apply(Command::SetCad { cad: Box::default(), annotations: Default::default() }).unwrap();
        save(&emptied, again.path()).unwrap();
        assert!(!again.path().join("cad.json").exists());
        // The image is no longer referenced, so it isn't part of the project any more (M9).
        emptied.objects.clear();
        assert!(load(again.path()).unwrap() == emptied);
        // A format 9 folder with CAD data is refused, not read partially; so is a tampered file.
        let old = tempfile::tempdir().unwrap();
        save(&b, old.path()).unwrap();
        let text = std::fs::read_to_string(old.path().join("project.json")).unwrap();
        std::fs::write(old.path().join("project.json"), text.replace("\"format\": 10", "\"format\": 9")).unwrap();
        assert!(load(old.path()).is_err());
        let bad = tempfile::tempdir().unwrap();
        save(&b, bad.path()).unwrap();
        let text = std::fs::read_to_string(bad.path().join("cad.json")).unwrap();
        std::fs::write(bad.path().join("cad.json"), text.replacen("\"line_weight\": 25", "\"line_weight\": 33", 1))
            .unwrap();
        assert!(load(bad.path()).is_err(), "an invalid line weight is refused on load");
        // An interrupted save: the old or the new project, never a mix.
        let (mut saw_old, mut saw_new) = (false, false);
        for n in 0.. {
            let dir = tempfile::tempdir().unwrap();
            save(&a, dir.path()).unwrap();
            store::FAIL_AT.with(|f| f.set(Some(n)));
            let result = save(&b, dir.path());
            store::FAIL_AT.with(|f| f.set(None));
            if result.is_ok() {
                assert!(load(dir.path()).unwrap() == b);
                break;
            }
            let back = load(dir.path()).unwrap_or_else(|e| panic!("step {n}: {e}"));
            if back == a {
                saw_old = true;
            } else {
                assert!(back == b, "step {n}");
                saw_new = true;
            }
        }
        assert!(saw_old && saw_new);
    }

    #[test]
    fn modules_need_format_9_save_atomically_and_reload_identically() {
        let (a, b) = with_module();
        let dir = tempfile::tempdir().unwrap();
        save(&a, dir.path()).unwrap();
        assert_eq!(format_of(dir.path()).unwrap(), FORMAT_BASE, "no module, no upgrade");
        assert!(!dir.path().join("modules.json").exists());
        save(&b, dir.path()).unwrap();
        assert_eq!(format_of(dir.path()).unwrap(), FORMAT_MODULES);
        assert!(dir.path().join(format_backup(FORMAT_MODULES)).join("project.json").is_file());
        let loaded = load(dir.path()).unwrap();
        assert_eq!(loaded, b);
        // Deterministic bytes.
        let again = tempfile::tempdir().unwrap();
        save(&loaded, again.path()).unwrap();
        for f in ["modules.json", "circuit-templates.json", "structure.json"] {
            assert_eq!(std::fs::read(dir.path().join(f)).unwrap(), std::fs::read(again.path().join(f)).unwrap(), "{f}");
        }
        // A format 8 folder refuses modules.json; a format 9 folder without modules keeps it empty.
        let old = tempfile::tempdir().unwrap();
        save(&b, old.path()).unwrap();
        let text = std::fs::read_to_string(old.path().join("project.json")).unwrap();
        std::fs::write(old.path().join("project.json"), text.replace("\"format\": 9", "\"format\": 8")).unwrap();
        assert!(load(old.path()).is_err());
        // An interrupted save: the old or the new project, never a mix.
        let (mut saw_old, mut saw_new) = (false, false);
        for n in 0.. {
            let dir = tempfile::tempdir().unwrap();
            save(&a, dir.path()).unwrap();
            store::FAIL_AT.with(|f| f.set(Some(n)));
            let result = save(&b, dir.path());
            store::FAIL_AT.with(|f| f.set(None));
            if result.is_ok() {
                assert_eq!(load(dir.path()).unwrap(), b);
                break;
            }
            let back = load(dir.path()).unwrap_or_else(|e| panic!("step {n}: {e}"));
            if back == a {
                saw_old = true;
            } else {
                assert_eq!(back, b, "step {n}");
                saw_new = true;
            }
        }
        assert!(saw_old && saw_new);
    }

    #[test]
    fn a_save_stopped_at_any_step_loads_as_the_old_or_the_new_project() {
        let (a, b) = two_revisions();
        let (a_dir, b_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        save(&a, a_dir.path()).unwrap();
        save(&b, b_dir.path()).unwrap();
        let (old, new) = (load(a_dir.path()).unwrap(), load(b_dir.path()).unwrap());
        assert_ne!(old, new);
        let (mut saw_old, mut saw_new) = (false, false);
        for n in 0.. {
            let dir = tempfile::tempdir().unwrap();
            save(&a, dir.path()).unwrap();
            store::FAIL_AT.with(|f| f.set(Some(n)));
            let result = save(&b, dir.path());
            store::FAIL_AT.with(|f| f.set(None));
            if result.is_ok() {
                assert_eq!(load(dir.path()).unwrap(), new);
                assert!(n > 5, "the save took {n} steps");
                break;
            }
            // Loading finishes or undoes the save: one whole revision, never a mix.
            let back = load(dir.path()).unwrap_or_else(|e| panic!("step {n}: {e}"));
            if back == old {
                saw_old = true;
            } else {
                assert_eq!(back, new, "step {n}");
                saw_new = true;
            }
            assert!(!dir.path().join(store::JOURNAL).exists() && !store::has_staged(dir.path()).unwrap());
            // And the folder takes the next save.
            save(&b, dir.path()).unwrap();
            assert_eq!(load(dir.path()).unwrap(), new);
        }
        assert!(saw_old && saw_new, "failures before and after the journal were both tried");
    }

    #[test]
    fn interrupted_generation_commits_its_drawings_wires_and_generation_record_together() {
        use ecad_model::templates::{Configuration, instantiate, standard};
        use ecad_model::{DeviceId, Endpoint, NodeId, NodeKind};
        let mut before = ecad_model::sample::start_circuit().unwrap();
        let template = standard::get("iec.lamp", 1).unwrap();
        let mut config = Configuration::default();
        for port in template.ports.keys() {
            let id = NodeId::new();
            before.apply(Command::AddNode(NodeEntry::new(id, NodeKind::Potential, port))).unwrap();
            config.ports.insert(port.clone(), Endpoint::Node(id));
        }
        let id = DeviceId::from_u128(130).0;
        let (cmd, _) = instantiate(&before, template, id, config).unwrap();
        before.apply(cmd).unwrap();
        let plan = ecad_model::generation::plan_template_page(&before, id, Some(ecad_model::sample::PAGE_1)).unwrap();
        assert!(plan.undrawn_wires.is_empty());
        let mut after = before.clone();
        after.apply(Command::Batch(plan.commands)).unwrap();
        let hashes = [before.content_hash().unwrap(), after.content_hash().unwrap()];
        let mut observed = [false; 2];
        for step in 0..200 {
            let folder = tempfile::tempdir().unwrap();
            save(&before, folder.path()).unwrap();
            store::FAIL_AT.with(|f| f.set(Some(step)));
            let result = save(&after, folder.path());
            store::FAIL_AT.with(|f| f.set(None));
            let loaded = load(folder.path()).unwrap_or_else(|error| panic!("step {step}: {error}"));
            let hash = loaded.content_hash().unwrap();
            let version = hashes
                .iter()
                .position(|known| *known == hash)
                .unwrap_or_else(|| panic!("step {step}: mixed generation {hash}"));
            assert!(state::verify(folder.path(), &state::Quiet).unwrap().clean(), "step {step}");
            if result.is_ok() {
                assert_eq!(version, 1);
                break;
            }
            observed[version] = true;
        }
        assert_eq!(observed, [true, true]);
    }

    #[test]
    fn an_interrupted_removal_of_structure_json_is_one_generation_or_the_other() {
        // M8 review: a save that drops `structure.json` (the structure undone) is transactional
        // with the manifest and the retained objects: at every injected failure the folder
        // reopens at the old generation (the file there, listed, its object retained) or the
        // new one (gone, unlisted), and verifies clean either way.
        let plain = ecad_model::sample::start_circuit().unwrap();
        let mut structured = plain.clone();
        let id = ecad_model::SectionId::new();
        structured.apply(Command::AddSection(ecad_model::structure::Section::new(id, "A", None))).unwrap();
        let (mut saw_old, mut saw_new) = (false, false);
        for n in 0.. {
            let dir = tempfile::tempdir().unwrap();
            save(&structured, dir.path()).unwrap();
            let old = state::committed(dir.path()).unwrap();
            store::FAIL_AT.with(|f| f.set(Some(n)));
            let result = save(&plain, dir.path());
            store::FAIL_AT.with(|f| f.set(None));
            let back = load(dir.path()).unwrap_or_else(|e| panic!("step {n}: {e}"));
            let v = state::verify(dir.path(), &state::Quiet).unwrap();
            assert!(v.clean(), "step {n}: {}", v.summary());
            let manifest = state::read_manifest(dir.path()).unwrap().unwrap();
            let present = dir.path().join("structure.json").exists();
            if state::committed(dir.path()).unwrap() == old {
                assert!(result.is_err(), "step {n}");
                assert_eq!(back, structured, "step {n}");
                assert!(present && manifest.files.contains_key("structure.json"), "step {n}");
                let object = dir.path().join(state::OBJECTS).join(&manifest.files["structure.json"].sha256);
                assert!(object.exists(), "step {n}: the committed file is retained");
                saw_old = true;
            } else {
                assert_eq!(back, plain, "step {n}");
                assert!(!present && !manifest.files.contains_key("structure.json"), "step {n}");
                saw_new = true;
            }
            if result.is_ok() {
                break;
            }
            assert!(n < 500);
        }
        assert!(saw_old && saw_new);
    }

    #[test]
    fn an_interrupted_commit_with_workflow_files_is_one_generation_or_the_other() {
        // An approval consumed with its change and record: at every injected failure the
        // folder reopens at the old generation (approval issued, no record) or the new one
        // (consumed, record present), and verifies clean either way.
        let (a, b) = two_revisions();
        let issued = br#"{"state":"issued"}"#.to_vec();
        let consumed = br#"{"state":"consumed"}"#.to_vec();
        let record = br#"{"outcome":"applied"}"#.to_vec();
        let (mut saw_old, mut saw_new) = (false, false);
        for n in 0.. {
            let dir = tempfile::tempdir().unwrap();
            save(&a, dir.path()).unwrap();
            state::commit_workflow(dir.path(), vec![("approvals/x.json".into(), issued.clone())]).unwrap();
            let old = state::committed(dir.path()).unwrap();
            let extras = state::Extras {
                workflow: vec![
                    ("approvals/x.json".into(), consumed.clone()),
                    ("changes/r.json".into(), record.clone()),
                ],
                ..Default::default()
            };
            store::FAIL_AT.with(|f| f.set(Some(n)));
            let result = save_with(&b, dir.path(), None, extras);
            store::FAIL_AT.with(|f| f.set(None));
            let back = load(dir.path()).unwrap_or_else(|e| panic!("step {n}: {e}"));
            let v = state::verify(dir.path(), &state::Quiet).unwrap();
            assert!(v.clean(), "step {n}: {}", v.summary());
            let now = state::committed(dir.path()).unwrap();
            let approval = std::fs::read(dir.path().join("approvals/x.json")).unwrap();
            if now == old {
                assert!(result.is_err());
                assert_eq!(back, a, "step {n}");
                assert_eq!(approval, issued, "step {n}: the approval is still unused");
                assert!(!dir.path().join("changes/r.json").exists(), "step {n}");
                saw_old = true;
            } else {
                assert_eq!(now.generation, old.generation + 1, "step {n}");
                assert_eq!(back, b, "step {n}");
                assert_eq!(approval, consumed, "step {n}");
                assert_eq!(std::fs::read(dir.path().join("changes/r.json")).unwrap(), record, "step {n}");
                saw_new = true;
            }
            if result.is_ok() {
                assert!(n > 5, "the commit took {n} steps");
                break;
            }
            assert!(n < 500);
        }
        assert!(saw_old && saw_new);
    }

    #[test]
    fn locked_apply_recovers_a_published_journal_and_reports_actual_outcome() {
        let (a, b) = two_revisions();
        let mut saw_recovered = false;
        for n in 0..500 {
            let dir = tempfile::tempdir().unwrap();
            save(&a, dir.path()).unwrap();
            let lock = store::Lock::take(dir.path()).unwrap();
            let record = ("changes/test.json".into(), b"{}".to_vec());
            store::FAIL_AT.with(|f| f.set(Some(n)));
            let result =
                save_locked(&b, dir.path(), state::Extras { workflow: vec![record.clone()], ..Default::default() });
            let injected = store::FAIL_AT.with(|f| f.replace(None)).is_none();
            drop(lock);
            let back = load(dir.path()).unwrap();
            if result.is_ok() {
                assert_eq!(back, b);
                assert_eq!(state::read_workflow(dir.path(), &record.0).unwrap(), record.1);
                saw_recovered |= injected;
                if !injected {
                    break;
                }
            } else {
                assert_eq!(back, a);
                assert!(!dir.path().join(&record.0).exists());
            }
        }
        assert!(saw_recovered);
    }

    #[test]
    fn a_failure_while_recovering_is_recovered_next_time() {
        let (a, b) = two_revisions();
        let dir = tempfile::tempdir().unwrap();
        save(&a, dir.path()).unwrap();
        // Stop just after the journal: the files are staged and the save has happened.
        let staged = store::project_files(dir.path()).unwrap().len();
        let mut n = 0;
        loop {
            store::FAIL_AT.with(|f| f.set(Some(n)));
            let r = save(&b, dir.path());
            store::FAIL_AT.with(|f| f.set(None));
            assert!(r.is_err(), "no step after the journal was found");
            if dir.path().join(store::JOURNAL).exists() {
                break;
            }
            n += 1;
            assert!(n < 100 + staged);
        }
        // Recovery itself fails at its first step, then succeeds.
        store::FAIL_AT.with(|f| f.set(Some(0)));
        assert!(load(dir.path()).is_err());
        store::FAIL_AT.with(|f| f.set(None));
        assert_eq!(load(dir.path()).unwrap().device_by_tag("-K77").unwrap().description, "added");
    }

    #[test]
    fn a_save_from_a_stale_copy_is_refused_and_a_clean_save_changes_nothing() {
        let (a, b) = two_revisions();
        let dir = tempfile::tempdir().unwrap();
        save(&a, dir.path()).unwrap();
        let (mine, seen) = load_checked(dir.path()).unwrap();
        let (_, theirs_seen) = load_checked(dir.path()).unwrap();
        // Someone else saves first.
        let after_theirs = save_checked(&b, dir.path(), Some(theirs_seen)).unwrap();
        let e = save_checked(&mine, dir.path(), Some(seen)).unwrap_err();
        assert!(matches!(e, ProjectError::Changed(_)), "{e}");
        assert_eq!(fingerprint(dir.path()).unwrap(), after_theirs, "the folder wasn't touched");
        assert_eq!(load(dir.path()).unwrap().device_by_tag("-K77").map(|d| d.tag.clone()), Some("-K77".into()));
        // Saving what is already there writes nothing.
        let before = std::fs::metadata(dir.path().join("devices.json")).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let again = save_checked(&load(dir.path()).unwrap(), dir.path(), Some(after_theirs)).unwrap();
        assert_eq!(again, after_theirs);
        assert_eq!(std::fs::metadata(dir.path().join("devices.json")).unwrap().modified().unwrap(), before);
    }

    #[test]
    fn one_saver_at_a_time_and_a_crashed_savers_lock_is_taken_over() {
        let p = ecad_model::sample::start_circuit().unwrap();
        let dir = tempfile::tempdir().unwrap();
        save(&p, dir.path()).unwrap();
        let held = store::Lock::take(dir.path()).unwrap();
        assert!(matches!(save(&p, dir.path()), Err(ProjectError::Busy(_))));
        drop(held);
        // An old file without an OS lock does not block the next save.
        let lock = std::fs::OpenOptions::new().write(true).open(dir.path().join(store::LOCK)).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        lock.set_modified(old).unwrap();
        drop(lock);
        let held = store::Lock::take(dir.path()).unwrap();
        // An old file with a live OS lock must never be stolen.
        assert!(matches!(save(&p, dir.path()), Err(ProjectError::Busy(_))));
        drop(held);
        save(&p, dir.path()).unwrap();
        assert!(dir.path().join(store::LOCK).exists());
    }

    use ecad_model::sample::start_circuit;

    #[test]
    fn save_then_load_gives_the_same_project() {
        let dir = tempfile::tempdir().unwrap();
        let original = start_circuit().unwrap();
        save(&original, dir.path()).unwrap();
        assert_eq!(load(dir.path()).unwrap(), original);
        // Everything the samples use survives too: parts, terminals, PLC properties, the
        // sheet's rows, the title block and page subtitles.
        let plc = ecad_model::sample::with_plc().unwrap();
        let other = tempfile::tempdir().unwrap();
        save(&plc, other.path()).unwrap();
        assert_eq!(load(other.path()).unwrap(), plc);
        // The reference project: contact blocks, bridges, mirrored drawings, the layout page.
        let mut reference = ecad_model::reference::reference_project().unwrap();
        reference.wire_length_settings = ecad_model::WireLengthSettings { spare_per_end: 200.0, round_to: 100.0 };
        let third = tempfile::tempdir().unwrap();
        save(&reference, third.path()).unwrap();
        assert_eq!(load(third.path()).unwrap(), reference);
        // Saving again writes identical bytes (stable order, no timestamps).
        let first = std::fs::read(dir.path().join("devices.json")).unwrap();
        save(&load(dir.path()).unwrap(), dir.path()).unwrap();
        assert_eq!(std::fs::read(dir.path().join("devices.json")).unwrap(), first);
    }

    /// The content hash and the derived connectivity (terminal and node ids, the netlist) come
    /// back the same after a save and load.
    #[test]
    fn content_hash_and_netlist_survive_a_save_and_load() {
        use ecad_model::sample;
        for p in [
            sample::start_circuit(),
            sample::with_potentials(),
            sample::with_terminals(),
            sample::with_plc(),
            sample::with_power(),
            ecad_model::reference::reference_project(),
        ] {
            let p = p.unwrap();
            let dir = tempfile::tempdir().unwrap();
            save(&p, dir.path()).unwrap();
            let back = load(dir.path()).unwrap();
            assert_eq!(back.content_hash().unwrap(), p.content_hash().unwrap(), "{}", p.name);
            assert_eq!(back.connectivity(), p.connectivity(), "{}", p.name);
            assert_eq!(back.netlist(), p.netlist(), "{}", p.name);
        }
    }

    #[test]
    fn wire_length_settings_out_of_range_are_rejected_on_load() {
        let dir = tempfile::tempdir().unwrap();
        save(&start_circuit().unwrap(), dir.path()).unwrap();
        let path = dir.path().join("project.json");
        let mut head: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        for bad in [
            serde_json::json!({"spare_per_end": -500.0, "round_to": 50.0}),
            serde_json::json!({"spare_per_end": 150.0, "round_to": -1.0}),
            serde_json::json!({"spare_per_end": 1e300, "round_to": 1e-300}),
        ] {
            head["wire_lengths"] = bad;
            std::fs::write(&path, serde_json::to_vec(&head).unwrap()).unwrap();
            let e = load(dir.path()).unwrap_err().to_string();
            assert!(e.contains("project.json") && e.contains("spare length"), "{e}");
        }
        head["wire_lengths"] = serde_json::json!({"spare_per_end": 0.0, "round_to": 0.0});
        std::fs::write(&path, serde_json::to_vec(&head).unwrap()).unwrap();
        assert_eq!(load(dir.path()).unwrap().wire_length_settings.round_to, 0.0);
    }

    #[test]
    fn an_underlay_is_saved_in_its_own_file_and_goes_when_removed() {
        use ecad_model::underlay::{Underlay, UnderlayShapes};
        let mut p = start_circuit().unwrap();
        let page = p.pages_in_order()[0].id;
        let shapes = UnderlayShapes {
            lines: vec![vec![Point::new(0.0, 0.0), Point::new(12.5, 0.25)]],
            fills: vec![[Point::new(0.0, 0.0), Point::new(1.0, 0.0), Point::new(0.0, 1.0)]],
            width: 12.5,
            height: 1.0,
        };
        let u = Underlay {
            source: "old.dxf".into(),
            shapes: std::sync::Arc::new(shapes),
            at: Point::new(5.0, 6.0),
            scale: 2.0,
            visible: false,
            units: ecad_model::underlay::Units::Inches,
            units_from: ecad_model::underlay::UnitsFrom::File,
        };
        p.apply(Command::SetUnderlay { page, underlay: Some(Box::new(u.clone())) }).unwrap();
        let dir = tempfile::tempdir().unwrap();
        save(&p, dir.path()).unwrap();
        let file = dir.path().join("underlays").join(format!("{}.json", page.0));
        assert!(std::fs::read_to_string(&file).unwrap().starts_with("{\"source\":\"old.dxf\""));
        assert_eq!(load(dir.path()).unwrap().underlays.get(&page), Some(&u));
        // The content hash covers the underlay and survives the round trip.
        let with = p.content_hash().unwrap();
        assert_eq!(load(dir.path()).unwrap().content_hash().unwrap(), with);
        assert_ne!(with, start_circuit().unwrap().content_hash().unwrap());
        p.apply(Command::SetUnderlay { page, underlay: None }).unwrap();
        save(&p, dir.path()).unwrap();
        assert!(!file.exists());
        assert!(load(dir.path()).unwrap().underlays.is_empty());
        // A hand-edited file breaking the rules is refused with its name.
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let bad = r#"{"source":"x","at":[0,0],"scale":0,"visible":true,"width":1,"height":1,"lines":[],"fills":[]}"#;
        std::fs::write(&file, bad).unwrap();
        let e = load(dir.path()).unwrap_err().to_string();
        assert!(e.contains("underlays") && e.contains("scale above 0"), "{e}");
        // A file too big is refused before it is read whole (a sparse file: no disk used).
        let f = std::fs::File::create(&file).unwrap();
        f.set_len(MAX_UNDERLAY_FILE as u64 + 1).unwrap();
        drop(f);
        assert!(matches!(load(dir.path()), Err(ProjectError::TooBig { .. })));
        // And the fingerprint reads it in pieces without trouble.
        fingerprint(dir.path()).unwrap();
    }

    #[test]
    fn a_bounded_read_takes_up_to_the_limit_and_no_more() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        std::fs::write(&path, [7u8; 100]).unwrap();
        assert_eq!(read_bounded(&path, 100).unwrap().len(), 100);
        assert!(matches!(read_bounded(&path, 99), Err(ProjectError::TooBig { .. })));
        assert!(matches!(read_bounded(&dir.path().join("missing"), 10), Err(ProjectError::Io { .. })));
    }

    #[test]
    fn removed_pages_lose_their_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = start_circuit().unwrap();
        save(&p, dir.path()).unwrap();
        assert_eq!(std::fs::read_dir(dir.path().join("pages")).unwrap().count(), 1);
        let ids: Vec<_> = p.functions.keys().copied().collect();
        for f in ids {
            p.apply(Command::Unplace(f)).unwrap();
        }
        p.pages.clear();
        save(&p, dir.path()).unwrap();
        assert_eq!(std::fs::read_dir(dir.path().join("pages")).unwrap().count(), 0);
    }

    #[test]
    fn a_broken_file_is_rejected_with_its_path() {
        let dir = tempfile::tempdir().unwrap();
        save(&start_circuit().unwrap(), dir.path()).unwrap();
        let devices = dir.path().join("devices.json");
        let text = std::fs::read_to_string(&devices).unwrap().replace("\"-S1\"", "\"-K1\"");
        std::fs::write(&devices, text).unwrap();
        let err = load(dir.path()).unwrap_err().to_string();
        assert!(err.contains("devices.json") && err.contains("-K1"), "{err}");
    }

    #[test]
    fn projects_saved_before_sheets_get_one_around_their_drawing() {
        let dir = tempfile::tempdir().unwrap();
        let original = start_circuit().unwrap();
        save(&original, dir.path()).unwrap();
        let head = dir.path().join("project.json");
        let mut json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&head).unwrap()).unwrap();
        json.as_object_mut().unwrap().remove("sheet");
        std::fs::write(&head, json.to_string()).unwrap();
        let loaded = load(dir.path()).unwrap();
        assert_eq!(loaded.sheet, original.sheet, "the same placement the sample itself uses");
    }

    #[test]
    fn the_catalogue_is_saved_and_required_in_format_2() {
        let dir = tempfile::tempdir().unwrap();
        let original = start_circuit().unwrap();
        assert_eq!(original.parts.len(), 3);
        save(&original, dir.path()).unwrap();
        assert!(dir.path().join("products.json").exists());
        assert_eq!(load(dir.path()).unwrap(), original);
        // A format 2 project with no products still requires its canonical empty file.
        let mut old = original.clone();
        for d in old.devices.values_mut() {
            d.parts.clear();
        }
        old.parts.clear();
        save(&old, dir.path()).unwrap();
        std::fs::remove_file(dir.path().join("products.json")).unwrap();
        assert!(load(dir.path()).is_err(), "format 2 requires its product file, even when empty");
    }

    #[test]
    fn symbol_ids_must_be_safe_file_names() {
        assert_eq!(symbol_file_name("iec.coil").unwrap(), "iec.coil.json");
        assert!(symbol_file_name("../evil").is_err());
        assert!(symbol_file_name("").is_err());
    }
}
