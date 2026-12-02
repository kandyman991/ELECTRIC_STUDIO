//! The symbol and component geometry editors (C2): opening them, their properties, connection
//! points, origin, DXF/SVG import with its report, the impact preview and confirmation, save and
//! cancel. Drawing itself uses the CAD window's tools on the editor's scratch pages. Every
//! decision is the session's: this only sends `UiEvent`s and paints what the frame says.

use super::{App, Frame, QUIET, UiEvent, WARNING, egui};
use ecad_editor::session::WorkspaceInfo;
use ecad_editor::workspace::Target;
use ecad_model::Direction;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Fields {
    new_id: String,
    duplicate: Option<String>,
    search: String,
    point: String,
    point_x: String,
    point_y: String,
    leaves: usize,
    origin_x: String,
    origin_y: String,
    file: Option<std::path::PathBuf>,
    scale: String,
    /// `source=Editor layer; …`
    layers: String,
    /// `old=new; …`
    remap: String,
    confirmed: bool,
    confirmation_digest: Option<String>,
    depth: Option<String>,
    fields: bool,
}

impl Fields {
    pub(super) fn reset_workspace(&mut self) {
        self.depth = None;
        self.confirmed = false;
        self.confirmation_digest = None;
    }
}

const DIRECTIONS: [(Direction, &str); 4] =
    [(Direction::Up, "up"), (Direction::Down, "down"), (Direction::Left, "left"), (Direction::Right, "right")];

fn pairs(text: &str) -> BTreeMap<String, String> {
    text.split(';')
        .filter_map(|p| p.split_once('='))
        .map(|(a, b)| (a.trim().to_owned(), b.trim().to_owned()))
        .filter(|(a, b)| !a.is_empty() && !b.is_empty())
        .collect()
}

fn number(text: &str) -> Option<f64> {
    text.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite())
}

fn list(ui: &mut egui::Ui, title: &str, items: &[String], color: egui::Color32) {
    if items.is_empty() {
        return;
    }
    ui.label(egui::RichText::new(title).strong());
    for i in items {
        ui.label(egui::RichText::new(format!("• {i}")).color(color));
    }
}

fn report(ui: &mut egui::Ui, r: &ecad_view::import::Report) {
    ui.label(r.summary());
    ui.label(egui::RichText::new(format!("SHA-256 {}", r.sha256)).color(QUIET).small());
    if let Some((a, b)) = r.bounds {
        ui.label(format!("Bounds ({:.3}; {:.3}) – ({:.3}; {:.3}) mm", a.x, a.y, b.x, b.y));
    }
    if !r.units_known {
        ui.label(
            egui::RichText::new("Units unknown: give a scale factor (on the units as read) before placing it")
                .color(WARNING),
        );
    }
    let kv = |m: &BTreeMap<String, usize>| m.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>();
    list(ui, "Layers", &kv(&r.layers), QUIET);
    list(ui, "Converted", &kv(&r.supported), QUIET);
    list(ui, "Left out (never approximated)", &kv(&r.unsupported), WARNING);
    list(ui, "Lossy", &r.lossy, WARNING);
    list(ui, "Disabled", &r.disabled, WARNING);
    list(ui, "Warnings", &r.warnings, WARNING);
}

impl App {
    /// The launcher: symbols to edit or duplicate, a new symbol, products' geometry.
    pub(super) fn symbols_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        let mut events = Vec::new();
        let mut open = self.show_symbols;
        let f = &mut self.geometry_fields;
        egui::Window::new("Symbols and geometry").open(&mut open).default_width(420.0).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label("New symbol id:");
                ui.text_edit_singleline(&mut f.new_id);
                if let Some(src) = f.duplicate.clone() {
                    if ui.button(format!("Duplicate {src}")).clicked() {
                        events.push(UiEvent::OpenSymbolEditor {
                            symbol: src,
                            mode: "duplicate".into(),
                            id: f.new_id.trim().into(),
                        });
                    }
                } else if ui.button("New").clicked() {
                    events.push(UiEvent::OpenSymbolEditor {
                        symbol: String::new(),
                        mode: "new".into(),
                        id: f.new_id.trim().into(),
                    });
                }
            });
            ui.horizontal(|ui| {
                ui.label("Search:");
                ui.text_edit_singleline(&mut f.search);
            });
            ui.separator();
            egui::ScrollArea::vertical().id_salt("symbols").max_height(300.0).show(ui, |ui| {
                let q = f.search.to_lowercase();
                for s in frame.palette.iter().filter(|s| {
                    q.is_empty() || s.id.to_lowercase().contains(&q) || s.description.to_lowercase().contains(&q)
                }) {
                    ui.horizontal(|ui| {
                        if ui.small_button("Edit").clicked() {
                            events.push(UiEvent::OpenSymbolEditor {
                                symbol: s.id.clone(),
                                mode: "edit".into(),
                                id: String::new(),
                            });
                        }
                        let dup = f.duplicate.as_deref() == Some(s.id.as_str());
                        if ui.selectable_label(dup, "Copy").on_hover_text("Duplicate under the new id above").clicked()
                        {
                            f.duplicate = if dup { None } else { Some(s.id.clone()) };
                        }
                        ui.label(format!("{} — {}", s.id, s.description));
                    });
                }
            });
            ui.separator();
            ui.label(egui::RichText::new("Component geometry").strong());
            egui::ScrollArea::vertical().id_salt("products").max_height(220.0).show(ui, |ui| {
                for p in &frame.parts {
                    ui.horizontal(|ui| {
                        if ui.small_button("Geometry…").clicked() {
                            events.push(UiEvent::OpenComponentEditor { product: p.id.0.to_string() });
                        }
                        let has = p.geometry_asset().is_some();
                        ui.label(format!("{}{}", p.label(), if has { "" } else { "  (none)" }));
                    });
                }
            });
        });
        self.show_symbols = open;
        for e in events {
            self.send(e);
        }
    }

    /// The open editor's panel.
    pub(super) fn workspace_window(&mut self, ctx: &egui::Context, frame: &Frame, w: &WorkspaceInfo) {
        let mut events = Vec::new();
        let f = &mut self.geometry_fields;
        egui::Window::new("Symbol and geometry editor").default_width(440.0).show(ctx, |ui| {
            egui::ScrollArea::vertical().max_height(760.0).show(ui, |ui| {
                ui.heading(&w.title);
                ui.label(egui::RichText::new("Draw with the CAD window's tools on this editor's pages and layers.").color(QUIET));
                ui.horizontal_wrapped(|ui| {
                    for p in &frame.pages {
                        if ui.selectable_label(frame.page == p.id, &p.name).clicked() {
                            events.push(UiEvent::ShowPage { id: p.id });
                        }
                    }
                });
                ui.separator();
                if let Some(meta) = &w.symbol {
                    let mut m = meta.clone();
                    let mut changed = false;
                    ui.horizontal(|ui| {
                        ui.label("Description");
                        changed |= ui.text_edit_singleline(&mut m.description).changed();
                    });
                    ui.horizontal(|ui| {
                        ui.label("Tag prefix");
                        changed |= ui.text_edit_singleline(&mut m.tag_prefix).changed();
                        ui.label("Category");
                        changed |= ui.text_edit_singleline(&mut m.category).changed();
                    });
                    ui.horizontal(|ui| {
                        changed |= ui.checkbox(&mut m.hide_tag, "Hide tag").changed();
                        changed |= ui.checkbox(&mut m.hide_point_labels, "Hide point names").changed();
                        changed |= ui.checkbox(&mut m.bridged, "Points bridged").changed();
                    });
                    ui.horizontal(|ui| {
                        use ecad_model::Role;
                        ui.label("Role");
                        egui::ComboBox::from_id_salt("role").selected_text(format!("{:?}", m.role)).show_ui(ui, |ui| {
                            for r in [Role::Single, Role::Main, Role::Potential, Role::Interruption, Role::Terminal] {
                                let label = format!("{r:?}");
                                changed |= ui.selectable_value(&mut m.role, r, label).changed();
                            }
                        });
                        ui.label(egui::RichText::new("chosen by a person, never inferred from graphics").color(QUIET));
                    });
                    if changed {
                        events.push(UiEvent::WorkspaceMeta { record: json!(m) });
                    }
                    ui.separator();
                    ui.label(egui::RichText::new("Connection point").strong());
                    ui.horizontal(|ui| {
                        ui.label("Name");
                        ui.add(egui::TextEdit::singleline(&mut f.point).desired_width(50.0));
                        ui.label("x;y");
                        ui.add(egui::TextEdit::singleline(&mut f.point_x).desired_width(50.0));
                        ui.add(egui::TextEdit::singleline(&mut f.point_y).desired_width(50.0));
                        egui::ComboBox::from_id_salt("leaves").selected_text(DIRECTIONS[f.leaves].1).show_ui(ui, |ui| {
                            for (i, (_, label)) in DIRECTIONS.iter().enumerate() {
                                ui.selectable_value(&mut f.leaves, i, *label);
                            }
                        });
                        if ui.button("Add").clicked()
                            && let (Some(x), Some(y)) = (number(&f.point_x), number(&f.point_y))
                        {
                            events.push(UiEvent::WorkspaceAddPoint { name: f.point.trim().into(), x, y, leaves: DIRECTIONS[f.leaves].0 });
                        }
                    });
                    ui.label(egui::RichText::new("Fields: write {tag}, {description} or {product} as text on the Fields layer.").color(QUIET));
                }
                if let Some(meta) = &w.component {
                    let mut m = meta.clone();
                    let mut changed = false;
                    ui.horizontal(|ui| {
                        ui.label("Mounting");
                        let label = m.mounting.as_ref().map_or_else(|| "unknown".to_owned(), |k| format!("{k:?}"));
                        egui::ComboBox::from_id_salt("mounting").selected_text(label).show_ui(ui, |ui| {
                            use ecad_model::product::Mounting;
                            for (v, l) in [(None, "unknown"), (Some(Mounting::DinRail35), "DIN rail 35"), (Some(Mounting::Screw), "screw"), (Some(Mounting::DoorCutout), "door cut-out")] {
                                changed |= ui.selectable_value(&mut m.mounting, v, l).changed();
                            }
                        });
                        ui.label("Depth mm");
                        let depth = f.depth.get_or_insert_with(|| m.depth.map(|d| d.to_string()).unwrap_or_default());
                        if ui.add(egui::TextEdit::singleline(depth).desired_width(60.0)).changed() {
                            if depth.trim().is_empty() {
                                m.depth = None;
                                changed = true;
                            } else if let Some(parsed) = number(depth) {
                                m.depth = Some(parsed);
                                changed = true;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Rotations");
                        for r in [0u16, 90, 180, 270] {
                            let mut on = m.rotations.contains(&r) || (m.rotations.is_empty() && r == 0);
                            if ui.checkbox(&mut on, format!("{r}°")).changed() {
                                let mut set: Vec<u16> = if m.rotations.is_empty() { vec![0] } else { m.rotations.clone() };
                                set.retain(|x| *x != r);
                                if on {
                                    set.push(r);
                                }
                                set.sort_unstable();
                                m.rotations = set;
                                changed = true;
                            }
                        }
                    });
                    if changed {
                        events.push(UiEvent::WorkspaceMeta { record: json!(m) });
                    }
                    ui.label(egui::RichText::new("Footprint: Body, Mounting (one horizontal line: the rail axis), Drilling (circles), Clearance (one rectangle). Front: Front view, Cut-out, Door drilling.").color(QUIET));
                }
                ui.horizontal(|ui| {
                    ui.label("Origin at x;y");
                    ui.add(egui::TextEdit::singleline(&mut f.origin_x).desired_width(50.0));
                    ui.add(egui::TextEdit::singleline(&mut f.origin_y).desired_width(50.0));
                    if ui.button("Set origin").clicked()
                        && let (Some(x), Some(y)) = (number(&f.origin_x), number(&f.origin_y))
                    {
                        events.push(UiEvent::WorkspaceSetOrigin { x, y });
                    }
                });
                ui.separator();
                ui.label(egui::RichText::new("Import DXF or SVG").strong());
                ui.horizontal(|ui| {
                    if ui.button("Choose file…").clicked() {
                        f.file = rfd::FileDialog::new().add_filter("Drawing", &["dxf", "svg"]).pick_file();
                    }
                    ui.label(f.file.as_ref().map(|p| p.display().to_string()).unwrap_or_default());
                });
                ui.horizontal(|ui| {
                    ui.label("Scale ×").on_hover_text("A factor on the units as read: unitless DXF read as mm, SVG px at 96 per inch");
                    ui.add(egui::TextEdit::singleline(&mut f.scale).desired_width(60.0));
                    ui.label("Layers");
                    ui.add(egui::TextEdit::singleline(&mut f.layers).hint_text("source=Graphics; …"));
                });
                if let Some(file) = &f.file {
                    let event = |preview: bool| UiEvent::WorkspaceImport {
                        file: file.display().to_string(),
                        scale: number(&f.scale),
                        preview,
                        layers: pairs(&f.layers),
                    };
                    ui.horizontal(|ui| {
                        if ui.button("Read and report").clicked() {
                            events.push(event(true));
                        }
                        let ready = w.import_preview.as_ref().is_some_and(|r| r.units_known || number(&f.scale).is_some());
                        if ui.add_enabled(ready, egui::Button::new("Place it")).clicked() {
                            events.push(event(false));
                        }
                    });
                }
                if let Some(r) = w.import_preview.as_ref().or(w.imported.as_ref()) {
                    egui::CollapsingHeader::new("Import report").default_open(true).show(ui, |ui| report(ui, r));
                }
                ui.separator();
                list(ui, "Cannot be saved", &w.problems, WARNING);
                let errors: Vec<String> = w.issues.iter().filter(|(e, _)| *e).map(|(_, m)| m.clone()).collect();
                let warnings: Vec<String> = w.issues.iter().filter(|(e, _)| !*e).map(|(_, m)| m.clone()).collect();
                list(ui, "Errors", &errors, WARNING);
                list(ui, "Warnings", &warnings, QUIET);
                list(ui, "Unresolved (left missing, never invented)", &w.unresolved, WARNING);
                let existing = matches!(w.target, Target::Symbol { new: false, .. });
                if existing {
                    ui.horizontal(|ui| {
                        ui.label("Renamed points");
                        if ui.add(egui::TextEdit::singleline(&mut f.remap).hint_text("old=new; …")).changed() {
                            f.confirmed = false;
                        }
                    });
                }
                if matches!(w.target, Target::Component { .. }) {
                    ui.checkbox(&mut f.fields, "Also set the product's size, clearances, cut-out and mounting where drawn");
                }
                if ui.button("Preview").clicked() {
                    events.push(UiEvent::WorkspacePreview { remap: pairs(&f.remap) });
                }
                let current_digest = w.impact.as_ref().and_then(|i| i["digest"].as_str()).map(str::to_owned);
                if f.confirmation_digest != current_digest {
                    f.confirmation_digest = current_digest;
                    f.confirmed = false;
                }
                let mut confirm = None;
                if let Some(impact) = &w.impact {
                    egui::CollapsingHeader::new("Impact").default_open(true).show(ui, |ui| impact_view(ui, impact));
                    if impact["consequential"] == Value::Bool(true) {
                        ui.checkbox(&mut f.confirmed, "I reviewed this impact: apply it");
                        if f.confirmed {
                            confirm = impact["digest"].as_str().map(str::to_owned);
                        }
                    }
                }
                ui.horizontal(|ui| {
                    let invalid_depth = w.component.is_some()
                        && f.depth.as_deref().is_some_and(|v| !v.trim().is_empty() && number(v).is_none());
                    if invalid_depth {
                        ui.colored_label(WARNING, "Depth must be a number");
                    }
                    let blocked = invalid_depth || !w.problems.is_empty() || !errors.is_empty();
                    if ui.add_enabled(!blocked, egui::Button::new("Save")).clicked() {
                        events.push(UiEvent::WorkspaceSave { remap: pairs(&f.remap), confirm: confirm.clone(), fields: f.fields });
                        f.confirmed = false;
                    }
                    if ui.button("Cancel").clicked() {
                        events.push(UiEvent::WorkspaceCancel);
                        f.confirmed = false;
                    }
                });
            });
        });
        for e in events {
            self.send(e);
        }
    }
}

fn impact_view(ui: &mut egui::Ui, v: &Value) {
    if let Some(s) = v["summary"].as_str() {
        ui.label(s);
    }
    let strings = |key: &str| -> Vec<String> {
        v[key]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_owned))
            .collect()
    };
    list(ui, "Added", &strings("added"), QUIET);
    list(ui, "Removed", &strings("removed"), WARNING);
    let renamed: Vec<String> = v["renamed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|pair| Some(format!("{} → {}", pair.get(0)?.as_str()?, pair.get(1)?.as_str()?)))
        .collect();
    list(ui, "Renamed", &renamed, WARNING);
    list(ui, "Moved", &strings("moved"), QUIET);
    list(ui, "Pages", &strings("pages"), QUIET);
    list(ui, "Stored generated pages", &strings("generated_pages"), QUIET);
    list(ui, "Safety-related", &strings("safety"), WARNING);
    list(ui, "Unresolved", &strings("unresolved"), WARNING);
    list(ui, "Warnings", &strings("warnings"), WARNING);
    list(ui, "Layout", &strings("layout"), WARNING);
    if let Some(drawings) = v["drawings"].as_array() {
        egui::CollapsingHeader::new(format!("{} drawing(s)", drawings.len())).show(ui, |ui| {
            for d in drawings {
                let label = format!(
                    "{} on {}: {} displaced, {} wire end(s), {} node(s)",
                    d["device"].as_str().unwrap_or(""),
                    d["page"].as_str().unwrap_or(""),
                    d["displaced"].as_array().map_or(0, Vec::len),
                    d["wires"].as_array().map_or(0, Vec::len),
                    d["nodes"].as_array().map_or(0, Vec::len),
                );
                egui::CollapsingHeader::new(label).id_salt(d["function"].to_string()).show(ui, |ui| {
                    let txt = |x: &Value| x.as_str().unwrap_or_default().to_owned();
                    let at = |x: &Value| format!("({}; {})", x["x"], x["y"]);
                    for moved in d["displaced"].as_array().into_iter().flatten() {
                        ui.label(format!(
                            "Point {} {} ({}) → {} {} ({})",
                            txt(&moved["point"]),
                            at(&moved["from"]),
                            txt(&moved["leaves_from"]),
                            txt(&moved["becomes"]),
                            at(&moved["to"]),
                            txt(&moved["leaves_to"]),
                        ));
                    }
                    for m in d["mappings"].as_array().into_iter().flatten() {
                        let point = txt(&m["point"]);
                        let becomes = m["becomes"].as_str().unwrap_or(&point);
                        ui.label(format!(
                            "Mapping {point} → {becomes}; terminal {} ({})",
                            txt(&m["designation"]),
                            txt(&m["terminal"])
                        ));
                    }
                    for wire in d["wires"].as_array().into_iter().flatten() {
                        let name = wire["number"].as_str().or_else(|| wire["wire"].as_str()).unwrap_or_default();
                        ui.label(format!("Wire {name} ends at {}", txt(&wire["point"])));
                    }
                    for node in d["nodes"].as_array().into_iter().flatten() {
                        ui.label(format!("Node {}", txt(node)));
                    }
                });
            }
        });
    }
}
