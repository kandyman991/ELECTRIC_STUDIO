//! Electric Studio: the editor application, a thin egui shell over `ecad_editor::Session`.
//!
//! Usage: `electric-studio [project-dir]`. Without a folder it opens (or creates) the
//! sample project in `~/ElectricStudio/Sample`.
//!
//! This shell only turns egui input into `UiEvent`s and paints the `Frame` it gets back. All
//! behaviour lives in `ecad-editor` (AGENTS.md rule 6).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use ecad_editor::{
    Button, Choice, Frame, KeyName, Marker, Overlay, Primitive, RenumberScope, RenumberingInfo, SelectionInfo, Session,
    Shape, UiEvent, Viewport,
};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use std::path::PathBuf;

mod assistant;
mod cad;
mod geometry;
mod machine;
mod machine_wiring;
mod modules;
mod motor_ratings;
mod requirements;
mod terminal_diagram;

const BG: [u8; 3] = [30, 33, 39];
const ACCENT: Color32 = Color32::from_rgb(64, 156, 255);
const TARGET: Color32 = Color32::from_rgb(255, 170, 40);
const START: Color32 = Color32::from_rgb(80, 220, 120);
const QUIET: Color32 = Color32::from_rgb(140, 150, 165);
const ERROR: Color32 = Color32::from_rgb(240, 90, 90);
const WARNING: Color32 = Color32::from_rgb(230, 180, 60);

fn default_dir() -> PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).unwrap_or_default();
    PathBuf::from(home).join("ElectricStudio").join("Sample")
}

struct App {
    session: Session,
    base: Vec<Primitive>,
    /// The raster images on the shown page (C1) and their textures by object.
    images: Vec<ecad_view::CanvasImage>,
    textures: std::collections::BTreeMap<String, egui::TextureHandle>,
    /// The modifiers last sent to the session.
    modifiers: (bool, bool),
    revision: Option<u64>,
    size: Vec2,
    /// Side-panel edit buffers, reset when the selection changes.
    fields: Fields,
    page_fields: PageFields,
    /// Focus the selected object's first inspector field after a context-menu request.
    focus_selection_properties: bool,
    /// The shown page's underlay placement being edited: (key, x, y, scale).
    underlay_fields: (Option<String>, f64, f64, f64),
    /// Units for the next underlay import: `None` takes the file's own.
    underlay_units: Option<ecad_model::underlay::Units>,
    /// The parts catalogue window.
    show_parts: bool,
    /// Whether the checks panel is open.
    show_checks: bool,
    /// Filter text of the symbol library.
    symbol_filter: String,
    /// The layout page's plate size being edited: (for which size, width, height).
    plate: (String, String, String),
    /// The cables window, its edit buffers by cable, and the new-cable row.
    show_cables: bool,
    cable_edits: std::collections::BTreeMap<String, CableEdit>,
    new_cable: CableEdit,
    black_box: BoxFields,
    /// Whether the project settings window is open, and its buffers.
    show_project: bool,
    project_fields: ProjectFields,
    /// Edit buffers for catalogue rows: number → (manufacturer, description).
    part_edits: std::collections::BTreeMap<ecad_editor::ProductId, (String, String, String, String, String)>,
    /// The "new part" row: number, manufacturer, description.
    new_part: (String, String, String, String),
    title: String,
    close_sent: bool,
    /// The proposals window (AI0 review panel) and its separate confirmations.
    show_proposals: bool,
    confirm_safety: bool,
    confirm_global: bool,
    acknowledge_incomplete: bool,
    /// The structure window (M8) and its edit buffers.
    show_structure: bool,
    structure_fields: StructureFields,
    show_requirements: bool,
    show_equipment: bool,
    equipment_fields: requirements::EquipmentFields,
    machine_fields: machine::Fields,
    machine_block_edit: Option<machine::BlockEdit>,
    motor_rating_edit: Option<motor_ratings::Draft>,
    wiring_fields: machine_wiring::Fields,
    context_wire: Option<machine_wiring::ContextWireDraft>,
    terminal_diagram: terminal_diagram::DiagramState,
    requirement_fields: requirements::Fields,
    /// The functional module window (M16) and its fields.
    show_modules: bool,
    module_fields: modules::Fields,
    /// The native CAD window (C0).
    show_cad: bool,
    cad_fields: cad::Fields,
    show_symbols: bool,
    geometry_fields: geometry::Fields,
    /// The read-only local assistant (AI1).
    assistant: assistant::Panel,
    /// The library window (M9) and its fields.
    show_library: bool,
    library_fields: LibraryFields,
    /// The engineering states window (S1) and its fields.
    show_states: bool,
    states: StatesFields,
    /// The documentation window (M14) and its fields.
    show_docs: bool,
    docs: DocsFields,
}

/// The documentation window's buffers (M14).
#[derive(Default)]
struct DocsFields {
    kinds: String,
    strip: String,
    primary: String,
    secondary: String,
    print: String,
    key: String,
    text: String,
    page: String,
    row: String,
    column: String,
    cell: String,
    export_dir: String,
    baseline: String,
    issued_dir: String,
    loaded: bool,
}

/// The engineering states window's buffers (S1).
#[derive(Default)]
struct StatesFields {
    title: String,
    reason: String,
    baseline_name: String,
    issue: bool,
    release_name: String,
    install_baseline: String,
    deviations: String,
    as_built_name: String,
    since: String,
    archive_file: String,
    restore_file: String,
    restore_folder: String,
}

/// The library window's buffers.
#[derive(Default)]
struct LibraryFields {
    search: String,
    /// Replace: device, product (reference), accept incompatible.
    device: String,
    product: String,
    accept: bool,
    /// Verify: product reference.
    verify: String,
    /// Library authoring (F09): which library, a new library's folder and name, a product
    /// to create (kind, number, manufacturer, description, class, functions), a field edit,
    /// a list to import and its source.
    lib: String,
    new_lib_path: String,
    new_lib_name: String,
    kind: String,
    number: String,
    manufacturer: String,
    description: String,
    class: String,
    functions: String,
    lib_product: String,
    field: String,
    value: String,
    import_path: String,
    source: String,
}

/// The structure window's buffers: the new section's and location's designations, and the
/// rename field per row (by designation).
#[derive(Default)]
struct StructureFields {
    new_section: String,
    new_section_description: String,
    new_location: String,
    new_location_description: String,
    new_location_kind: String,
    renames: std::collections::BTreeMap<String, String>,
}

/// Page edits are drafts until explicitly applied. Keep them while switching sheets,
/// but never carry them into a different project.
#[derive(Default)]
struct PageFields {
    project: PathBuf,
    drafts: std::collections::BTreeMap<ecad_model::PageId, PageDraft>,
}

#[derive(Clone, PartialEq, Eq)]
struct PageText {
    name: String,
    description: String,
    subtitle: String,
}

struct PageDraft {
    original: PageText,
    edited: PageText,
}

/// Edit buffer of one cable row.
#[derive(Clone, Default, PartialEq)]
struct CableEdit {
    tag: String,
    kind: String,
    cores: u32,
    shielded: bool,
    core_size: String,
}

/// The "New black box" window: terminal names as comma-separated lists.
struct BoxFields {
    open: bool,
    description: String,
    prefix: String,
    top: String,
    bottom: String,
    left: String,
    right: String,
    bridges: String,
}

impl Default for BoxFields {
    fn default() -> Self {
        BoxFields {
            open: false,
            description: String::new(),
            prefix: "-A".into(),
            top: String::new(),
            bottom: String::new(),
            left: String::new(),
            right: String::new(),
            bridges: String::new(),
        }
    }
}

/// A part's size as the catalogue window shows it.
fn ecad_model_size(part: &ecad_editor::Part) -> String {
    ecad_editor::format_size(part)
}

/// A length in mm for an edit field: `60`, `2,5`.
fn fmt_mm(v: f64) -> String {
    format!("{}", (v * 10.0).round() / 10.0).replace('.', ",")
}

/// A length typed in mm, decimal comma or point.
fn parse_mm(text: &str) -> Option<f64> {
    text.trim().replace(',', ".").parse::<f64>().ok().filter(|v| *v > 0.0 && v.is_finite())
}

fn names(list: &str) -> Vec<String> {
    list.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// Edit buffers of the project settings window; refilled when the project changes underneath.
#[derive(Default)]
struct ProjectFields {
    key: Option<String>,
    name: String,
    info: ecad_editor::ProjectInfo,
    naming: ecad_editor::Naming,
    wire_lengths: ecad_editor::WireLengthSettings,
    /// Applied with a button, so dragging a number doesn't make one undo step per value.
    grid: ecad_editor::SheetGrid,
}

#[derive(Default)]
struct Fields {
    /// Which selection these buffers belong to.
    key: Option<String>,
    tag: String,
    description: String,
    number: String,
    /// "Belongs to" device tag for a contact.
    owner: ContactOwnerField,
    /// A wire's cross-section, colour, cable and core.
    cross_section: String,
    colour: String,
    cable: String,
    core: String,
    /// A PLC channel's address, symbol and comment.
    address: String,
    plc_symbol: String,
    comment: String,
}

#[derive(Default)]
struct ContactOwnerField {
    designation: String,
    text: String,
}

impl ContactOwnerField {
    fn sync(&mut self, designation: &str) {
        if self.designation != designation {
            designation.clone_into(&mut self.designation);
            self.text.clone_from(&self.designation);
        }
    }

    fn finish_edit(&mut self, lost_focus: bool) -> Option<String> {
        if !lost_focus || self.text.trim() == self.designation {
            return None;
        }
        Some(std::mem::replace(&mut self.text, self.designation.clone()))
    }
}

/// Ask for a project folder with the system's folder picker.
fn pick_folder(title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).pick_folder()
}

impl App {
    fn send(&mut self, ev: UiEvent) {
        if matches!(&ev, UiEvent::Open { .. } | UiEvent::New { .. }) {
            self.assistant.reset_project();
        }
        self.session.handle(ev);
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return; // typing in the tag field
        }
        let mut events = Vec::new();
        let on_layout = self.session.editor().on_layout_page();
        let held = ctx.input(|i| (i.modifiers.shift, i.modifiers.command));
        if held != self.modifiers {
            self.modifiers = held;
            events.push(UiEvent::Modifiers { shift: held.0, command: held.1 });
        }
        let settings = self.session.editor().cad_settings().clone();
        let cad_selected = !self.session.editor().cad_selection().is_empty();
        ctx.input(|i| {
            let cmd = i.modifiers.command;
            cad::keys(i, cmd, &settings, &mut events);
            if i.key_pressed(egui::Key::Escape) {
                events.push(UiEvent::Key { key: KeyName::Escape });
            }
            if i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace) {
                events.push(UiEvent::Key { key: KeyName::Delete });
            }
            if i.key_pressed(egui::Key::R) && !cmd {
                events.push(UiEvent::Key { key: KeyName::Rotate });
            }
            if i.key_pressed(egui::Key::M) && !cmd {
                events.push(if cad_selected {
                    UiEvent::Tool { tool: "cad:move".into() }
                } else {
                    UiEvent::Key { key: KeyName::Mirror }
                });
            }
            if i.key_pressed(egui::Key::F) && !cmd {
                events.push(UiEvent::Fit);
            }
            if i.key_pressed(egui::Key::W) && !cmd && !on_layout {
                events.push(UiEvent::Tool { tool: "wire".into() });
            }
            if cmd && i.key_pressed(egui::Key::Z) {
                events.push(UiEvent::Key { key: if i.modifiers.shift { KeyName::Redo } else { KeyName::Undo } });
            }
            if cmd && i.key_pressed(egui::Key::Y) {
                events.push(UiEvent::Key { key: KeyName::Redo });
            }
            if cmd && i.key_pressed(egui::Key::S) {
                events.push(UiEvent::Save);
            }
        });
        let (open, new) = ctx.input(|i| {
            (i.modifiers.command && i.key_pressed(egui::Key::O), i.modifiers.command && i.key_pressed(egui::Key::N))
        });
        if open {
            self.open_dialog();
        }
        if new {
            self.new_dialog();
        }
        for ev in events {
            self.send(ev);
        }
    }

    /// A frame for the panels: everything except the page drawing, which only the canvas needs.
    fn panels_frame(&self) -> Frame {
        self.session.frame(Some(self.session.editor().scene_revision()), BG)
    }

    fn open_dialog(&mut self) {
        if let Some(path) = pick_folder("Open a project folder") {
            self.send(UiEvent::Open { path });
        }
    }

    fn new_dialog(&mut self) {
        if let Some(path) = pick_folder("Choose an empty folder for the new project") {
            self.send(UiEvent::New { path });
        }
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, frame: &Frame) {
        // Wraps onto a second row when the window is narrow or the library grows.
        ui.horizontal_wrapped(|ui| {
            ui.menu_button("File", |ui| {
                if ui.button("New project… (Ctrl+N)").clicked() {
                    ui.close();
                    self.new_dialog();
                }
                if ui.button("Open project… (Ctrl+O)").clicked() {
                    ui.close();
                    self.open_dialog();
                }
                if ui.add_enabled(frame.dirty, egui::Button::new("Save (Ctrl+S)")).clicked() {
                    ui.close();
                    self.send(UiEvent::Save);
                }
                ui.separator();
                if ui.button("Project settings…").on_hover_text("Title block, revisions, sheet grid").clicked() {
                    ui.close();
                    self.show_project = true;
                }
                ui.separator();
                let tip = "All pages in one PDF, plus DXF, DWG and PNG per page";
                if ui.button("Export drawings…").on_hover_text(tip).clicked() {
                    ui.close();
                    if let Some(path) = pick_folder("Choose a folder for the drawings") {
                        self.send(UiEvent::ExportDrawings { path });
                    }
                }
                let tip = "PLC symbols and comments from a TIA Portal PLC tags export (.xlsx), matched by address";
                if ui.button("Import TIA Portal tags…").on_hover_text(tip).clicked() {
                    ui.close();
                    if let Some(path) = rfd::FileDialog::new().add_filter("Excel", &["xlsx"]).pick_file() {
                        self.send(UiEvent::ImportTiaTags { path });
                    }
                }
                let tip = "Wire list, BOM, terminal diagram, PLC I/O list and the rest as CSV, plus the PLC tags for TIA Portal";
                if ui.button("Export reports…").on_hover_text(tip).clicked() {
                    ui.close();
                    if let Some(path) = pick_folder("Choose a folder for the reports") {
                        self.send(UiEvent::ExportReports { path });
                    }
                }
            });
            if !frame.circuit_schematics.is_empty() {
                ui.menu_button("Schematics", |ui| {
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for item in &frame.circuit_schematics {
                            let action = if item.generated { "Regenerate" } else { "Generate" };
                            if ui.button(format!("{action} {}", item.label)).clicked() {
                                ui.close();
                                self.send(UiEvent::GenerateSchematic { target: item.target, regenerate: item.generated });
                            }
                        }
                    });
                });
            }
            if ui.selectable_label(self.show_parts, "Parts").on_hover_text("The parts catalogue").clicked() {
                self.show_parts = !self.show_parts;
            }
            if ui.selectable_label(self.show_cables, "Cables").on_hover_text("Cables and their types").clicked() {
                self.show_cables = !self.show_cables;
            }
            if ui
                .selectable_label(self.show_library, "Library")
                .on_hover_text("Components libraries: search, take, refresh, select and replace products (M9)")
                .clicked()
            {
                self.show_library = !self.show_library;
            }
            if ui
                .selectable_label(self.show_structure, "Structure")
                .on_hover_text("Sections (=) and locations (+): the machine's structure and full designations")
                .clicked()
            {
                self.show_structure = !self.show_structure;
            }
            let states = match (&frame.lifecycle.needs_package, frame.lifecycle.status["open"]["title"].as_str()) {
                (Some(_), _) => egui::RichText::new("States: open a package").color(WARNING),
                (None, Some(t)) => egui::RichText::new(format!("States: {t}")),
                (None, None) => egui::RichText::new("States"),
            };
            if ui
                .selectable_label(self.show_states, states)
                .on_hover_text("Baselines, the modification package, approval, release, installation, change reports, archive and restore")
                .clicked()
            {
                self.show_states = !self.show_states;
                if self.show_states {
                    self.send(UiEvent::RefreshLifecycle);
                }
            }
            let docs = match &frame.documentation.status {
                Some(s) if !s.consistent => egui::RichText::new("Documents: not current").color(WARNING),
                _ => egui::RichText::new("Documents"),
            };
            if ui
                .selectable_label(self.show_docs, docs)
                .on_hover_text("The documentation set: generate, preview, languages, stale documents, export, issued documents")
                .clicked()
            {
                self.show_docs = !self.show_docs;
                if self.show_docs {
                    self.send(UiEvent::RefreshDocumentation);
                }
            }
            let pending = frame.proposals.iter().filter(|p| p.status == ecad_editor::change::Status::Pending).count();
            let in_machine = frame.layout.as_ref().is_some_and(|layout| layout.machine_canvas.is_some());
            if ui.selectable_label(in_machine, "Machine").on_hover_text("Open the machine planning workspace").clicked() {
                if in_machine {
                    self.send(UiEvent::MachineWorkspace { enabled: false });
                } else {
                    self.send(UiEvent::OpenMachineWorkspace);
                }
            }
            if ui.selectable_label(self.show_equipment, "Equipment").clicked() {
                self.show_equipment = !self.show_equipment;
            }
            if ui
                .selectable_label(self.show_cad, "CAD")
                .on_hover_text("Graphical layers and blocks of the native CAD annotations")
                .clicked()
            {
                self.show_cad = !self.show_cad;
            }
            if ui
                .selectable_label(self.show_symbols || frame.workspace.is_some(), "Symbols")
                .on_hover_text("Symbol editor and component geometry: create, duplicate or edit symbols, draw products' footprints, fronts, drilling and clearances, import DXF or SVG")
                .clicked()
            {
                self.show_symbols = !self.show_symbols;
            }
            if ui
                .selectable_label(self.assistant.open, "Assistant")
                .on_hover_text("A read-only assistant with a local model (Ollama): off until you turn it on for this project")
                .clicked()
            {
                self.assistant.open = !self.assistant.open;
            }
            if ui
                .selectable_label(self.show_modules, "Modules")
                .on_hover_text("Functional modules: reusable machine units from a module library")
                .clicked()
            {
                self.show_modules = !self.show_modules;
            }
            let label = if pending > 0 { format!("Proposals ({pending})") } else { "Proposals".to_owned() };
            if ui
                .selectable_label(self.show_proposals, label)
                .on_hover_text("Change sets prepared by assistants (MCP) and automation: review, approve or reject them here")
                .clicked()
            {
                self.show_proposals = !self.show_proposals;
                if self.show_proposals {
                    self.send(UiEvent::RefreshProposals);
                }
            }
            let errors = frame.checks.iter().filter(|c| c.severity == "error").count();
            let warnings = frame.checks.len() - errors;
            let label = match (errors, warnings) {
                (0, 0) => egui::RichText::new("Checks ✔"),
                (0, w) => egui::RichText::new(format!("Checks: {w} ⚠")).color(WARNING),
                (e, w) => egui::RichText::new(format!("Checks: {e} ✖ {w} ⚠")).color(ERROR),
            };
            if ui
                .selectable_label(self.show_checks, label)
                .on_hover_text("Errors and warnings in the project")
                .clicked()
            {
                self.show_checks = !self.show_checks;
            }
            ui.separator();
            let mut tool = |ui: &mut egui::Ui, label: &str, id: &str, tip: &str| {
                if ui.selectable_label(frame.tool == id, label).on_hover_text(tip).clicked() {
                    self.session.handle(UiEvent::Tool { tool: id.to_owned() });
                }
            };
            tool(ui, "Select", "select", "Click to select, drag to move (Esc)");
            if frame.layout.as_ref().is_some_and(|layout| layout.kind == "plate") {
                // A mounting plate has rails and ducts instead of wires.
                tool(ui, "Rail", "rail", "Drag along the plate to draw a DIN rail");
                tool(
                    ui,
                    "Duct",
                    "duct",
                    "Drag along the plate to draw a cable duct (60 x 80; change it in the side panel)",
                );
                ui.separator();
            } else if frame.layout.is_none() {
                tool(ui, "Wire", "wire", "Click two connection points (W)");
                tool(ui, "Box", "box", "Drag a dashed location box: +A101, EXT, a connector housing");
                ui.separator();
                if ui
                    .button("Tidy wires")
                    .on_hover_text("Move this page's wires off each other and out of symbols (undoable)")
                    .clicked()
                {
                    self.session.handle(UiEvent::TidyWires);
                }
                ui.separator();
            }
            let undo = frame.undo.as_deref().map(|l| format!("Undo {l}")).unwrap_or_else(|| "Nothing to undo".into());
            if ui.add_enabled(frame.undo.is_some(), egui::Button::new("Undo")).on_hover_text(undo).clicked() {
                self.session.handle(UiEvent::Key { key: KeyName::Undo });
            }
            let redo = frame.redo.as_deref().map(|l| format!("Redo {l}")).unwrap_or_else(|| "Nothing to redo".into());
            if ui.add_enabled(frame.redo.is_some(), egui::Button::new("Redo")).on_hover_text(redo).clicked() {
                self.session.handle(UiEvent::Key { key: KeyName::Redo });
            }
            if ui.button("Fit").on_hover_text("Zoom to the whole page (F)").clicked() {
                self.session.handle(UiEvent::Fit);
            }
            if ui.add_enabled(frame.dirty, egui::Button::new("Save")).on_hover_text("Ctrl+S").clicked() {
                self.session.handle(UiEvent::Save);
            }
        });
    }

    fn inspector(&mut self, ui: &mut egui::Ui, frame: &Frame) {
        if self.machine_inspector(ui, frame) {
            return;
        }
        ui.heading("Selection");
        let focus_properties = std::mem::take(&mut self.focus_selection_properties);
        let key = frame.selection.as_ref().map(|sel| match sel {
            SelectionInfo::Device { device_id, tag, description, symbol, terminal, plc, .. } => {
                format!("device {device_id:?} {tag} {description} {symbol} {terminal:?} {plc:?}")
            }
            SelectionInfo::Wire { number, from, to, cross_section, colour, cable, core, .. } => {
                format!("wire {from} {to} {number:?} {cross_section} {colour} {cable} {core}")
            }
            SelectionInfo::Box { label, devices, location, .. } => format!("box {label} {location} {devices:?}"),
            SelectionInfo::PanelItem { kind, tag, length, width, depth, part, vertical, .. } => {
                format!("panel {kind} {tag} {length} {width} {depth} {part} {vertical}")
            }
        });
        if key != self.fields.key {
            self.fields = Fields { key, ..Fields::default() };
            match &frame.selection {
                Some(SelectionInfo::Device { tag, description, plc, .. }) => {
                    self.fields.tag = tag.clone();
                    self.fields.description = description.clone();
                    if let Some(plc) = plc {
                        self.fields.number = plc.channel.clone();
                        self.fields.address = plc.address.clone();
                        self.fields.plc_symbol = plc.symbol.clone();
                        self.fields.comment = plc.comment.clone();
                    }
                }
                Some(SelectionInfo::Wire { number, cross_section, colour, cable, core, .. }) => {
                    self.fields.number = number.clone().unwrap_or_default();
                    self.fields.cross_section = cross_section.clone();
                    self.fields.colour = colour.clone();
                    self.fields.cable = cable.clone();
                    self.fields.core = core.clone();
                }
                Some(SelectionInfo::Box { label, .. }) => self.fields.tag = label.clone(),
                Some(SelectionInfo::PanelItem { length, width, depth, part, .. }) => {
                    self.fields.number = fmt_mm(*length);
                    self.fields.cross_section = fmt_mm(*width);
                    self.fields.colour = fmt_mm(*depth);
                    self.fields.cable = part.clone();
                }
                None => {}
            }
        }
        // A field is applied when it loses focus (Tab, Enter or a click elsewhere) with a change.
        let mut events = Vec::new();
        match &frame.selection {
            Some(SelectionInfo::Device {
                device_id,
                tag,
                description,
                symbol,
                role,
                references,
                parts,
                terminal_kinds,
                terminal,
                plc,
                location,
                safety_related,
                section_safety_related,
                designation,
                section,
                installed_at,
            }) => {
                // Cross-probing (M15): from the drawing to the device's place on its layout.
                if ui
                    .button("Show on layout")
                    .on_hover_text("Go to the device's place on its cabinet, door or machine layout")
                    .clicked()
                {
                    events.push(UiEvent::ShowOnLayout { device: *device_id });
                }
                let mut marked = *safety_related;
                if ui
                    .checkbox(&mut marked, "Safety-related")
                    .on_hover_text("Changes that reach it need a separate confirmation (D19)")
                    .changed()
                {
                    events.push(UiEvent::SetSafetyRelated { related: marked });
                }
                if *section_safety_related {
                    ui.small(format!("Safety-related through its section {section}"));
                }
                if !device_id.is_none()
                    && (!frame.structure.sections.is_empty() || !frame.structure.locations.is_empty())
                {
                    ui.small(format!("Designation: {designation}"));
                    let assign = |key: &str, value: &str| UiEvent::Structure {
                        op: "assign_device".into(),
                        args: serde_json::json!({ "tag": format!("id:{}", device_id.0), key: value }),
                    };
                    if let Some(chosen) =
                        structure_choice(ui, "device-section", "Section", section, &frame.structure.sections)
                    {
                        events.push(assign("section", &chosen));
                    }
                    if let Some(chosen) =
                        structure_choice(ui, "device-location", "Location", installed_at, &frame.structure.locations)
                    {
                        events.push(assign("location", &chosen));
                    }
                }
                let p = self.session.editor().project();
                if p.is_motor_device(*device_id) {
                    if let Some(nameplate) = &p.devices[device_id].motor_nameplate {
                        ui.small(nameplate.summary());
                    }
                    if ui.button("Motor ratings…").clicked() {
                        self.open_motor_ratings(*device_id);
                    }
                }
                ui.label("Device tag");
                let edit = ui.text_edit_singleline(&mut self.fields.tag);
                if focus_properties {
                    edit.request_focus();
                }
                if edit.lost_focus() && self.fields.tag.trim() != tag {
                    events.push(UiEvent::Rename { tag: self.fields.tag.clone() });
                }
                ui.label("Description");
                let edit = ui.text_edit_singleline(&mut self.fields.description);
                if edit.lost_focus() && self.fields.description.trim() != description {
                    events.push(UiEvent::Describe { text: self.fields.description.clone() });
                }
                ui.add_space(4.0);
                ui.small(format!("Symbol: {symbol}"));
                if !location.is_empty() {
                    ui.small(format!("In: {location}"));
                }
                if role != "potential" && role != "interruption" && !symbol.ends_with("junction") {
                    ui.add_space(8.0);
                    ui.strong("Parts");
                    if parts.is_empty() {
                        ui.small("None yet: this device is missing from the BOM.");
                    }
                    for p in parts {
                        ui.horizontal(|ui| {
                            let mut q = p.quantity;
                            if ui.add(egui::DragValue::new(&mut q).range(1..=999).suffix("×")).changed() {
                                events.push(UiEvent::SetDevicePartQuantity { product: p.product, quantity: q });
                            }
                            ui.label(&p.number).on_hover_text(&p.description);
                            if role == "terminal" {
                                let label = |count: &str| match count {
                                    "terminal" => "each terminal".to_owned(),
                                    "strip" => "once per strip".to_owned(),
                                    id => terminal_kinds
                                        .iter()
                                        .find(|(k, _)| k == id)
                                        .map_or_else(|| format!("each {id}"), |(_, d)| format!("each {}", d.to_lowercase())),
                                };
                                let mut options = vec!["terminal".to_owned(), "strip".to_owned()];
                                // Per kind only when the strip mixes kinds (or the part already counts that way).
                                if terminal_kinds.len() > 1 || !matches!(p.count.as_str(), "terminal" | "strip") {
                                    options.extend(terminal_kinds.iter().map(|(k, _)| k.clone()));
                                }
                                egui::ComboBox::from_id_salt(("part-count", &p.number))
                                    .selected_text(label(&p.count))
                                    .show_ui(ui, |ui| {
                                        for o in &options {
                                            if ui.selectable_label(*o == p.count, label(o)).clicked() && *o != p.count {
                                                events.push(UiEvent::SetDevicePartCount {
                                                    product: p.product,
                                                    count: o.clone(),
                                                });
                                            }
                                        }
                                    })
                                    .response
                                    .on_hover_text("How the BOM counts this part on the strip: per terminal, once for the strip (end plate, bracket), or per terminal of one kind (feed-through, PE)");
                            }
                            if ui.small_button("✕").on_hover_text("Remove from this device").clicked() {
                                events.push(UiEvent::RemoveDevicePart { product: p.product });
                            }
                        });
                    }
                    egui::ComboBox::from_id_salt("add-part").selected_text("Add part…").width(180.0).show_ui(
                        ui,
                        |ui| {
                            for part in &frame.parts {
                                let label = format!("{}  {}", part.number, part.description);
                                if ui.selectable_label(false, label).clicked() {
                                    events.push(UiEvent::AddDevicePart { product: part.id });
                                }
                            }
                            if frame.parts.is_empty() {
                                ui.label("The catalogue is empty: open Parts to add or import some.");
                            }
                        },
                    );
                }
                match role.as_str() {
                    "main" => {
                        ui.add_space(8.0);
                        ui.strong("Contacts");
                        if references.is_empty() {
                            ui.small("None yet.");
                        }
                        for r in references {
                            if ui.link(&r.label).on_hover_text("Show this page").clicked() {
                                events.push(UiEvent::ShowPage { id: r.page });
                            }
                        }
                        for item in &frame.contact_palette {
                            let label = format!("Add {}", item.description.to_lowercase());
                            if ui.button(label).on_hover_text("Then click where it goes, on any page").clicked() {
                                events.push(UiEvent::AddContact { symbol: item.id.clone() });
                            }
                        }
                    }
                    "contact" => {
                        ui.add_space(8.0);
                        for r in references {
                            if ui.link(&r.label).on_hover_text("Show this page").clicked() {
                                events.push(UiEvent::ShowPage { id: r.page });
                            }
                        }
                        ui.label("Belongs to device");
                        self.fields.owner.sync(designation);
                        let edit = ui.text_edit_singleline(&mut self.fields.owner.text);
                        if let Some(tag) = self.fields.owner.finish_edit(edit.lost_focus()) {
                            events.push(UiEvent::AssignTo { tag });
                        }
                        ui.small(
                            "Type a coil's unambiguous tag, full designation or id to make this one of its contacts.",
                        );
                    }
                    "terminal" => {
                        ui.add_space(8.0);
                        ui.label("Terminal number");
                        if self.fields.number.is_empty() {
                            self.fields.number = terminal.clone().unwrap_or_default();
                        }
                        let edit = ui.text_edit_singleline(&mut self.fields.number);
                        if edit.lost_focus() && Some(self.fields.number.trim()) != terminal.as_deref() {
                            events.push(UiEvent::RenumberTerminal { number: self.fields.number.clone() });
                        }
                        ui.strong(format!("Strip {tag}"));
                        if ui
                            .small_button("Renumber strip…")
                            .on_hover_text(
                                "Preview numbering this strip's terminals 1, 2, 3… in drawing order; confirm to apply",
                            )
                            .clicked()
                        {
                            events.push(UiEvent::PreviewRenumbering { scope: RenumberScope::SelectedStrip });
                        }
                        for r in references {
                            if ui.link(&r.label).on_hover_text("Show this page").clicked() {
                                events.push(UiEvent::ShowPage { id: r.page });
                            }
                        }
                        if ui
                            .button("Add terminal")
                            .on_hover_text("The strip's next number; then click where it goes, on any page")
                            .clicked()
                        {
                            events.push(UiEvent::AddContact { symbol: symbol.clone() });
                        }
                    }
                    "plc" => {
                        if let Some(plc) = plc {
                            ui.add_space(8.0);
                            ui.strong(format!("{} channel", plc.kind));
                            ui.label("Channel number");
                            let edit = ui.text_edit_singleline(&mut self.fields.number);
                            if edit.lost_focus() && self.fields.number.trim() != plc.channel {
                                events.push(UiEvent::RenumberTerminal { number: self.fields.number.clone() });
                            }
                            let fields = [
                                (
                                    "Address",
                                    "address",
                                    &mut self.fields.address,
                                    &plc.address,
                                    "e.g. I0.0, Q1.3, IW256",
                                ),
                                (
                                    "Symbol",
                                    "symbol",
                                    &mut self.fields.plc_symbol,
                                    &plc.symbol,
                                    "The PLC program's name",
                                ),
                                ("Comment", "comment", &mut self.fields.comment, &plc.comment, ""),
                            ];
                            for (label, key, buffer, current, hint) in fields {
                                ui.label(label);
                                let edit = ui.add(egui::TextEdit::singleline(buffer).hint_text(hint));
                                if edit.lost_focus() && buffer.trim() != current {
                                    events.push(UiEvent::SetPlcProperty { key: key.into(), value: buffer.clone() });
                                }
                            }
                            ui.add_space(4.0);
                            ui.strong(format!("Card {tag}"));
                            for r in references {
                                if ui.link(&r.label).on_hover_text("Show this page").clicked() {
                                    events.push(UiEvent::ShowPage { id: r.page });
                                }
                            }
                            for item in &frame.channel_palette {
                                let label =
                                    format!("Add {}", item.description.trim_start_matches("PLC ").to_lowercase());
                                let hint = "The card's next channel and address; then click where it goes, on any page";
                                if ui.button(label).on_hover_text(hint).clicked() {
                                    events.push(UiEvent::AddContact { symbol: item.id.clone() });
                                }
                            }
                        }
                    }
                    "potential" | "interruption" => {
                        ui.add_space(8.0);
                        for r in references {
                            if ui.link(&r.label).on_hover_text("Show this page").clicked() {
                                events.push(UiEvent::ShowPage { id: r.page });
                            }
                        }
                        if ui
                            .button("Add another point")
                            .on_hover_text(
                                "Then click where it goes, on any page; all points of this name are connected",
                            )
                            .clicked()
                        {
                            events.push(UiEvent::AddContact { symbol: symbol.clone() });
                        }
                        let hint = if role == "potential" {
                            "The tag is the potential's name: L+, M, L1…"
                        } else {
                            "Points with the same tag are connected across pages."
                        };
                        ui.small(hint);
                    }
                    _ => {}
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.small_button("Rotate").on_hover_text("Quarter turn (R)").clicked() {
                        events.push(UiEvent::Key { key: KeyName::Rotate });
                    }
                    if ui.small_button("Mirror").on_hover_text("Flip left to right (M)").clicked() {
                        events.push(UiEvent::Key { key: KeyName::Mirror });
                    }
                });
                ui.small("R rotates, M mirrors, Delete removes.");
            }
            Some(SelectionInfo::Wire {
                number,
                from,
                to,
                potential,
                warning,
                cross_section,
                colour,
                cable,
                core,
                bent,
                length,
            }) => {
                ui.label("Wire number");
                let edit = ui.text_edit_singleline(&mut self.fields.number);
                if focus_properties {
                    edit.request_focus();
                }
                if edit.lost_focus() && self.fields.number.trim() != number.as_deref().unwrap_or("") {
                    events.push(UiEvent::NumberWire { number: self.fields.number.clone() });
                }
                ui.add_space(4.0);
                ui.label(format!("From {from}"));
                ui.label(format!("To {to}"));
                if let Some(l) = length {
                    ui.label(format!("Length ≈ {l}"))
                        .on_hover_text("Estimated from the panel layout, spare lengths included (Project settings)");
                }
                ui.horizontal(|ui| {
                    ui.small("Drag the wire to move its middle run.");
                    if *bent && ui.small_button("Straighten").on_hover_text("Put the middle run back halfway").clicked()
                    {
                        events.push(UiEvent::StraightenWire);
                    }
                });
                ui.add_space(4.0);
                ui.label(format!("Potential: {}", potential.as_deref().unwrap_or("unnamed")))
                    .on_hover_text("Wires on the same potential are highlighted");
                if let Some(w) = warning {
                    ui.colored_label(Color32::from_rgb(255, 110, 90), format!("⚠ {w}"));
                }
                ui.add_space(8.0);
                let f = &mut self.fields;
                let mut changed = false;
                egui::Grid::new("wire-spec").num_columns(2).show(ui, |ui| {
                    ui.label("Cross-section");
                    changed |= ui
                        .add(egui::TextEdit::singleline(&mut f.cross_section).hint_text("1,5").desired_width(80.0))
                        .lost_focus();
                    ui.end_row();
                    ui.label("Colour");
                    changed |= ui
                        .add(egui::TextEdit::singleline(&mut f.colour).hint_text("BU").desired_width(80.0))
                        .lost_focus();
                    ui.end_row();
                    ui.label("Cable");
                    egui::ComboBox::from_id_salt("wire-cable")
                        .selected_text(if f.cable.is_empty() { "none" } else { &f.cable })
                        .show_ui(ui, |ui| {
                            changed |= ui.selectable_value(&mut f.cable, String::new(), "none").clicked();
                            for c in &frame.cables {
                                changed |= ui.selectable_value(&mut f.cable, c.tag.clone(), &c.tag).clicked();
                            }
                        });
                    ui.end_row();
                    if !f.cable.is_empty() {
                        ui.label("Core");
                        changed |= ui
                            .add(egui::TextEdit::singleline(&mut f.core).hint_text("1, BN…").desired_width(80.0))
                            .lost_focus();
                        ui.end_row();
                    }
                });
                let differs = f.cross_section.trim() != cross_section
                    || f.colour.trim().to_uppercase() != *colour
                    || f.cable != *cable
                    || (!f.cable.is_empty() && f.core.trim() != core);
                // A cable needs a core before the change goes in.
                if changed && differs && (f.cable.is_empty() || !f.core.trim().is_empty()) {
                    events.push(UiEvent::WireSpec {
                        cross_section: f.cross_section.clone(),
                        colour: f.colour.clone(),
                        cable: f.cable.clone(),
                        core: f.core.clone(),
                    });
                }
                if frame.cables.is_empty() {
                    ui.small("Add cables in the Cables window.");
                }
                ui.add_space(8.0);
                ui.label("Delete removes the wire.");
            }
            Some(SelectionInfo::Box { id, label, location, devices }) => {
                if !frame.structure.locations.is_empty()
                    && let Some(chosen) =
                        structure_choice(ui, "box-location", "Shows", location, &frame.structure.locations)
                {
                    events.push(UiEvent::Structure {
                        op: "link_location_box".into(),
                        args: serde_json::json!({ "box": id, "location": chosen }),
                    });
                }
                if !location.is_empty() {
                    ui.small("Labelled with its location: renaming the location relabels the box.");
                }
                ui.label("Box label");
                let edit = ui.add(egui::TextEdit::singleline(&mut self.fields.tag).hint_text("+A101, EXT, -XCPR1"));
                if edit.lost_focus() && self.fields.tag.trim() != label {
                    events.push(UiEvent::LabelBox { text: self.fields.tag.clone() });
                }
                ui.small("Where the devices inside are, or what they belong to.");
                ui.add_space(6.0);
                ui.strong("Inside");
                if devices.is_empty() {
                    ui.small("No devices yet.");
                }
                ui.label(devices.join("  "));
                ui.add_space(8.0);
                ui.label("Drag the edge to move, Delete removes.");
            }
            Some(SelectionInfo::PanelItem {
                kind,
                tag,
                description,
                length,
                width,
                depth,
                part,
                size,
                device_id,
                rotation,
                ..
            }) => {
                if kind == "device" {
                    ui.strong(tag);
                    if !description.is_empty() {
                        ui.label(description);
                    }
                    ui.label(format!("Footprint: {size}, turned {rotation}°"));
                    if let Some(device) = device_id
                        && ui.button("Show in schematic").clicked()
                    {
                        events.push(UiEvent::ShowInSchematic { device: *device });
                    }
                    ui.add_space(8.0);
                    if frame.layout.as_ref().is_some_and(|layout| layout.kind == "machine") {
                        ui.label("Drag to move. Planned paths follow it. Delete removes the placement and its paths.");
                    } else {
                        ui.label("Drag to move: it snaps onto a rail. R turns it, Delete takes it off the plate.");
                    }
                } else if kind == "location" || kind == "component" {
                    ui.strong(tag);
                    if !description.is_empty() {
                        ui.label(description);
                    }
                    ui.label(format!("Footprint: {size}, turned {rotation}°"));
                    ui.add_space(8.0);
                    if kind == "location" {
                        ui.label("Drag to move. Delete removes the block and its planned paths, not the location.");
                    } else {
                        ui.label("Drag to move, R turns it, Delete removes the placement.");
                    }
                } else {
                    ui.strong(if kind == "rail" { "DIN rail (TS 35)" } else { "Cable duct" });
                    let f = &mut self.fields;
                    let mut changed = false;
                    egui::Grid::new("panel-item").num_columns(2).show(ui, |ui| {
                        ui.label("Length (mm)");
                        changed |= ui.add(egui::TextEdit::singleline(&mut f.number).desired_width(70.0)).lost_focus();
                        ui.end_row();
                        if kind == "duct" {
                            ui.label("Width x depth");
                            ui.horizontal(|ui| {
                                changed |= ui
                                    .add(egui::TextEdit::singleline(&mut f.cross_section).desired_width(40.0))
                                    .lost_focus();
                                ui.label("x");
                                changed |=
                                    ui.add(egui::TextEdit::singleline(&mut f.colour).desired_width(40.0)).lost_focus();
                            });
                            ui.end_row();
                        }
                        ui.label("Part");
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut f.cable)
                                    .hint_text("for the cut list")
                                    .desired_width(120.0),
                            )
                            .lost_focus();
                        ui.end_row();
                    });
                    if changed && let Some(l) = parse_mm(&f.number) {
                        let w = parse_mm(&f.cross_section).unwrap_or(*width);
                        let d = parse_mm(&f.colour).unwrap_or(*depth);
                        if (l, w, d, f.cable.trim()) != (*length, *width, *depth, part.as_str()) {
                            events.push(UiEvent::PanelItem { length: l, width: w, depth: d, part: f.cable.clone() });
                        }
                    }
                    ui.add_space(8.0);
                    ui.label("Drag to move, R turns it, Delete removes.");
                }
            }
            None => {
                ui.label("Nothing selected.");
            }
        }
        for ev in events {
            self.send(ev);
        }
        ui.add_space(16.0);
        ui.separator();
        ui.small("Middle-drag to pan, wheel to zoom, F to fit.");
        ui.small(format!("Project: {}", frame.project_dir));
    }

    fn checks(&mut self, ui: &mut egui::Ui, frame: &Frame) {
        let mut events = Vec::new();
        ui.horizontal(|ui| {
            ui.strong("Checks");
            ui.small("Click one to show it on its page.");
        });
        if frame.checks.is_empty() {
            ui.label("No errors or warnings.");
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (index, c) in frame.checks.iter().enumerate() {
                ui.horizontal(|ui| {
                    let (mark, color) = if c.severity == "error" { ("✖", ERROR) } else { ("⚠", WARNING) };
                    ui.label(egui::RichText::new(mark).color(color));
                    ui.add_sized([40.0, 16.0], egui::Label::new(&c.location));
                    if ui.link(&c.message).on_hover_text(&c.rule).clicked() {
                        events.push(UiEvent::ShowCheck { index });
                    }
                });
            }
        });
        for ev in events {
            self.send(ev);
        }
    }

    /// The symbol library, grouped by category; click a symbol, then click on the page.
    /// On a layout page: the plate's size and the devices not on a plate yet, to place.
    fn unplaced(&mut self, ui: &mut egui::Ui, frame: &Frame, layout: &ecad_editor::LayoutInfo) {
        let mut events = Vec::new();
        ui.heading(match layout.kind.as_str() {
            "machine" if layout.machine_canvas.is_some() => "Machine workspace",
            "machine" => "Machine layout",
            "door" => "Cabinet door",
            _ => "Mounting plate",
        });
        if layout.kind == "machine" {
            self.machine_equipment_tools(ui, frame, layout, &mut events);
        }
        if layout.machine_canvas.is_none() {
            let key = format!("{} {}", layout.width, layout.height);
            if self.plate.0 != key {
                self.plate = (key, fmt_mm(layout.width), fmt_mm(layout.height));
            }
            ui.horizontal(|ui| {
                let w = ui.add(egui::TextEdit::singleline(&mut self.plate.1).desired_width(50.0));
                ui.label("x");
                let h = ui.add(egui::TextEdit::singleline(&mut self.plate.2).desired_width(50.0));
                ui.label(format!("mm, 1:{}", fmt_mm(layout.scale)));
                if (w.lost_focus() || h.lost_focus())
                    && let (Some(width), Some(height)) = (parse_mm(&self.plate.1), parse_mm(&self.plate.2))
                {
                    events.push(UiEvent::PanelSize { width, height });
                }
            });
            ui.label(format!(
                "{} layout{}{}",
                layout.kind,
                if layout.location.is_empty() { String::new() } else { format!(", {}", layout.location) },
                if layout.margin > 0.0 { format!(", margin {} mm", fmt_mm(layout.margin)) } else { String::new() }
            ));
        }
        if !layout.findings.is_empty() {
            ui.separator();
            ui.heading("Layout checks");
            egui::ScrollArea::vertical().id_salt("layout-findings").max_height(140.0).show(ui, |ui| {
                for f in &layout.findings {
                    let text = format!("{}: {}", f.rule, f.message);
                    if f.blocking {
                        ui.colored_label(egui::Color32::from_rgb(220, 90, 70), text);
                    } else {
                        ui.colored_label(WARNING, text);
                    }
                }
            });
        }
        if !layout.cables.is_empty() {
            ui.separator();
            ui.heading("Cable lengths");
            for c in &layout.cables {
                ui.small(c);
            }
            ui.small("Calculated from the routes; allowances and installed lengths are entered apart.");
        }
        if layout.kind == "plate"
            && ui
                .button("Place not-placed equipment…")
                .on_hover_text("Previewed first: fills free rail space left to right; nothing already placed moves")
                .clicked()
        {
            events.push(UiEvent::LayoutOp { op: "place_unplaced".into(), args: serde_json::json!({}) });
        }
        ui.separator();
        ui.heading("Not placed yet");
        ui.add(egui::TextEdit::singleline(&mut self.symbol_filter).hint_text("Search…").desired_width(150.0));
        if layout.kind == "plate" {
            ui.small("Click one, then click on the plate: it snaps onto the nearest rail.");
        } else {
            ui.small("Pick an existing device, then click on the layout.");
        }
        let filter = self.symbol_filter.trim().to_lowercase();
        egui::ScrollArea::vertical().id_salt("unplaced").show(ui, |ui| {
            for d in &layout.unplaced {
                if !filter.is_empty()
                    && !d.tag.to_lowercase().contains(&filter)
                    && !d.description.to_lowercase().contains(&filter)
                {
                    continue;
                }
                let tool = if d.linked_equipment { "place-linked" } else { "place-on-panel" };
                let id = format!("{tool}:{}", d.id);
                let size = if d.size.is_empty() { "size?".to_owned() } else { d.size.clone() };
                let belongs = if d.belongs.is_empty() { String::new() } else { format!("  → {}", d.belongs) };
                let label = format!("{}  {}  ({size}){belongs}", d.tag, d.description);
                if ui.selectable_label(frame.tool == id, label).clicked() {
                    events.push(UiEvent::Tool { tool: id });
                }
            }
            if layout.unplaced.is_empty() {
                ui.small("Every device with parts is on a plate.");
            }
        });
        for ev in events {
            self.send(ev);
        }
    }

    fn library(&mut self, ui: &mut egui::Ui, frame: &Frame) {
        if let Some(layout) = &frame.layout {
            let layout = layout.clone();
            self.unplaced(ui, frame, &layout);
            return;
        }
        ui.heading("Symbols");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.symbol_filter).hint_text("Search…").desired_width(110.0));
            if ui.button("Black box…").on_hover_text("A device drawn as a box with its own terminals").clicked() {
                self.black_box.open = true;
            }
        });
        if let Some(current) = &frame.placement_section
            && let Some(designation) =
                structure_choice(ui, "placement-section", "Place in", current, &frame.structure.sections)
        {
            self.send(UiEvent::PlacementSection { designation });
        }
        let filter = self.symbol_filter.trim().to_lowercase();
        let mut events = Vec::new();
        egui::ScrollArea::vertical().id_salt("library").show(ui, |ui| {
            let mut categories: Vec<&str> = frame.palette.iter().map(|i| i.category.as_str()).collect();
            categories.dedup();
            for cat in categories {
                let items: Vec<_> = frame
                    .palette
                    .iter()
                    .filter(|i| i.category == cat)
                    .filter(|i| {
                        filter.is_empty() || i.description.to_lowercase().contains(&filter) || i.id.contains(&filter)
                    })
                    .collect();
                if items.is_empty() {
                    continue;
                }
                let header = egui::CollapsingHeader::new(cat).default_open(false);
                let header = if filter.is_empty() { header } else { header.open(Some(true)) };
                header.show(ui, |ui| {
                    for item in items {
                        let active = frame.tool == item.id;
                        if ui
                            .selectable_label(active, &item.description)
                            .on_hover_text("Then click on the page")
                            .clicked()
                        {
                            events.push(UiEvent::Tool { tool: item.id.clone() });
                        }
                    }
                });
            }
        });
        for ev in events {
            self.send(ev);
        }
    }

    fn black_box_window(&mut self, ctx: &egui::Context) {
        let mut open = self.black_box.open;
        let mut create = None;
        egui::Window::new("New black box").open(&mut open).default_width(420.0).show(ctx, |ui| {
            let b = &mut self.black_box;
            ui.small("For devices such as inverters, safety modules or power supplies: a box with the terminals named as on the device. Names are separated by commas.");
            egui::Grid::new("black-box").num_columns(2).show(ui, |ui| {
                let fields: [(&str, &mut String, &str); 7] = [
                    ("Description", &mut b.description, "Inverter"),
                    ("Letter code", &mut b.prefix, "-A"),
                    ("Top terminals", &mut b.top, "L1, L2, L3, PE"),
                    ("Bottom terminals", &mut b.bottom, "U, V, W"),
                    ("Left terminals", &mut b.left, ""),
                    ("Right terminals", &mut b.right, "DI0, DI1, 0V"),
                    ("Joined inside", &mut b.bridges, "L1, L1.1, L1.2; N, N.1"),
                ];
                for (label, value, hint) in fields {
                    ui.label(label);
                    ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(280.0));
                    ui.end_row();
                }
            });
            let spec = ecad_editor::BlackBox {
                description: b.description.trim().to_owned(),
                tag_prefix: b.prefix.trim().to_owned(),
                top: names(&b.top),
                bottom: names(&b.bottom),
                left: names(&b.left),
                right: names(&b.right),
                // Groups separated by semicolons.
                bridges: b.bridges.split(';').map(names).filter(|g| !g.is_empty()).collect(),
            };
            let valid = spec.is_valid();
            if !valid {
                ui.small("Give it at least one terminal; names must be unique. Each joined group needs two or more of the box's terminals.");
            }
            if ui.add_enabled(valid, egui::Button::new("Create and place")).clicked() {
                create = Some(spec);
            }
        });
        self.black_box.open = open && create.is_none();
        if let Some(spec) = create {
            self.send(UiEvent::CreateBlackBox { spec });
        }
    }

    /// The shown page's underlay: import one, or show, place and remove it.
    fn underlay(&mut self, ui: &mut egui::Ui, frame: &Frame, events: &mut Vec<UiEvent>) {
        let tip = "An existing drawing (DXF or DWG) shown faintly behind this page, to redraw over. \
                   Not snapped to, checked or exported.";
        let Some(u) = &frame.underlay else {
            ui.horizontal(|ui| {
                if ui.button("Import underlay…").on_hover_text(tip).clicked()
                    && let Some(path) = rfd::FileDialog::new().add_filter("Drawing", &["dxf", "dwg"]).pick_file()
                {
                    events.push(UiEvent::ImportUnderlay { path, units: self.underlay_units });
                }
                let shown = self.underlay_units.map_or("units: from file", |u| u.name());
                egui::ComboBox::from_id_salt("underlay-units").selected_text(shown).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.underlay_units, None, "units: from file")
                        .on_hover_text("The file's own units; mm if it gives none");
                    for u in ecad_model::underlay::Units::ALL {
                        ui.selectable_value(&mut self.underlay_units, Some(u), u.name());
                    }
                });
            });
            return;
        };
        let key = Some(format!("{:?} {} {} {} {}", frame.page, u.source, u.x, u.y, u.scale));
        if key != self.underlay_fields.0 {
            self.underlay_fields = (key, u.x, u.y, u.scale);
        }
        ui.horizontal(|ui| {
            let mut visible = u.visible;
            let label =
                format!("Underlay {} ({}, {}{})", u.source, u.ratio, u.units, if u.units_assumed { "?" } else { "" });
            let tip = if u.units_assumed {
                "The file gave no units: taken as mm. Import again choosing its units if not."
            } else {
                tip
            };
            if ui.checkbox(&mut visible, label).on_hover_text(tip).changed() {
                events.push(UiEvent::ShowUnderlay { visible });
            }
            if ui.small_button("Remove").on_hover_text("Take the underlay off this page (undoable)").clicked() {
                events.push(UiEvent::RemoveUnderlay);
            }
        });
        ui.horizontal(|ui| {
            let (_, x, y, scale) = &mut self.underlay_fields;
            ui.label("At");
            ui.add(egui::DragValue::new(x).speed(1.0).suffix(" mm"));
            ui.add(egui::DragValue::new(y).speed(1.0).suffix(" mm"));
            ui.label("Scale");
            ui.add(egui::DragValue::new(scale).speed(0.01).range(0.001..=1000.0))
                .on_hover_text("Page mm per drawing unit");
            let changed = (*x, *y, *scale) != (u.x, u.y, u.scale);
            if ui.add_enabled(changed, egui::Button::new("Apply")).clicked() {
                events.push(UiEvent::PlaceUnderlay { x: *x, y: *y, scale: *scale });
            }
        });
    }

    fn pages(&mut self, ui: &mut egui::Ui, frame: &Frame) {
        ui.heading("Pages");
        let mut events = Vec::new();
        // Room below for the page fields and the symbol library.
        egui::ScrollArea::vertical().id_salt("pages").max_height(160.0).show(ui, |ui| {
            for p in &frame.pages {
                let label =
                    if p.description.is_empty() { p.name.clone() } else { format!("{}  {}", p.name, p.description) };
                if ui.selectable_label(p.id == frame.page, label).clicked() && p.id != frame.page {
                    events.push(UiEvent::ShowPage { id: p.id });
                }
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Add").on_hover_text("New page after this one").clicked() {
                events.push(UiEvent::AddPage);
            }
            if ui
                .button("Add layout")
                .on_hover_text(
                    "New layout page with a mounting plate (600 x 800 mm; change it in the list on the left)",
                )
                .clicked()
            {
                events.push(UiEvent::AddLayoutPage { width: 600.0, height: 800.0 });
            }
            let deletable = frame.pages.len() > 1;
            if ui
                .add_enabled(deletable, egui::Button::new("Delete"))
                .on_hover_text("Delete this page and everything on it (undoable)")
                .clicked()
            {
                events.push(UiEvent::DeletePage);
            }
            if ui.button("▲").on_hover_text("Move earlier").clicked() {
                events.push(UiEvent::MovePage { delta: -1 });
            }
            if ui.button("▼").on_hover_text("Move later").clicked() {
                events.push(UiEvent::MovePage { delta: 1 });
            }
        });
        if ui.button("Add machine layout").on_hover_text("Plan equipment without creating wiring").clicked() {
            events.push(UiEvent::AddMachineOverview);
        }
        self.underlay(ui, frame, &mut events);
        ui.separator();
        if let Some(current) = frame.pages.iter().find(|p| p.id == frame.page) {
            let fields = &mut self.page_fields;
            if fields.project != self.session.dir() {
                fields.project = self.session.dir().to_owned();
                fields.drafts.clear();
            }
            fields.drafts.retain(|id, _| frame.pages.iter().any(|page| page.id == *id));
            let original = PageText {
                name: current.name.clone(),
                description: current.description.clone(),
                subtitle: current.subtitle.clone(),
            };
            let draft = fields
                .drafts
                .entry(current.id)
                .or_insert_with(|| PageDraft { original: original.clone(), edited: original.clone() });
            // Undo, redo, or another editor command can change the source of a draft.
            if draft.original != original {
                *draft = PageDraft { original: original.clone(), edited: original };
            }

            ui.label("Page number");
            let number = ui.text_edit_singleline(&mut draft.edited.name);
            ui.label("Page content");
            let description = ui.text_edit_singleline(&mut draft.edited.description);
            ui.label("Second line").on_hover_text("Printed under the page content, e.g. in a second language");
            let subtitle = ui.text_edit_singleline(&mut draft.edited.subtitle);
            let changed = draft.edited.name.trim() != draft.original.name
                || draft.edited.description.trim() != draft.original.description
                || draft.edited.subtitle.trim() != draft.original.subtitle;
            let enter = [number, description, subtitle].iter().any(egui::Response::lost_focus)
                && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let (mut apply, mut reset) = (false, false);
            ui.horizontal(|ui| {
                apply = ui
                    .add_enabled(changed, egui::Button::new("Apply page details"))
                    .on_hover_text("Update the page and title block; use Save to write the project to disk")
                    .clicked();
                reset = ui.add_enabled(changed, egui::Button::new("Reset")).clicked();
            });
            if reset {
                draft.edited = draft.original.clone();
            } else if changed && (apply || enter) {
                events.push(UiEvent::ApplyPageDetails {
                    page: current.id,
                    name: draft.edited.name.clone(),
                    description: draft.edited.description.clone(),
                    subtitle: draft.edited.subtitle.clone(),
                });
                ui.ctx().request_repaint();
            }
            if !changed || reset {
                fields.drafts.remove(&current.id);
            }
            ui.small("PageUp / PageDown switch pages.");
        }
        for ev in events {
            self.send(ev);
        }
    }

    fn project_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        let key = Some(format!(
            "{} {:?} {:?} {:?} {:?}",
            frame.project_name, frame.info, frame.naming, frame.sheet, frame.wire_lengths
        ));
        if key != self.project_fields.key {
            self.project_fields = ProjectFields {
                key,
                name: frame.project_name.clone(),
                info: frame.info.clone(),
                naming: frame.naming.clone(),
                wire_lengths: frame.wire_lengths,
                grid: frame.sheet,
            };
        }
        let mut open = self.show_project;
        let mut events = Vec::new();
        egui::Window::new("Project settings").open(&mut open).default_size([560.0, 420.0]).show(ctx, |ui| {
            let f = &mut self.project_fields;
            ui.strong("Title block");
            egui::Grid::new("project-info").num_columns(2).show(ui, |ui| {
                let fields: [(&str, &mut String); 6] = [
                    ("Project", &mut f.name),
                    ("Customer", &mut f.info.customer),
                    ("Plant / machine", &mut f.info.plant),
                    ("Diagram code", &mut f.info.code),
                    ("Designer", &mut f.info.designer),
                    ("Date", &mut f.info.date),
                ];
                for (label, value) in fields {
                    ui.label(label);
                    ui.add(egui::TextEdit::singleline(value).desired_width(320.0));
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
            ui.strong("Revisions");
            ui.small("Newest last; the title block shows the last three.");
            let mut remove = None;
            egui::Grid::new("revisions").num_columns(5).show(ui, |ui| {
                for label in ["Rev.", "Change", "Date", "By", ""] {
                    ui.small(label);
                }
                ui.end_row();
                for (i, r) in f.info.revisions.iter_mut().enumerate() {
                    ui.add(egui::TextEdit::singleline(&mut r.index).desired_width(32.0));
                    ui.add(egui::TextEdit::singleline(&mut r.change).desired_width(220.0));
                    ui.add(egui::TextEdit::singleline(&mut r.date).desired_width(84.0));
                    ui.add(egui::TextEdit::singleline(&mut r.by).desired_width(48.0));
                    if ui.small_button("✕").on_hover_text("Remove this revision").clicked() {
                        remove = Some(i);
                    }
                    ui.end_row();
                }
            });
            if let Some(i) = remove {
                f.info.revisions.remove(i);
            }
            if ui.button("Add revision").clicked() {
                let index = f.info.revisions.last().and_then(|r| r.index.parse::<u32>().ok()).map_or(0, |n| n + 1);
                f.info.revisions.push(ecad_editor::Revision { index: index.to_string(), ..Default::default() });
            }
            ui.add_space(4.0);
            let changed = f.name.trim() != frame.project_name || f.info != frame.info;
            ui.horizontal(|ui| {
                if ui.add_enabled(changed, egui::Button::new("Apply")).clicked() {
                    events.push(UiEvent::ProjectInfo { name: f.name.clone(), info: f.info.clone() });
                }
                if ui.add_enabled(changed, egui::Button::new("Revert")).clicked() {
                    f.key = None;
                }
            });
            ui.separator();
            ui.strong("Naming");
            egui::Grid::new("naming").num_columns(2).show(ui, |ui| {
                ui.label("Device tags");
                ui.add(egui::TextEdit::singleline(&mut f.naming.tag_format).desired_width(200.0))
                    .on_hover_text("{page} page name, {letters} the symbol's letter code, {n} the next number: -{letters}{n} gives -K1, {page}{letters}{n} gives A2SB1");
                ui.end_row();
                ui.label("Wire numbers");
                ui.horizontal(|ui| {
                    ui.radio_value(&mut f.naming.wire_numbering, ecad_editor::WireNumbering::PerWire, "one per wire");
                    ui.radio_value(&mut f.naming.wire_numbering, ecad_editor::WireNumbering::PerPotential, "one per potential");
                });
                ui.end_row();
                ui.label("Wire number format");
                ui.add(egui::TextEdit::singleline(&mut f.naming.wire_format).desired_width(200.0))
                    .on_hover_text("{page} page name, {n} or {n:02} the next number: W{n} gives W1, {page}{n:02} gives P201. Per potential, a named potential (L+, +A100) uses its name");
                ui.end_row();
                ui.label("PLC wires");
                ui.add(egui::TextEdit::singleline(&mut f.naming.plc_wire_format).hint_text("off").desired_width(200.0))
                    .on_hover_text("Wires on a PLC channel numbered from its address: {io}{byte}{bit:02} gives I005 for I0.5 and O306 for Q3.6. {address} is the whole address. Empty: off");
                ui.end_row();
            });
            let naming_changed = f.naming != frame.naming;
            ui.horizontal(|ui| {
                if ui.add_enabled(naming_changed, egui::Button::new("Apply naming")).clicked() {
                    events.push(UiEvent::Naming { naming: f.naming.clone() });
                }
                if ui
                    .add_enabled(!naming_changed, egui::Button::new("Renumber all wires…"))
                    .on_hover_text("Preview numbering every wire again from the format, page by page; confirm to apply (undoable)")
                    .clicked()
                {
                    events.push(UiEvent::PreviewRenumbering { scope: RenumberScope::Wires });
                }
                if ui
                    .button("Renumber all devices…")
                    .on_hover_text("Preview numbering every device tag again per prefix, in drawing order; confirm to apply")
                    .clicked()
                {
                    events.push(UiEvent::PreviewRenumbering { scope: RenumberScope::Devices });
                }
                if ui
                    .button("Renumber all pages…")
                    .on_hover_text("Preview numbering the pages again in page order; confirm to apply")
                    .clicked()
                {
                    events.push(UiEvent::PreviewRenumbering { scope: RenumberScope::Pages });
                }
            });
            ui.horizontal(|ui| {
                use ecad_model::numbering::TagScope;
                ui.label(format!("Device numbering: {}", frame.tag_scope.label()));
                let target = if frame.tag_scope.is_project() { TagScope::Section } else { TagScope::Project };
                if ui.button(format!("Change to {}…", target.label())).clicked() {
                    events.push(UiEvent::PreviewRenumbering { scope: RenumberScope::TagScope(target) });
                }
            });
            ui.small("New devices and wires follow the naming; existing tags, numbers and pages are never renumbered unless you confirm a renumbering.");
            ui.add_space(6.0);
            ui.strong("Engineering interface");
            ui.small("Which operation classes trusted CLI automation may apply with --apply. Global operations (renumbering) and safety-related changes are never included: they need a reviewed change set.");
            ui.horizontal(|ui| {
                for class in ecad_model::policy::AutomationClass::ALL {
                    let mut on = frame.automation.contains(&class);
                    if ui.checkbox(&mut on, class.label()).changed() {
                        let mut classes: Vec<_> = frame.automation.iter().copied().filter(|c| *c != class).collect();
                        if on {
                            classes.push(class);
                        }
                        events.push(UiEvent::SetAutomation { classes });
                    }
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Verify project folder").on_hover_text("Compare the files with the committed manifest").clicked() {
                    events.push(UiEvent::VerifyProject);
                }
                if ui.button("Release check").on_hover_text("The shared release validation").clicked() {
                    events.push(UiEvent::ReleaseCheck);
                }
            });
            if let Some(r) = &frame.release {
                ui.label(r.summary());
            }
            ui.separator();
            ui.strong("Wire lengths");
            let lengths = &mut f.wire_lengths;
            ui.horizontal(|ui| {
                ui.label("Spare per end");
                ui.add(egui::DragValue::new(&mut lengths.spare_per_end).range(0.0..=2000.0).speed(5.0).suffix(" mm"));
                ui.label("Round up to");
                ui.add(egui::DragValue::new(&mut lengths.round_to).range(0.0..=1000.0).speed(5.0).suffix(" mm"));
                if ui.add_enabled(*lengths != frame.wire_lengths, egui::Button::new("Apply")).clicked() {
                    events.push(UiEvent::WireLengths { settings: *lengths });
                }
            });
            ui.small("Lengths run from each device to the nearest duct, along the ducts, and out again; 0 rounding keeps them exact.");
            ui.separator();
            ui.strong("Sheet grid");
            let grid = &mut f.grid;
            ui.horizontal(|ui| {
                ui.label("Columns");
                ui.add(egui::DragValue::new(&mut grid.columns).range(1..=50));
                ui.label("numbered from");
                egui::ComboBox::from_id_salt("first-column").selected_text(grid.first_column.to_string()).show_ui(
                    ui,
                    |ui| {
                        ui.selectable_value(&mut grid.first_column, 0, "0");
                        ui.selectable_value(&mut grid.first_column, 1, "1");
                    },
                );
                ui.label("Rows");
                ui.add(egui::DragValue::new(&mut grid.rows).range(0..=26))
                    .on_hover_text("Lettered A, B, C…; 0 for none");
            });
            let example = if grid.rows > 0 {
                "References look like 3/2F (page 3, column 2, row F)."
            } else {
                "References look like 3.2 (page 3, column 2)."
            };
            ui.small(example);
            if ui.add_enabled(*grid != frame.sheet, egui::Button::new("Apply grid")).clicked() {
                events.push(UiEvent::SheetGrid {
                    columns: grid.columns,
                    first_column: grid.first_column,
                    rows: grid.rows,
                });
            }
        });
        self.show_project = open;
        for ev in events {
            self.send(ev);
        }
    }

    fn cables_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        let mut open = self.show_cables;
        let mut events = Vec::new();
        egui::Window::new("Cables").open(&mut open).default_size([520.0, 320.0]).show(ctx, |ui| {
            ui.small("Put a wire in a cable from the wire's panel: pick the cable and type the core.");
            let ids: Vec<String> = frame.cables.iter().map(|c| format!("{:?}", c.id)).collect();
            self.cable_edits.retain(|k, _| ids.contains(k));
            egui::Grid::new("cables-grid").striped(true).num_columns(7).show(ui, |ui| {
                for h in ["Tag", "Type", "Cores", "Size (mm²)", "Shield", "Wires", ""] {
                    ui.strong(h);
                }
                ui.end_row();
                for c in &frame.cables {
                    let current = CableEdit {
                        tag: c.tag.clone(),
                        kind: c.kind.clone(),
                        cores: c.cores,
                        shielded: c.shielded,
                        core_size: c.core_size.clone(),
                    };
                    let buf = self.cable_edits.entry(format!("{:?}", c.id)).or_insert_with(|| current.clone());
                    let t = ui.add(egui::TextEdit::singleline(&mut buf.tag).desired_width(80.0));
                    let k = ui.add(egui::TextEdit::singleline(&mut buf.kind).desired_width(140.0));
                    let n = ui.add(egui::DragValue::new(&mut buf.cores).range(0..=99));
                    let area = ui.add(egui::TextEdit::singleline(&mut buf.core_size).desired_width(65.0));
                    let s = ui.checkbox(&mut buf.shielded, "");
                    ui.label(c.used.to_string());
                    let commit = t.lost_focus()
                        || k.lost_focus()
                        || n.drag_stopped()
                        || n.lost_focus()
                        || area.lost_focus()
                        || s.changed();
                    if commit && *buf != current {
                        events.push(UiEvent::UpdateCable {
                            id: c.id,
                            tag: buf.tag.clone(),
                            kind: buf.kind.clone(),
                            cores: buf.cores,
                            shielded: buf.shielded,
                            core_size: Some(buf.core_size.clone()),
                        });
                    }
                    if ui
                        .add_enabled(c.used == 0, egui::Button::new("✕").small())
                        .on_hover_text("Remove (only when no wire uses it)")
                        .clicked()
                    {
                        events.push(UiEvent::RemoveCable { id: c.id });
                    }
                    ui.end_row();
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                let b = &mut self.new_cable;
                ui.add(egui::TextEdit::singleline(&mut b.tag).hint_text("-WM1").desired_width(80.0));
                ui.add(egui::TextEdit::singleline(&mut b.kind).hint_text("4G2,5").desired_width(140.0));
                ui.add(egui::DragValue::new(&mut b.cores).range(0..=99).prefix("cores "));
                ui.add(egui::TextEdit::singleline(&mut b.core_size).desired_width(65.0).hint_text("mm²"));
                ui.checkbox(&mut b.shielded, "shield");
                if ui.add_enabled(!b.tag.trim().is_empty(), egui::Button::new("Add")).clicked() {
                    events.push(UiEvent::AddCable {
                        tag: b.tag.clone(),
                        kind: b.kind.clone(),
                        cores: b.cores,
                        shielded: b.shielded,
                        core_size: Some(b.core_size.clone()),
                    });
                    *b = CableEdit::default();
                }
            });
        });
        self.show_cables = open;
        for ev in events {
            self.send(ev);
        }
    }

    fn parts_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        let mut open = self.show_parts;
        let mut events = Vec::new();
        egui::Window::new("Parts catalogue").open(&mut open).default_size([640.0, 420.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .button("Import list…")
                    .on_hover_text("A CSV or Excel product list: previewed, matched by manufacturer and number, conflicts listed; applied when confirmed")
                    .clicked()
                    && let Some(path) = rfd::FileDialog::new().add_filter("Product lists", &["csv", "txt", "tsv", "xlsx", "xlsm"]).pick_file()
                {
                    events.push(UiEvent::ImportParts { path });
                }
                ui.label(format!("{} parts", frame.parts.len()));
            });
            ui.separator();
            // Keep edit buffers in step with the catalogue.
            self.part_edits.retain(|id, _| frame.parts.iter().any(|p| &p.id == id));
            egui::ScrollArea::vertical().max_height(ui.available_height() - 40.0).show(ui, |ui| {
                egui::Grid::new("parts-grid").striped(true).num_columns(7).show(ui, |ui| {
                    ui.strong("Part number");
                    ui.strong("Manufacturer");
                    ui.strong("Description");
                    ui.strong("Internal code");
                    ui.strong("Contacts").on_hover_text(
                        "Auxiliary contacts as printed on the part: 13-14 (NO), 21-22 (NC), 11-12-14 (changeover). \
                         Contacts drawn for a device take their numbers from these.",
                    );
                    ui.strong("Size (mm)")
                        .on_hover_text("Width x height (x depth), for the panel layout: 45 x 90 x 75");
                    ui.label("");
                    ui.end_row();
                    for part in &frame.parts {
                        let buf = self.part_edits.entry(part.id).or_insert_with(|| {
                            (
                                part.manufacturer.clone(),
                                part.description.clone(),
                                part.code.clone(),
                                part.contacts.join(" "),
                                ecad_model_size(part),
                            )
                        });
                        ui.label(&part.number);
                        let m = ui.add_sized([130.0, 20.0], egui::TextEdit::singleline(&mut buf.0));
                        let d = ui.add_sized([260.0, 20.0], egui::TextEdit::singleline(&mut buf.1));
                        let c = ui.add_sized([90.0, 20.0], egui::TextEdit::singleline(&mut buf.2));
                        let k = ui
                            .add_sized([110.0, 20.0], egui::TextEdit::singleline(&mut buf.3).hint_text("13-14 21-22"));
                        let z =
                            ui.add_sized([110.0, 20.0], egui::TextEdit::singleline(&mut buf.4).hint_text("45 x 90"));
                        if (m.lost_focus() || d.lost_focus() || c.lost_focus())
                            && (buf.0 != part.manufacturer || buf.1 != part.description || buf.2 != part.code)
                        {
                            events.push(UiEvent::UpdatePart {
                                part: ecad_editor::Part {
                                    manufacturer: buf.0.trim().to_owned(),
                                    description: buf.1.trim().to_owned(),
                                    code: buf.2.trim().to_owned(),
                                    ..part.clone()
                                },
                            });
                        }
                        if z.lost_focus() && buf.4.trim() != ecad_model_size(part) {
                            events.push(UiEvent::PartSize { product: part.id, size: buf.4.clone() });
                            self.part_edits.remove(&part.id);
                            ui.end_row();
                            continue;
                        }
                        if k.lost_focus() && buf.3.trim() != part.contacts.join(" ") {
                            events.push(UiEvent::PartContacts { product: part.id, contacts: buf.3.clone() });
                            // Show the catalogue's version again (normalised, or unchanged if refused).
                            self.part_edits.remove(&part.id);
                        }
                        if ui.small_button("✕").on_hover_text("Remove from the catalogue").clicked() {
                            events.push(UiEvent::RemovePart { product: part.id });
                        }
                        ui.end_row();
                    }
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                let (n, m, d, c) = &mut self.new_part;
                ui.add(egui::TextEdit::singleline(n).hint_text("Part number").desired_width(120.0));
                ui.add(egui::TextEdit::singleline(m).hint_text("Manufacturer").desired_width(120.0));
                ui.add(egui::TextEdit::singleline(d).hint_text("Description").desired_width(240.0));
                ui.add(egui::TextEdit::singleline(c).hint_text("Internal code").desired_width(90.0));
                if ui.add_enabled(!n.trim().is_empty(), egui::Button::new("Add")).clicked() {
                    events.push(UiEvent::AddPart {
                        // A new product of its own (D7): another maker may use the same number.
                        part: ecad_editor::Part {
                            id: ecad_editor::ProductId::new(),
                            manufacturer: m.trim().to_owned(),
                            description: d.trim().to_owned(),
                            code: c.trim().to_owned(),
                            ..ecad_editor::Part::new(n.trim())
                        },
                    });
                    self.new_part = Default::default();
                }
            });
        });
        self.show_parts = open;
        for ev in events {
            self.send(ev);
        }
    }

    /// The preview of a global renumbering: every change, then confirm or cancel (S0).
    fn renumbering(&mut self, ctx: &egui::Context, r: &RenumberingInfo) {
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("renumbering")).show(ctx, |ui| {
            ui.set_max_width(480.0);
            ui.heading(&r.title);
            ui.label(format!("{} changes. Ids, wires and drawings stay as they are.", r.changes.len()));
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                egui::Grid::new("renumbering-changes").striped(true).show(ui, |ui| {
                    for (what, from, to) in &r.changes {
                        ui.label(what);
                        ui.label(format!("{from} → {to}"));
                        ui.end_row();
                    }
                });
                if !r.relabelled.is_empty() {
                    ui.add_space(6.0);
                    ui.strong(format!("{} full designations change", r.relabelled.len()));
                    egui::Grid::new("renumbering-relabelled").striped(true).show(ui, |ui| {
                        for (tag, from, to) in &r.relabelled {
                            ui.label(tag);
                            ui.label(format!("{from} → {to}"));
                            ui.end_row();
                        }
                    });
                }
                for s in &r.safety {
                    ui.colored_label(egui::Color32::from_rgb(200, 120, 0), format!("Safety: {s}"));
                }
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Confirm changes").clicked() {
                    answer = Some(UiEvent::ConfirmRenumbering);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    answer = Some(UiEvent::CancelRenumbering);
                }
            });
        });
        if let Some(event) = answer {
            self.send(event);
        }
    }

    /// The preview of a structure edit that relabels devices, proposes structure from tags or
    /// takes something out of safety (M8): every change, then confirm or cancel (D3).
    fn structure_change(&mut self, ctx: &egui::Context, c: &ecad_editor::session::StructureChangeInfo) {
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("structure-change")).show(ctx, |ui| {
            ui.set_max_width(560.0);
            ui.heading(&c.title);
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                if !c.relabelled.is_empty() {
                    ui.strong(format!("{} devices relabelled", c.relabelled.len()));
                    egui::Grid::new("structure-relabelled").striped(true).show(ui, |ui| {
                        for (tag, from, to) in &c.relabelled {
                            ui.label(tag);
                            ui.label(format!("{from} → {to}"));
                            ui.end_row();
                        }
                    });
                }
                if !c.structure.is_empty() {
                    ui.add_space(6.0);
                    ui.strong("Sections and locations");
                    for (what, from, to) in &c.structure {
                        ui.label(match (from.is_empty(), to.is_empty()) {
                            (true, _) => format!("{what}: {to}"),
                            (_, true) => format!("{what}: {from}"),
                            _ if from == to => format!("{what}: {to}"),
                            _ => format!("{what}: {from} → {to}"),
                        });
                    }
                }
                if !c.renamed.is_empty() {
                    ui.add_space(6.0);
                    ui.strong("Tags (printed designations stay the same)");
                    for (from, to) in &c.renamed {
                        ui.label(format!("{from} → {to}"));
                    }
                }
                if !c.pages.is_empty() {
                    ui.small(format!("Pages redrawn: {}", c.pages.join(", ")));
                }
                for s in &c.safety {
                    ui.colored_label(egui::Color32::from_rgb(200, 120, 0), format!("Safety: {s}"));
                }
                for n in &c.notes {
                    ui.small(n);
                }
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Apply").clicked() {
                    answer = Some(UiEvent::ConfirmStructureChange);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    answer = Some(UiEvent::CancelStructureChange);
                }
            });
        });
        if let Some(event) = answer {
            self.send(event);
        }
    }

    /// The preview of a product change or import (M9): the terminal mapping, compatibility,
    /// conflicts to decide, notes and safety impact; then confirm or cancel.
    fn product_change(&mut self, ctx: &egui::Context, c: &ecad_editor::session::ProductChangeInfo) {
        let mut answer = Vec::new();
        egui::Modal::new(egui::Id::unique("product-change")).show(ctx, |ui| {
            ui.set_max_width(620.0);
            ui.heading(&c.title);
            ui.label("Nothing changes until you confirm. Device identities, wires and drawings stay as they are.");
            ui.small(&c.summary);
            egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                if !c.mapping.is_empty() {
                    ui.strong("Terminal mapping");
                    egui::Grid::new("product-mapping").striped(true).show(ui, |ui| {
                        for (from, to, by, wires, drawn) in &c.mapping {
                            ui.label(from);
                            ui.label(if to.is_empty() {
                                "no match: kept, flagged".to_owned()
                            } else {
                                format!("→ {to}")
                            });
                            ui.small(format!("{by}; {wires} wires{}", if *drawn { ", drawn" } else { "" }));
                            ui.end_row();
                        }
                    });
                }
                for i in &c.issues {
                    ui.colored_label(egui::Color32::from_rgb(200, 120, 0), format!("Compatibility: {i}"));
                }
                if !c.conflicts.is_empty() {
                    ui.strong("Conflicts: decide each");
                    egui::Grid::new("product-conflicts").striped(true).show(ui, |ui| {
                        for (key, ours, theirs, decided) in &c.conflicts {
                            ui.label(key.rsplit('/').next().unwrap_or(key));
                            if ui.selectable_label(decided.as_deref() == Some("Ours"), format!("keep {ours}")).clicked()
                            {
                                answer.push(UiEvent::DecideImport { key: key.clone(), take_incoming: false });
                            }
                            if ui
                                .selectable_label(decided.as_deref() == Some("Theirs"), format!("take {theirs}"))
                                .clicked()
                            {
                                answer.push(UiEvent::DecideImport { key: key.clone(), take_incoming: true });
                            }
                            ui.end_row();
                        }
                    });
                }
                for s in &c.safety {
                    ui.colored_label(egui::Color32::from_rgb(200, 120, 0), format!("Safety: {s}"));
                }
                for n in &c.notes {
                    ui.small(n);
                }
            });
            ui.add_space(12.0);
            // A change touching safety is confirmed with its safety impact, explicitly.
            let id = egui::Id::unique("product-change-safety");
            let mut confirmed = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
            if !c.safety.is_empty() {
                ui.checkbox(&mut confirmed, "I reviewed the safety impact");
                ui.data_mut(|d| d.insert_temp(id, confirmed));
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(c.ready && (c.safety.is_empty() || confirmed), egui::Button::new("Apply")).clicked() {
                    answer.push(UiEvent::ConfirmProductChange { confirm_safety: !c.safety.is_empty() && confirmed });
                    ui.data_mut(|d| d.remove::<bool>(id));
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    answer.push(UiEvent::CancelProductChange);
                }
            });
        });
        for event in answer {
            self.send(event);
        }
    }

    /// Libraries and the project's products (M9): search the project's libraries, take,
    /// refresh, replace and verify. Every action goes through the registry and is previewed.
    fn library_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        let mut open = self.show_library;
        let mut events = Vec::new();
        let op = |name: &str, args: serde_json::Value| UiEvent::Product { op: name.into(), args };
        egui::Window::new("Library").open(&mut open).default_size([660.0, 540.0]).show(ctx, |ui| {
            let l = &frame.library;
            let f = &mut self.library_fields;
            if l.libraries.is_empty() {
                ui.label("The project uses no components library: add one with `ecad library use`.");
            } else {
                ui.label(format!("Libraries, in order of preference: {}", l.libraries.join(", ")));
            }
            for p in &l.problems {
                ui.colored_label(egui::Color32::from_rgb(200, 60, 60), p);
            }
            if l.unresolved + l.unreconciled > 0 {
                ui.colored_label(
                    egui::Color32::from_rgb(200, 120, 0),
                    format!(
                        "{} to be selected, {} terminals to reconcile: release is blocked",
                        l.unresolved, l.unreconciled
                    ),
                );
            }
            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut f.search);
                if ui.button("Search").clicked() {
                    events.push(UiEvent::LibrarySearch { query: f.search.clone() });
                }
            });
            egui::ScrollArea::vertical().id_salt("library-hits").max_height(160.0).show(ui, |ui| {
                for h in &l.hits {
                    ui.horizontal(|ui| {
                        ui.label(format!("{} — {} ({})", h.label, h.description, h.library));
                        if h.in_project {
                            if ui.small_button("Refresh").clicked() {
                                events.push(op(
                                    "refresh_product",
                                    serde_json::json!({ "product": format!("id:{}", h.id) }),
                                ));
                            }
                        } else if ui.small_button("Take").clicked() {
                            events.push(op("take_product", serde_json::json!({ "product": format!("id:{}", h.id) })));
                        }
                    });
                }
            });
            ui.separator();
            ui.strong("Select or replace a device's product");
            ui.horizontal(|ui| {
                ui.label("Device");
                ui.add(egui::TextEdit::singleline(&mut f.device).desired_width(80.0));
                ui.label("Product");
                ui.add(egui::TextEdit::singleline(&mut f.product).desired_width(160.0));
                ui.checkbox(&mut f.accept, "accept incompatible");
                if ui.button("Preview").clicked() {
                    let mut args = serde_json::json!({ "device": f.device, "product": f.product });
                    if f.accept {
                        args["accept_incompatible"] = serde_json::json!("yes");
                    }
                    events.push(op("replace_product", args));
                }
            });
            ui.horizontal(|ui| {
                ui.label("Verify all data of");
                ui.add(egui::TextEdit::singleline(&mut f.verify).desired_width(160.0));
                if ui.button("Verify").clicked() {
                    events.push(op("verify_product", serde_json::json!({ "product": f.verify, "fields": "all" })));
                }
            });
            ui.separator();
            egui::CollapsingHeader::new("Library authoring").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("New library: folder");
                    ui.add(egui::TextEdit::singleline(&mut f.new_lib_path).desired_width(160.0));
                    ui.label("name");
                    ui.add(egui::TextEdit::singleline(&mut f.new_lib_name).desired_width(120.0));
                    if ui.button("Create").clicked() {
                        events.push(UiEvent::CreateLibrary {
                            path: f.new_lib_path.clone().into(),
                            name: f.new_lib_name.clone(),
                        });
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Library (name, id or position)");
                    ui.add(egui::TextEdit::singleline(&mut f.lib).hint_text("1").desired_width(120.0));
                });
                let which = if f.lib.trim().is_empty() { "1".to_owned() } else { f.lib.clone() };
                ui.horizontal(|ui| {
                    ui.label("New product");
                    ui.add(egui::TextEdit::singleline(&mut f.kind).hint_text("commercial").desired_width(80.0));
                    ui.add(egui::TextEdit::singleline(&mut f.number).hint_text("number").desired_width(80.0));
                    ui.add(egui::TextEdit::singleline(&mut f.manufacturer).hint_text("manufacturer").desired_width(90.0));
                });
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut f.description).hint_text("description").desired_width(140.0));
                    ui.add(egui::TextEdit::singleline(&mut f.class).hint_text("class").desired_width(80.0));
                    ui.add(egui::TextEdit::singleline(&mut f.functions).hint_text("coil:A1-A2 no:13-14").desired_width(140.0));
                    if ui.button("Preview").clicked() {
                        let kind = if f.kind.trim().is_empty() { "commercial".to_owned() } else { f.kind.clone() };
                        events.push(UiEvent::LibraryProduct {
                            library: which.clone(),
                            op: "create".into(),
                            args: serde_json::json!({
                                "kind": kind, "number": f.number, "manufacturer": f.manufacturer,
                                "description": f.description, "class": f.class, "functions": f.functions,
                            }),
                        });
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Edit");
                    ui.add(egui::TextEdit::singleline(&mut f.lib_product).hint_text("product").desired_width(110.0));
                    ui.add(egui::TextEdit::singleline(&mut f.field).hint_text("field").desired_width(80.0));
                    ui.add(egui::TextEdit::singleline(&mut f.value).hint_text("value").desired_width(110.0));
                    if ui.button("Preview").clicked() {
                        events.push(UiEvent::LibraryProduct {
                            library: which.clone(),
                            op: "edit".into(),
                            args: serde_json::json!({ "product": f.lib_product, "field": f.field, "value": f.value }),
                        });
                    }
                    if ui.button("Verify all").clicked() {
                        events.push(UiEvent::LibraryProduct {
                            library: which.clone(),
                            op: "verify".into(),
                            args: serde_json::json!({ "product": f.lib_product, "fields": "all" }),
                        });
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Import list");
                    ui.add(egui::TextEdit::singleline(&mut f.import_path).hint_text("CSV, Excel, XML or JSON").desired_width(160.0));
                    ui.add(egui::TextEdit::singleline(&mut f.source).hint_text("source").desired_width(100.0));
                    if ui.button("Preview").clicked() {
                        events.push(UiEvent::LibraryImport {
                            library: which.clone(),
                            path: f.import_path.clone().into(),
                            source: f.source.clone(),
                        });
                    }
                });
                ui.small("Each change is previewed and committed as one library revision; projects keep their pinned copies until refreshed (Refresh, above).");
                if ui
                    .button("Link layout rails and ducts to products")
                    .on_hover_text("From part numbers to product ids: previewed; ambiguous numbers are refused")
                    .clicked()
                {
                    events.push(op("link_panel_products", serde_json::json!({})));
                }
            });
            ui.separator();
            ui.strong(format!("The project's products ({})", l.products.len()));
            egui::ScrollArea::vertical().id_salt("library-products").show(ui, |ui| {
                egui::Grid::new("library-products-grid").striped(true).show(ui, |ui| {
                    for p in &l.products {
                        ui.label(&p.label);
                        ui.label(&p.kind);
                        ui.label(p.placeholder.clone().unwrap_or_else(|| "complete".into()));
                        ui.label(if p.library.is_empty() { "—".to_owned() } else { p.library.clone() });
                        ui.label(if p.unverified > 0 { format!("{} unverified", p.unverified) } else { String::new() });
                        ui.label(p.users.join(" "));
                        ui.end_row();
                    }
                });
            });
        });
        self.show_library = open;
        for event in events {
            self.send(event);
        }
    }

    /// Sections and locations: add, describe, rename, move, mark and remove them; the
    /// convention; structure from tag prefixes (M8). Every edit goes through the registry.
    fn structure_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        let mut open = self.show_structure;
        let mut events = Vec::new();
        let op = |name: &str, args: serde_json::Value| UiEvent::Structure { op: name.into(), args };
        egui::Window::new("Structure").open(&mut open).default_size([620.0, 520.0]).show(ctx, |ui| {
            let f = &mut self.structure_fields;
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (title, rows, entity) in
                    [("Sections (=)", &frame.structure.sections, "section"), ("Locations (+)", &frame.structure.locations, "location")]
                {
                    ui.heading(title);
                    let parents = rows.clone();
                    egui::Grid::new(format!("structure-{entity}")).striped(true).num_columns(6).show(ui, |ui| {
                        for row in rows {
                            ui.label(format!("{}{}", "   ".repeat(row.depth), row.designation))
                                .on_hover_text(format!("{} device(s): {}", row.devices.len(), row.devices.join(" ")));
                            ui.label(if entity == "location" { row.kind.clone() } else { row.description.clone() });
                            if entity == "section" {
                                let mut marked = row.marked_safety_related;
                                let label = if row.safety_related && !marked { "Safety (above)" } else { "Safety" };
                                if ui.checkbox(&mut marked, label).changed() {
                                    events.push(op(
                                        "mark_section_safety",
                                        serde_json::json!({ "section": row.designation, "related": if marked { "yes" } else { "no" } }),
                                    ));
                                }
                            } else {
                                ui.label("");
                            }
                            let name = f.renames.entry(row.designation.clone()).or_insert_with(|| row.name.clone());
                            let edit = ui.add(egui::TextEdit::singleline(name).desired_width(70.0));
                            if edit.lost_focus() && name.trim() != row.name && !name.trim().is_empty() {
                                events.push(op(
                                    &format!("rename_{entity}"),
                                    serde_json::json!({ entity: row.designation, "name": name.trim() }),
                                ));
                            }
                            let current = parent_of(&row.designation);
                            if let Some(chosen) =
                                structure_choice(ui, &format!("move-{}", row.designation), "", &current, &parents)
                                && chosen != current
                            {
                                events.push(op(
                                    &format!("move_{entity}"),
                                    serde_json::json!({ entity: row.designation, "parent": chosen }),
                                ));
                            }
                            if ui.add_enabled(row.devices.is_empty(), egui::Button::new("Remove")).clicked() {
                                events.push(op(&format!("remove_{entity}"), serde_json::json!({ entity: row.designation })));
                            }
                            ui.end_row();
                        }
                    });
                    ui.horizontal(|ui| {
                        if entity == "section" {
                            ui.add(egui::TextEdit::singleline(&mut f.new_section).hint_text("=CONV.DRV").desired_width(120.0));
                            ui.add(egui::TextEdit::singleline(&mut f.new_section_description).hint_text("What it does"));
                            if ui.add_enabled(!f.new_section.trim().is_empty(), egui::Button::new("Add section")).clicked() {
                                events.push(op(
                                    "add_section",
                                    serde_json::json!({ "designation": f.new_section.trim(), "description": f.new_section_description.trim() }),
                                ));
                                f.new_section.clear();
                                f.new_section_description.clear();
                            }
                        } else {
                            ui.add(egui::TextEdit::singleline(&mut f.new_location).hint_text("+CAB.P").desired_width(120.0));
                            egui::ComboBox::from_id_salt("new-location-kind")
                                .selected_text(if f.new_location_kind.is_empty() { "other" } else { &f.new_location_kind })
                                .show_ui(ui, |ui| {
                                    for k in ecad_model::structure::LocationKind::NAMES {
                                        ui.selectable_value(&mut f.new_location_kind, k.to_owned(), k);
                                    }
                                });
                            ui.add(egui::TextEdit::singleline(&mut f.new_location_description).hint_text("What it is"));
                            if ui.add_enabled(!f.new_location.trim().is_empty(), egui::Button::new("Add location")).clicked() {
                                let kind = if f.new_location_kind.is_empty() { "other" } else { &f.new_location_kind };
                                events.push(op(
                                    "add_location",
                                    serde_json::json!({ "designation": f.new_location.trim(), "kind": kind, "description": f.new_location_description.trim() }),
                                ));
                                f.new_location.clear();
                                f.new_location_description.clear();
                            }
                        }
                    });
                    ui.add_space(10.0);
                }
                ui.heading("Designations");
                let c = &frame.structure.convention;
                ui.horizontal(|ui| {
                    let dot = c.levels == ecad_model::structure::Levels::Dot;
                    if ui.selectable_label(dot, "=CONV.DRV").clicked() && !dot {
                        events.push(op("set_designation_convention", serde_json::json!({ "levels": "dot" })));
                    }
                    if ui.selectable_label(!dot, "=CONV=DRV").clicked() && dot {
                        events.push(op("set_designation_convention", serde_json::json!({ "levels": "prefix" })));
                    }
                    let first = c.order == ecad_model::structure::Order::FunctionFirst;
                    if ui.selectable_label(first, "=…+…-K1").clicked() && !first {
                        events.push(op("set_designation_convention", serde_json::json!({ "order": "function-first" })));
                    }
                    if ui.selectable_label(!first, "+…=…-K1").clicked() && first {
                        events.push(op("set_designation_convention", serde_json::json!({ "order": "location-first" })));
                    }
                });
                ui.small("Changing the convention relabels every assigned device: you see each one before it applies.");
                ui.add_space(10.0);
                if ui
                    .button("Structure from tags")
                    .on_hover_text("Make sections, locations and assignments from tags written like =CONV.DRV+CAB.P-K1; nothing printed changes")
                    .clicked()
                {
                    events.push(op("propose_structure", serde_json::json!({})));
                }
            });
        });
        self.show_structure = open;
        for ev in events {
            self.send(ev);
        }
    }

    /// The review panel (AI0): the trusted, application-controlled interface where a person
    /// approves the exact proposal they reviewed (D32).
    fn proposals_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        let mut open = self.show_proposals;
        let mut events = Vec::new();
        egui::Window::new("Proposals").open(&mut open).default_size([640.0, 480.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Refresh").clicked() {
                    events.push(UiEvent::RefreshProposals);
                }
                ui.small(format!("Committed revision {}", frame.committed));
            });
            egui::ScrollArea::vertical().id_salt("proposal-list").max_height(140.0).show(ui, |ui| {
                for p in &frame.proposals {
                    ui.horizontal(|ui| {
                        if ui.button("Review").clicked() {
                            events.push(UiEvent::ReviewProposal { id: p.id.clone() });
                        }
                        ui.label(format!("{:?}", p.status));
                        ui.strong(&p.title);
                        ui.small(&p.actor);
                    });
                }
                if frame.proposals.is_empty() {
                    ui.label("No proposals. Assistants (MCP) and `ecad prepare` put them here.");
                }
            });
            let Some(r) = &frame.review else { return };
            ui.separator();
            ui.heading(&r.title);
            ui.label(format!("By {}", r.actor));
            if !r.rationale.is_empty() {
                ui.label(format!("Why: {}", r.rationale));
            }
            ui.small(format!("Hash {}", r.hash));
            ui.small(format!("Prepared at {}", r.base));
            if let Some(stale) = &r.stale {
                ui.colored_label(ERROR, format!("Stale: {stale}"));
            }
            for op in &r.operations {
                ui.monospace(op);
            }
            egui::ScrollArea::vertical().id_salt("affected").max_height(160.0).show(ui, |ui| {
                egui::Grid::new("affected-grid").striped(true).show(ui, |ui| {
                    for (what, before, after) in &r.affected {
                        ui.label(what);
                        ui.label(format!("{before} → {after}"));
                        ui.end_row();
                    }
                });
            });
            ui.label(format!("Pages: {}", if r.pages.is_empty() { "none".to_owned() } else { r.pages.join(", ") }));
            if !r.other.is_empty() {
                ui.label(format!("Also: {}", r.other.join(", ")));
            }
            ui.label(format!("Checks: {}", r.checks));
            for c in &r.new_checks {
                ui.colored_label(WARNING, format!("new: {c}"));
            }
            for c in &r.safety_direct {
                ui.colored_label(ERROR, format!("Safety (direct): {c}"));
            }
            for c in &r.safety_indirect {
                ui.colored_label(WARNING, format!("Safety (indirect): {c}"));
            }
            if r.needs_safety_confirmation {
                ui.checkbox(&mut self.confirm_safety, "I confirm the safety impact separately (Electric Studio documents safety circuits; it doesn't validate them)");
            }
            if r.needs_global_confirmation {
                ui.checkbox(&mut self.confirm_global, "I authorise this global operation (renumbering or relabelling) separately");
            }
            ui.horizontal(|ui| {
                let can = r.stale.is_none() && r.status == ecad_editor::change::Status::Pending;
                if ui.add_enabled(can, egui::Button::new("Approve and apply")).on_hover_text("Applied as one step, with its approval and change record; one undo reverts it").clicked() {
                    events.push(UiEvent::ApproveProposal { confirm_safety: self.confirm_safety, confirm_global: self.confirm_global });
                }
                if r.cli && ui.add_enabled(can, egui::Button::new("Approve for the CLI")).on_hover_text("Issue an approval that `ecad apply --expect` consumes once").clicked() {
                    events.push(UiEvent::ApproveForCli { confirm_safety: self.confirm_safety, confirm_global: self.confirm_global });
                }
                if ui
                    .add_enabled(
                        matches!(r.status, ecad_editor::change::Status::Pending | ecad_editor::change::Status::Approved),
                        egui::Button::new("Reject"),
                    )
                    .clicked()
                {
                    events.push(UiEvent::RejectProposal);
                }
                if ui.button("Close").clicked() {
                    events.push(UiEvent::CloseReview);
                }
            });
        });
        self.show_proposals = open;
        for e in events {
            if !matches!(e, UiEvent::RefreshProposals | UiEvent::CloseReview) {
                self.confirm_safety = false;
                self.confirm_global = false;
            }
            self.send(e);
        }
    }

    /// Engineering states (S1): baselines, the modification package and its approval,
    /// release, installation, cancel and reopen, change reports, archive and restore. Every
    /// binding action is reviewed first and confirmed after.
    fn states_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        let mut open = self.show_states;
        let mut events = Vec::new();
        let st = &frame.lifecycle.status;
        let f = &mut self.states;
        egui::Window::new("Engineering states").open(&mut open).default_size([680.0, 560.0]).show(ctx, |ui| {
            ui.small(format!("Committed revision {}", frame.committed));
            if let Some(why) = &frame.lifecycle.needs_package {
                ui.colored_label(WARNING, why);
            }
            match st["as_built"]["name"].as_str() {
                Some(n) => ui.label(format!("As built: {n}")),
                None => ui.label("No as-built baseline yet: the project is worked on directly"),
            };
            for b in st["awaiting_installation"].as_array().into_iter().flatten() {
                ui.label(format!(
                    "Awaiting installation: {} {} ({})",
                    b["kind"].as_str().unwrap_or(""),
                    b["name"].as_str().unwrap_or(""),
                    b["id"].as_str().unwrap_or("")
                ));
            }
            ui.separator();
            match st["open"].as_object() {
                Some(p) => {
                    ui.strong(format!(
                        "Open package: {} ({})",
                        p.get("title").and_then(|v| v.as_str()).unwrap_or(""),
                        p.get("status").and_then(|v| v.as_str()).unwrap_or("")
                    ));
                    if st["approval_valid"].as_bool() == Some(true) {
                        ui.label("Approval valid at the current revision");
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Review for approval").clicked() {
                            events.push(UiEvent::ReviewPackage);
                        }
                        ui.text_edit_singleline(&mut f.release_name).on_hover_text("Release name");
                        if ui.button("Review release").clicked() {
                            events.push(UiEvent::ReviewRelease { name: f.release_name.clone() });
                        }
                        if ui.button("Review cancel").clicked() {
                            events.push(UiEvent::ReviewCancelPackage);
                        }
                    });
                }
                None => {
                    ui.horizontal(|ui| {
                        ui.label("Title");
                        ui.text_edit_singleline(&mut f.title);
                        ui.label("Reason");
                        ui.text_edit_singleline(&mut f.reason);
                        if ui.add_enabled(!f.title.trim().is_empty(), egui::Button::new("Open package")).clicked() {
                            events.push(UiEvent::OpenPackage { title: f.title.clone(), reason: f.reason.clone() });
                        }
                    });
                    if st["as_built"].is_null() {
                        ui.horizontal(|ui| {
                            ui.text_edit_singleline(&mut f.release_name).on_hover_text("Release name");
                            if ui.button("Review first release").clicked() {
                                events.push(UiEvent::ReviewRelease { name: f.release_name.clone() });
                            }
                        });
                    }
                }
            }
            ui.horizontal(|ui| {
                ui.label("Installed baseline id");
                ui.text_edit_singleline(&mut f.install_baseline);
                ui.label("As-built name");
                ui.text_edit_singleline(&mut f.as_built_name);
            });
            ui.label("Commissioning deviations (JSON operations, empty for none):");
            ui.add(egui::TextEdit::multiline(&mut f.deviations).desired_rows(2).code_editor());
            if ui.add_enabled(!f.install_baseline.trim().is_empty(), egui::Button::new("Review installation")).clicked()
            {
                events.push(UiEvent::ReviewInstallation {
                    baseline: f.install_baseline.clone(),
                    deviations: f.deviations.clone(),
                    name: f.as_built_name.clone(),
                });
            }
            if let Some(r) = &frame.lifecycle.review {
                ui.separator();
                ui.heading(&r.title);
                ui.small(format!("Binds to revision {}", r.revision));
                egui::ScrollArea::vertical().id_salt("lifecycle-review").max_height(200.0).show(ui, |ui| {
                    for l in &r.lines {
                        ui.monospace(l);
                    }
                });
                ui.horizontal(|ui| {
                    if ui.add_enabled(!r.blocked, egui::Button::new("Confirm")).clicked() {
                        events.push(UiEvent::ConfirmLifecycle);
                    }
                    if ui.button("Close").clicked() {
                        events.push(UiEvent::DismissLifecycle);
                    }
                });
            }
            ui.separator();
            ui.collapsing("Baselines", |ui| {
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut f.baseline_name).on_hover_text("Name");
                    ui.checkbox(&mut f.issue, "with issued documents");
                    if ui.button("Create draft baseline").clicked() {
                        events.push(UiEvent::CreateBaseline { name: f.baseline_name.clone(), issue: f.issue });
                    }
                });
                egui::Grid::new("baselines").striped(true).show(ui, |ui| {
                    for b in st["baselines"].as_array().into_iter().flatten() {
                        let id = b["id"].as_str().unwrap_or("").to_owned();
                        ui.label(b["kind"].as_str().unwrap_or(""));
                        ui.label(b["name"].as_str().unwrap_or(""));
                        ui.small(&id);
                        if ui.small_button("Report since").clicked() {
                            f.since = id.clone();
                            events.push(UiEvent::ShowChangeReport { since: id.clone() });
                        }
                        if ui.small_button("Use for installation").clicked() {
                            f.install_baseline = id;
                        }
                        ui.end_row();
                    }
                });
            });
            ui.collapsing("Packages", |ui| {
                for p in st["packages"].as_array().into_iter().flatten() {
                    ui.horizontal(|ui| {
                        ui.label(p["status"].as_str().unwrap_or(""));
                        ui.strong(p["title"].as_str().unwrap_or(""));
                        let status = p["status"].as_str().unwrap_or("");
                        if (status == "cancelled" || status.starts_with("released"))
                            && ui.small_button("Review reopen").clicked()
                        {
                            events.push(UiEvent::ReviewReopenPackage {
                                package: p["id"].as_str().unwrap_or("").to_owned(),
                            });
                        }
                    });
                    for e in p["events"].as_array().into_iter().flatten() {
                        ui.small(e.as_str().unwrap_or(""));
                    }
                }
            });
            if let Some(report) = &frame.lifecycle.report {
                ui.collapsing("Change report", |ui| {
                    egui::ScrollArea::vertical().id_salt("change-report").max_height(220.0).show(ui, |ui| {
                        ui.monospace(report);
                    });
                });
            }
            ui.collapsing("Archive, restore and objects", |ui| {
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut f.archive_file)
                        .on_hover_text("Archive file, outside the project folder");
                    if ui.button("Archive").clicked() {
                        events.push(UiEvent::ArchiveProject { file: f.archive_file.clone() });
                    }
                });
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut f.restore_file).on_hover_text("Archive file");
                    ui.text_edit_singleline(&mut f.restore_folder).on_hover_text("New folder");
                    if ui.button("Restore").clicked() {
                        events.push(UiEvent::RestoreArchive {
                            file: f.restore_file.clone(),
                            folder: f.restore_folder.clone(),
                        });
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("Verify objects").clicked() {
                        events.push(UiEvent::VerifyObjects { repair: false });
                    }
                    if ui.button("Quarantine damaged objects").clicked() {
                        events.push(UiEvent::VerifyObjects { repair: true });
                    }
                });
            });
        });
        self.show_states = open;
        for e in events {
            self.send(e);
        }
    }

    /// The documentation set (M14): its documents and their state, generation (previewed and
    /// confirmed like any generated change), page preview (a document page is an ordinary
    /// page: show it), languages and translations, working export and issued documents.
    fn docs_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        let mut open = self.show_docs;
        let mut events = Vec::new();
        let d = &frame.documentation;
        let f = &mut self.docs;
        if !f.loaded {
            f.primary = d.primary.clone();
            f.secondary = d.secondary.clone();
            f.print = d.print.clone();
            f.loaded = true;
        }
        egui::Window::new("Documentation").open(&mut open).default_size([680.0, 560.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("Kinds");
                ui.text_edit_singleline(&mut f.kinds)
                    .on_hover_text("Empty for all, or comma-separated: cover, contents, bom, terminals, cables, plc-io, legend, change-report, consistency");
                ui.label("Strip");
                ui.text_edit_singleline(&mut f.strip).on_hover_text("Only this terminal strip's diagram");
                if ui.button("Generate / regenerate…").clicked() {
                    events.push(UiEvent::GenerateDocumentation { kinds: f.kinds.clone(), strip: f.strip.clone() });
                }
                if ui.button("Check").clicked() {
                    events.push(UiEvent::RefreshDocumentation);
                }
            });
            ui.small("Generation is previewed first and applied as one undo step; nothing else on any page changes.");
            match &d.status {
                Some(s) => {
                    ui.colored_label(
                        if s.consistent { ui.visuals().text_color() } else { WARNING },
                        if s.consistent { "Every document current, no blocking finding" } else { "Documents to regenerate or findings to resolve" },
                    );
                    egui::ScrollArea::vertical().id_salt("doc-sheets").max_height(160.0).show(ui, |ui| {
                        for (key, page, state) in &s.sheets {
                            ui.horizontal(|ui| {
                                let text = format!("{:<8} {:<9} {key}", page, state);
                                let label = if state == "current" { egui::RichText::new(text) } else { egui::RichText::new(text).color(WARNING) };
                                if !page.is_empty() && ui.link(label).clicked() {
                                    if let Some(row) = d.pages.iter().find(|r| r.page == *page) {
                                        events.push(UiEvent::ShowPage { id: row.id });
                                    }
                                } else if page.is_empty() {
                                    ui.monospace(format!("{:<8} {state:<9} {key}", "-"));
                                }
                            });
                        }
                        for (severity, rule, message) in &s.findings {
                            ui.colored_label(WARNING, format!("{severity}: {rule}: {message}"));
                        }
                        for n in &s.notes {
                            ui.small(n);
                        }
                    });
                }
                None => {
                    ui.label("Press Check to see which documents are current, stale, missing or orphaned.");
                }
            }
            ui.separator();
            ui.collapsing(format!("Pages ({})", d.pages.len()), |ui| {
                for r in &d.pages {
                    ui.horizontal(|ui| {
                        if ui.link(format!("{}  {}", r.page, r.document)).clicked() {
                            events.push(UiEvent::ShowPage { id: r.id });
                        }
                        if r.refined > 0 {
                            ui.small(format!("{} refined", r.refined));
                        }
                    });
                }
                ui.horizontal(|ui| {
                    ui.label("Page");
                    ui.text_edit_singleline(&mut f.page);
                    ui.label("Row");
                    ui.text_edit_singleline(&mut f.row);
                    ui.label("Column");
                    ui.text_edit_singleline(&mut f.column);
                });
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut f.cell).on_hover_text("A person's text for that cell; empty restores the generated one");
                    if ui.button("Refine cell").clicked() {
                        let mut args = serde_json::json!({ "page": f.page, "row": f.row, "column": f.column });
                        if !f.cell.is_empty() {
                            args["text"] = serde_json::json!(f.cell);
                        }
                        events.push(UiEvent::Documentation { op: "set_document_cell".into(), args });
                    }
                    if ui.button("Delete page").clicked() {
                        events.push(UiEvent::Documentation { op: "remove_document_page".into(), args: serde_json::json!({ "page": f.page }) });
                    }
                });
            });
            ui.collapsing("Languages and translations", |ui| {
                ui.horizontal(|ui| {
                    ui.label("Primary");
                    ui.add(egui::TextEdit::singleline(&mut f.primary).desired_width(40.0));
                    ui.label("Second");
                    ui.add(egui::TextEdit::singleline(&mut f.secondary).desired_width(40.0));
                    egui::ComboBox::from_id_salt("doc-print").selected_text(f.print.clone()).show_ui(ui, |ui| {
                        for v in ["primary", "secondary", "both"] {
                            ui.selectable_value(&mut f.print, v.to_owned(), v);
                        }
                    });
                    if ui.button("Set").clicked() {
                        events.push(UiEvent::Documentation {
                            op: "set_documentation_language".into(),
                            args: serde_json::json!({ "primary": f.primary, "secondary": f.secondary, "print": f.print }),
                        });
                    }
                    let mut data = d.device_data;
                    if ui.checkbox(&mut data, "Device data on drawings").changed() {
                        events.push(UiEvent::Documentation {
                            op: "set_documentation_language".into(),
                            args: serde_json::json!({ "device_data": if data { "on" } else { "off" } }),
                        });
                    }
                });
                ui.small("Identifiers, PLC addresses, order numbers and technical values are never translated.");
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut f.key).on_hover_text("device:-K1, channel:I1.0, cable:-W1");
                    ui.text_edit_singleline(&mut f.text).on_hover_text("Second-language text; empty clears it");
                    if ui.button("Translate").clicked() {
                        let mut args = serde_json::json!({ "key": f.key });
                        if !f.text.is_empty() {
                            args["text"] = serde_json::json!(f.text);
                        }
                        events.push(UiEvent::Documentation { op: "set_translation".into(), args });
                    }
                });
                if !d.missing_translations.is_empty() {
                    ui.label(format!("{} texts without a translation (printed in the primary language):", d.missing_translations.len()));
                    egui::ScrollArea::vertical().id_salt("doc-missing").max_height(100.0).show(ui, |ui| {
                        for (key, what) in &d.missing_translations {
                            if ui.link(what).on_hover_text(key).clicked() {
                                f.key = key.clone();
                            }
                        }
                    });
                }
            });
            ui.collapsing("Export and issued documents", |ui| {
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut f.export_dir).on_hover_text("Folder for the working documents");
                    if ui.add_enabled(!f.export_dir.trim().is_empty(), egui::Button::new("Export working documents")).clicked() {
                        events.push(UiEvent::ExportDocumentation { dir: f.export_dir.clone().into() });
                    }
                });
                ui.small("A working export is a draft: issued documents come only from a release.");
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut f.baseline).on_hover_text("Released baseline name or id");
                    if ui.button("List issued").clicked() {
                        events.push(UiEvent::IssuedDocuments { baseline: f.baseline.clone(), dir: None });
                    }
                    ui.text_edit_singleline(&mut f.issued_dir).on_hover_text("Folder to write them to");
                    if ui.add_enabled(!f.issued_dir.trim().is_empty(), egui::Button::new("Retrieve as issued")).clicked() {
                        events.push(UiEvent::IssuedDocuments { baseline: f.baseline.clone(), dir: Some(f.issued_dir.clone().into()) });
                    }
                });
                if let Some((label, files)) = &d.issued {
                    ui.label(label);
                    for (name, sha, size) in files {
                        ui.monospace(format!("{}  {size:>9}  {name}", &sha[..sha.len().min(16)]));
                    }
                }
            });
        });
        self.show_docs = open;
        for e in events {
            self.send(e);
        }
    }

    /// Outside changes found at opening (D43): restore the committed files or accept them.
    fn reconcile(&mut self, ui: &mut egui::Ui, r: &ecad_editor::session::ReconcileInfo) {
        ui.colored_label(ERROR, format!("Changed outside Electric Studio: {}", r.summary));
        if let Some(i) = &r.impact {
            ui.label(format!("Compared with the last commit: {i}"));
        }
        if let Some(e) = &r.unloadable {
            ui.label(format!("The files on disk don't load: {e}. Showing the last commit."));
        }
        ui.horizontal(|ui| {
            if ui
                .button("Restore the committed files")
                .on_hover_text("What is there now is moved to .ecad/quarantine, never deleted")
                .clicked()
            {
                self.send(UiEvent::RestoreCommitted);
            }
            if r.incomplete {
                ui.checkbox(&mut self.acknowledge_incomplete, "The comparison is incomplete; accept anyway");
            }
            if r.unloadable.is_none()
                && ui
                    .button("Accept the changes")
                    .on_hover_text("A new revision, recorded as external and unknown; open approvals are revoked")
                    .clicked()
            {
                self.send(UiEvent::AcceptOutsideChanges { acknowledge_incomplete: self.acknowledge_incomplete });
            }
        });
    }

    fn prompt(&mut self, ctx: &egui::Context, question: &str) {
        let mut answer = None;
        egui::Modal::new(egui::Id::unique("unsaved-changes")).show(ctx, |ui| {
            ui.set_max_width(360.0);
            ui.heading("Unsaved changes");
            ui.label(question);
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    answer = Some(Choice::Save);
                }
                if ui.button("Don't save").clicked() {
                    answer = Some(Choice::Discard);
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    answer = Some(Choice::Cancel);
                }
            });
        });
        if let Some(choice) = answer {
            self.send(UiEvent::Confirm { choice });
        }
    }

    fn canvas(&mut self, ui: &mut egui::Ui) -> Rect {
        let (response, _painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = response.rect;
        if rect.size() != self.size {
            self.size = rect.size();
            self.send(UiEvent::Resize { width: f64::from(rect.width()), height: f64::from(rect.height()) });
        }
        let mut events = Vec::new();
        // Only when nothing (a menu, a dropdown, the parts window) is on top of the canvas.
        let over_canvas = response.contains_pointer();
        ui.input(|i| {
            let Some(pos) = i.pointer.latest_pos() else { return };
            let inside = over_canvas;
            let (x, y) = (f64::from(pos.x - rect.min.x), f64::from(pos.y - rect.min.y));
            if i.pointer.delta() != Vec2::ZERO || i.pointer.any_pressed() {
                events.push(UiEvent::PointerMove { x, y });
            }
            for (button, egui_button) in
                [(Button::Primary, egui::PointerButton::Primary), (Button::Middle, egui::PointerButton::Middle)]
            {
                if inside && i.pointer.button_pressed(egui_button) {
                    events.push(UiEvent::PointerDown { x, y, button });
                }
                if i.pointer.button_released(egui_button) {
                    events.push(UiEvent::PointerUp { x, y, button });
                }
            }
            let scroll = i.smooth_scroll_delta.y;
            if inside && scroll != 0.0 {
                events.push(UiEvent::Wheel { x, y, delta: f64::from(scroll) / 50.0 });
            }
        });
        for ev in events {
            self.send(ev);
        }
        if self.session.editor().machine_workspace()
            && matches!(self.session.editor().tool(), ecad_editor::Tool::Select)
        {
            if response.secondary_clicked()
                && let Some(pos) = response.interact_pointer_pos()
            {
                self.send(UiEvent::SelectMachineContext {
                    x: f64::from(pos.x - rect.min.x),
                    y: f64::from(pos.y - rect.min.y),
                });
            }
            response.context_menu(|ui| self.machine_block_context_menu(ui));
        } else if !self.session.editor().on_layout_page()
            && matches!(self.session.editor().tool(), ecad_editor::Tool::Select)
        {
            if response.secondary_clicked()
                && let Some(pos) = response.interact_pointer_pos()
            {
                self.send(UiEvent::SelectSchematicContext {
                    x: f64::from(pos.x - rect.min.x),
                    y: f64::from(pos.y - rect.min.y),
                });
            }
            response.context_menu(|ui| self.schematic_context_menu(ui));
        }
        rect
    }

    fn schematic_context_menu(&mut self, ui: &mut egui::Ui) {
        let frame = self.panels_frame();
        let mut action = None;
        match frame.selection {
            Some(SelectionInfo::Device { tag, device_id, .. }) => {
                ui.strong(tag);
                if self.session.editor().project().is_motor_device(device_id) && ui.button("Motor ratings…").clicked()
                {
                    self.open_motor_ratings(device_id);
                    ui.close();
                }
                if ui.button("Edit properties").clicked() {
                    self.focus_selection_properties = true;
                    ui.ctx().request_repaint();
                    ui.close();
                }
                if ui.button("Rotate").clicked() {
                    action = Some(UiEvent::Key { key: KeyName::Rotate });
                }
                if ui.button("Mirror").clicked() {
                    action = Some(UiEvent::Key { key: KeyName::Mirror });
                }
                if ui.button("Delete symbol").clicked() {
                    action = Some(UiEvent::Key { key: KeyName::Delete });
                }
            }
            Some(SelectionInfo::Wire { number, bent, .. }) => {
                ui.strong(number.map_or_else(|| "Wire".into(), |n| format!("Wire {n}")));
                if ui.button("Edit properties").clicked() {
                    self.focus_selection_properties = true;
                    ui.ctx().request_repaint();
                    ui.close();
                }
                if ui.add_enabled(bent, egui::Button::new("Reset wire bend")).clicked() {
                    action = Some(UiEvent::StraightenWire);
                }
                if ui.button("Delete wire").clicked() {
                    action = Some(UiEvent::Key { key: KeyName::Delete });
                }
            }
            Some(SelectionInfo::Box { .. }) => {
                if ui.button("Delete location box").clicked() {
                    action = Some(UiEvent::Key { key: KeyName::Delete });
                }
            }
            None | Some(SelectionInfo::PanelItem { .. }) => {
                if ui.button("Fit page").clicked() {
                    action = Some(UiEvent::Fit);
                }
            }
        }
        if let Some(action) = action {
            self.send(action);
            ui.close();
        }
    }
}

fn color([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

fn paint(painter: &egui::Painter, rect: Rect, view: &Viewport, base: &[Primitive], overlays: &[Overlay]) {
    let at = |p: ecad_editor::view::Point| {
        let (x, y) = view.to_screen(p);
        Pos2::new(rect.min.x + x as f32, rect.min.y + y as f32)
    };
    for prim in base {
        match &prim.shape {
            Shape::Polyline(pts) => {
                painter.add(egui::Shape::line(pts.iter().map(|p| at(*p)).collect(), Stroke::new(1.2, color(prim.rgb))));
            }
            Shape::Triangles(pts) => {
                let mut mesh = egui::Mesh::default();
                for tri in pts.as_chunks::<3>().0 {
                    let i = mesh.vertices.len() as u32;
                    for p in tri {
                        mesh.colored_vertex(at(*p), color(prim.rgb));
                    }
                    mesh.add_triangle(i, i + 1, i + 2);
                }
                painter.add(mesh);
            }
        }
    }
    for o in overlays {
        match o {
            Overlay::Marker { at: p, kind } => match kind {
                Marker::Open => {
                    painter.circle_stroke(at(*p), 3.5, Stroke::new(1.0, QUIET));
                }
                Marker::Target => {
                    painter.circle_filled(at(*p), 5.0, TARGET);
                }
                Marker::Start => {
                    painter.circle_filled(at(*p), 5.0, START);
                }
            },
            Overlay::Outline { min, max, selected } => {
                let r = Rect::from_two_pos(at(*min), at(*max)).expand(4.0);
                let stroke = if *selected { Stroke::new(1.5, ACCENT) } else { Stroke::new(1.0, QUIET) };
                painter.rect_stroke(r, 3.0, stroke, egui::StrokeKind::Outside);
            }
            Overlay::Wire { points, selected } => {
                let stroke = if *selected { Stroke::new(3.0, ACCENT) } else { Stroke::new(3.0, QUIET) };
                painter.add(egui::Shape::line(points.iter().map(|p| at(*p)).collect(), stroke));
            }
            Overlay::Potential { points } => {
                painter.add(egui::Shape::line(points.iter().map(|p| at(*p)).collect(), Stroke::new(2.5, TARGET)));
            }
            Overlay::RubberBand { points } => {
                painter.add(egui::Shape::line(points.iter().map(|p| at(*p)).collect(), Stroke::new(1.5, TARGET)));
            }
            Overlay::Ghost { lines } => {
                for (a, b) in lines {
                    painter.line_segment([at(*a), at(*b)], Stroke::new(1.0, QUIET));
                }
            }
            // Painted over the images by `cad::paint_overlays`.
            Overlay::CadShape { .. }
            | Overlay::Grip { .. }
            | Overlay::Snap { .. }
            | Overlay::Window { .. }
            | Overlay::Stale { .. } => {}
        }
    }
}

impl App {
    /// Textures for the page's images, decoded once per image object.
    fn textures(&mut self, ctx: &egui::Context) -> std::collections::BTreeMap<String, egui::TextureId> {
        let visible: std::collections::BTreeSet<_> = self.images.iter().map(|i| i.object.as_str()).collect();
        self.textures.retain(|object, _| visible.contains(object.as_str()));
        let mut out = std::collections::BTreeMap::new();
        let max_side = ctx.input(|i| i.max_texture_side).max(1);
        for image in &self.images {
            if !self.textures.contains_key(&image.object)
                && let Some((w, h, rgba)) = self.session.image_rgba(&image.object, image.pixels)
            {
                let pixels = preview_image(w as usize, h as usize, &rgba, max_side);
                let handle = ctx.load_texture(&image.object, pixels, egui::TextureOptions::NEAREST);
                self.textures.insert(image.object.clone(), handle);
            }
            if let Some(t) = self.textures.get(&image.object) {
                out.insert(image.object.clone(), t.id());
            }
        }
        out
    }
}

/// Preserve the original image object and export fidelity; only the GPU preview is resized
/// when the renderer cannot upload an image at its native dimensions.
fn preview_image(w: usize, h: usize, rgba: &[u8], max_side: usize) -> egui::ColorImage {
    let side = w.max(h);
    if side <= max_side {
        return egui::ColorImage::from_rgba_unmultiplied([w, h], rgba);
    }
    let dw = (w * max_side / side).max(1);
    let dh = (h * max_side / side).max(1);
    let mut preview = Vec::with_capacity(dw * dh * 4);
    for y in 0..dh {
        for x in 0..dw {
            let at = ((y * h / dh) * w + x * w / dw) * 4;
            preview.extend_from_slice(&rgba[at..at + 4]);
        }
    }
    egui::ColorImage::from_rgba_unmultiplied([dw, dh], &preview)
}

#[cfg(test)]
mod cad_preview_tests {
    use super::*;
    #[test]
    fn raster_preview_respects_renderer_limit_and_keeps_aspect_ratio() {
        let rgba = [255; 4 * 4 * 2];
        assert_eq!(preview_image(4, 2, &rgba, 8).size, [4, 2]);
        assert_eq!(preview_image(4, 2, &rgba, 2).size, [2, 1]);
        assert_eq!(preview_image(4, 2, &rgba, 1).size, [1, 1]);
    }
}

/// The page's raster images inside their frames (C1: the canvas shows the pixels).
fn paint_images(
    painter: &egui::Painter,
    rect: Rect,
    view: &Viewport,
    images: &[ecad_view::CanvasImage],
    textures: &std::collections::BTreeMap<String, egui::TextureId>,
) {
    let at = |p: ecad_editor::view::Point| {
        let (x, y) = view.to_screen(p);
        Pos2::new(rect.min.x + x as f32, rect.min.y + y as f32)
    };
    for image in images {
        let Some(texture) = textures.get(&image.object) else { continue };
        let mut mesh = egui::Mesh::with_texture(*texture);
        // Lower left, lower right, upper right, upper left; texture rows run from the top.
        let uv = [Pos2::new(0.0, 1.0), Pos2::new(1.0, 1.0), Pos2::new(1.0, 0.0), Pos2::new(0.0, 0.0)];
        for (corner, uv) in image.corners.iter().zip(uv) {
            mesh.vertices.push(egui::epaint::Vertex { pos: at(*corner), uv, color: Color32::WHITE });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(mesh);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Closing the window with unsaved changes asks first; the session decides.
        if ctx.input(|i| i.viewport().close_requested()) && !self.session.can_close() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.send(UiEvent::CloseRequested);
        }
        let now = self.panels_frame();
        if now.prompt.is_none() {
            self.keys(&ctx);
            if !ctx.egui_wants_keyboard_input() {
                let (up, down) = ctx.input(|i| (i.key_pressed(egui::Key::PageUp), i.key_pressed(egui::Key::PageDown)));
                let at = now.pages.iter().position(|p| p.id == now.page).unwrap_or(0);
                let target = if up {
                    at.checked_sub(1)
                } else if down {
                    Some(at + 1)
                } else {
                    None
                };
                if let Some(p) = target.and_then(|i| now.pages.get(i)) {
                    self.send(UiEvent::ShowPage { id: p.id });
                }
            }
        }
        // The first frame computed only feeds the toolbars; the canvas uses a fresh one after
        // this frame's pointer events.
        let before = self.panels_frame();
        egui::Panel::top("tools").show(ui, |ui| {
            self.toolbar(ui, &before);
            if before.workspace.is_none() {
                ui.separator();
                self.cad_toolbar(ui, &before);
            }
        });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(if before.status.is_empty() { "Ready".to_owned() } else { before.status.clone() });
                cad::status(ui, &before);
                if let Some(t) = &before.task {
                    let f = if t.total > 0 { t.done as f32 / t.total as f32 } else { 0.0 };
                    ui.add(egui::ProgressBar::new(f).desired_width(160.0).text(format!("{}: {}", t.title, t.what)));
                    if ui.button("Cancel").clicked() {
                        self.send(UiEvent::CancelTask);
                    }
                    ctx.request_repaint();
                }
            });
        });
        if let Some(r) = &before.reconcile {
            let r = r.clone();
            egui::Panel::top("reconcile").show(ui, |ui| self.reconcile(ui, &r));
        }
        if self.show_checks {
            egui::Panel::bottom("checks").resizable(true).default_size(150.0).show(ui, |ui| self.checks(ui, &before));
        }
        egui::Panel::left("pages").default_size(190.0).show(ui, |ui| {
            if before.layout.as_ref().is_some_and(|layout| layout.machine_canvas.is_some()) {
                egui::ScrollArea::vertical().id_salt("machine-tools").show(ui, |ui| {
                    self.workspace_header(ui, &before);
                    self.library(ui, &before);
                });
            } else {
                self.pages(ui, &before);
                ui.separator();
                self.library(ui, &before);
            }
        });
        // The assistant follows the open project every frame, shown or not (AI1).
        let dir = self.session.dir().to_owned();
        self.assistant.tick(&ctx, &dir);
        if self.assistant.open {
            egui::Panel::right("assistant")
                .resizable(true)
                .default_size(360.0)
                .show(ui, |ui| self.assistant_panel(ui, &before));
        }
        egui::Panel::right("inspector").default_size(200.0).show(ui, |ui| self.inspector(ui, &before));
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            let rect = self.canvas(ui);
            let mut frame = self.session.frame(self.revision, BG);
            if let Some(base) = frame.base.take() {
                self.base = base;
                self.revision = Some(frame.revision);
            }
            if let Some(images) = frame.images.take() {
                self.images = images;
            }
            let textures = self.textures(&ctx);
            // Background, images under the drawing (as in the SVG), the drawing, the overlays.
            ui.painter().rect_filled(rect, 0.0, color(BG));
            paint_images(ui.painter(), rect, &frame.view, &self.images, &textures);
            paint(ui.painter(), rect, &frame.view, &self.base, &frame.overlays);
            cad::paint_overlays(ui.painter(), rect, &frame.view, &frame.overlays);
            if self.show_parts {
                self.parts_window(&ctx, &frame);
            }
            if self.show_project {
                self.project_window(&ctx, &frame);
            }
            if self.show_cables {
                self.cables_window(&ctx, &frame);
            }
            self.terminal_diagram_window(&ctx, &frame);
            self.machine_block_editor(&ctx);
            self.context_wire_window(&ctx);
            self.motor_rating_editor(&ctx);
            if self.black_box.open {
                self.black_box_window(&ctx);
            }
            if let Some(question) = &frame.prompt {
                self.prompt(&ctx, question);
            }
            if let Some(r) = &frame.renumbering {
                self.renumbering(&ctx, r);
            }
            if let Some(c) = &frame.structure_change {
                self.structure_change(&ctx, c);
            }
            if let Some(c) = &frame.product_change {
                self.product_change(&ctx, c);
            }
            if self.show_library {
                self.library_window(&ctx, &frame);
            }
            if self.show_structure {
                self.structure_window(&ctx, &frame);
            }
            if self.show_equipment {
                self.equipment_window(&ctx, &frame);
            }
            if self.show_requirements {
                self.requirements_window(&ctx, &frame);
            }
            if self.show_modules {
                self.modules_window(&ctx, &frame);
            }
            if let Some(w) = &frame.workspace {
                // The editor draws with the CAD tools: their window stays open with it.
                self.show_cad = true;
                self.workspace_window(&ctx, &frame, w);
            } else {
                self.geometry_fields.reset_workspace();
                if self.show_symbols {
                    self.symbols_window(&ctx, &frame);
                }
            }
            if self.show_cad {
                self.cad_window(&ctx, &frame);
            }
            if self.show_proposals {
                self.proposals_window(&ctx, &frame);
            }
            // The first engineering change with no package open shows the one step (D40).
            if frame.lifecycle.needs_package.as_deref().is_some_and(|m| frame.status == m) {
                self.show_states = true;
            }
            if self.show_states {
                self.states_window(&ctx, &frame);
            }
            if self.show_docs {
                self.docs_window(&ctx, &frame);
            }
            if frame.close && !self.close_sent {
                self.close_sent = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            if frame.title != self.title {
                self.title = frame.title.clone();
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!("{} - Electric Studio", frame.title)));
            }
        });
    }
}

fn main() -> eframe::Result {
    // A copy of this program started to read an outside drawing does that and nothing else.
    if let Some(code) = ecad_view::worker::serve_if_asked() {
        std::process::exit(code);
    }
    if let Some(code) = ecad_editor::table_worker::serve_if_asked() {
        std::process::exit(code);
    }
    ecad_view::worker::use_own_worker();
    ecad_editor::table_worker::use_own_worker();
    let dir = std::env::args().nth(1).map(PathBuf::from).unwrap_or_else(default_dir);
    let session = match Session::open(&dir) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("electric-studio: {}: {e}", dir.display());
            std::process::exit(1);
        }
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1200.0, 800.0]).with_title("Electric Studio"),
        ..Default::default()
    };
    eframe::run_native(
        "Electric Studio",
        options,
        Box::new(|_cc| {
            Ok(Box::new(App {
                session,
                base: Vec::new(),
                images: Vec::new(),
                textures: Default::default(),
                modifiers: (false, false),
                revision: None,
                size: Vec2::ZERO,
                fields: Fields::default(),
                page_fields: PageFields::default(),
                focus_selection_properties: false,
                underlay_fields: (None, 0.0, 0.0, 1.0),
                underlay_units: None,
                show_parts: false,
                show_checks: false,
                symbol_filter: String::new(),
                plate: Default::default(),
                show_cables: false,
                cable_edits: Default::default(),
                new_cable: CableEdit::default(),
                black_box: BoxFields::default(),
                show_project: false,
                project_fields: ProjectFields::default(),
                part_edits: Default::default(),
                new_part: Default::default(),
                title: String::new(),
                close_sent: false,
                show_proposals: false,
                confirm_safety: false,
                confirm_global: false,
                acknowledge_incomplete: false,
                show_structure: false,
                structure_fields: StructureFields::default(),
                show_requirements: false,
                show_equipment: false,
                equipment_fields: Default::default(),
                machine_fields: Default::default(),
                machine_block_edit: None,
                motor_rating_edit: None,
                wiring_fields: Default::default(),
                context_wire: None,
                terminal_diagram: Default::default(),
                requirement_fields: Default::default(),
                show_modules: false,
                module_fields: Default::default(),
                show_cad: false,
                cad_fields: Default::default(),
                show_symbols: false,
                assistant: Default::default(),
                geometry_fields: Default::default(),
                show_library: false,
                library_fields: LibraryFields::default(),
                show_states: false,
                states: StatesFields::default(),
                show_docs: false,
                docs: DocsFields::default(),
            }))
        }),
    )
}

/// A drop-down of sections or locations (and none); the designation picked, if one was.
fn structure_choice(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    current: &str,
    rows: &[ecad_editor::session::StructureRow],
) -> Option<String> {
    let mut chosen = None;
    ui.horizontal(|ui| {
        if !label.is_empty() {
            ui.label(label);
        }
        egui::ComboBox::from_id_salt(id).selected_text(if current.is_empty() { "(none)" } else { current }).show_ui(
            ui,
            |ui| {
                if ui.selectable_label(current.is_empty(), "(none)").clicked() && !current.is_empty() {
                    chosen = Some(String::new());
                }
                for r in rows {
                    let text = format!("{}{}", "  ".repeat(r.depth), r.designation);
                    if ui.selectable_label(r.designation == current, text).clicked() && r.designation != current {
                        chosen = Some(r.designation.clone());
                    }
                }
            },
        );
    });
    chosen
}

/// `=CONV` for `=CONV.DRV`, empty at the top.
fn parent_of(designation: &str) -> String {
    match designation.rfind('.') {
        Some(i) => designation[..i].to_owned(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::ContactOwnerField;

    #[test]
    fn contact_owner_refreshes_after_a_move_and_submits_only_an_edit() {
        let mut field = ContactOwnerField::default();
        field.sync("=A-K1");
        assert_eq!(field.text, "=A-K1");
        assert_eq!(field.finish_edit(true), None);

        field.text = "=OLD-K2".into();
        field.sync("=B-K1");
        assert_eq!(field.text, "=B-K1");
        assert_eq!(field.finish_edit(true), None);

        field.text = "=B-K2".into();
        field.sync("=B-K1");
        assert_eq!(field.finish_edit(false), None);
        assert_eq!(field.finish_edit(true).as_deref(), Some("=B-K2"));
        assert_eq!(field.finish_edit(true), None);
    }
}
