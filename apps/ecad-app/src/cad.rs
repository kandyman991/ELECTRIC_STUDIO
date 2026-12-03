//! The native CAD panel (C0, C1): the tool palette, snaps and ortho, typed coordinates, the
//! active layer and layer controls, the selection's properties (inherited or explicit style,
//! text, dimension settings, stale status), alignment and distribution, and the overlays the
//! tools draw on the canvas. Every decision is the session's: this only sends `UiEvent`s and
//! paints what the frame says.

use super::{ACCENT, App, Frame, QUIET, TARGET, UiEvent, WARNING, egui};
use ecad_editor::Overlay;
use ecad_editor::cad::Mark;
use ecad_editor::cad::snap::Kind;
use ecad_editor::view::Viewport;
use ecad_model::cad::{Fill, LineStyle};
use eframe::egui::{Color32, Pos2, Rect, Stroke};
use serde_json::json;

#[derive(Default)]
pub(super) struct Fields {
    new_layer: String,
    /// Typed coordinates for the active tool.
    input: String,
    /// Layer renames being typed, by layer id.
    renames: std::collections::BTreeMap<uuid::Uuid, String>,
    /// Text and dimension override edits for the selection: (annotation, text).
    text: Option<(uuid::Uuid, String)>,
}

/// The tools in the palette: (name, label, tip).
const TOOLS: &[(&str, &str, &str)] = &[
    ("select", "Select", "Pick, window (drag right) or crossing (drag left); Shift adds"),
    ("cad:line", "Line", "L: lines from point to point; Enter or Esc ends"),
    ("cad:polyline", "Polyline", "P: click the first point to close, Enter to finish"),
    ("cad:rectangle", "Rectangle", "Two corners"),
    ("cad:circle", "Circle", "C: centre, then a point or a typed radius"),
    ("cad:arc", "Arc", "Centre, start, end (counter-clockwise)"),
    ("cad:text", "Text", "T: the text and height below, at the clicked point"),
    ("cad:hatch", "Hatch", "Boundary points; Enter or the first point closes"),
    ("cad:image", "Image", "Choose a PNG, then two corners (the width)"),
];

const DIMENSIONS: &[(&str, &str)] = &[
    ("cad:dimension:horizontal", "Horizontal"),
    ("cad:dimension:vertical", "Vertical"),
    ("cad:dimension:aligned", "Aligned"),
    ("cad:dimension:radius", "Radius"),
    ("cad:dimension:diameter", "Diameter"),
    ("cad:dimension:angle", "Angle"),
];

const TRANSFORMS: &[(&str, &str, &str)] = &[
    ("cad:move", "Move", "M with a selection: base point, then destination or @dx;dy"),
    ("cad:copy", "Copy", "Base point, then destinations (Ctrl-drag copies too)"),
    ("cad:rotate", "Rotate", "R with a selection: centre, then a point or a typed angle"),
    ("cad:scale", "Scale", "Base point, then a typed factor or reference and new points"),
];

const STYLES: [(LineStyle, &str); 4] = [
    (LineStyle::Continuous, "continuous"),
    (LineStyle::Dashed, "dashed"),
    (LineStyle::Dotted, "dotted"),
    (LineStyle::DashDot, "dash-dot"),
];

fn style_name(s: LineStyle) -> &'static str {
    STYLES.iter().find(|(l, _)| *l == s).map_or("continuous", |(_, n)| n)
}

/// CAD keys: Enter finishes, F3 toggles object snaps, F8 ortho; L, P, C, T and D pick tools.
pub(super) fn keys(i: &egui::InputState, cmd: bool, settings: &ecad_editor::cad::Settings, events: &mut Vec<UiEvent>) {
    if i.key_pressed(egui::Key::Enter) {
        events.push(UiEvent::Key { key: super::KeyName::Enter });
    }
    if i.key_pressed(egui::Key::F3) {
        let mut s = settings.clone();
        s.snap = if s.snap.any_object() {
            s.snap.objects_off()
        } else {
            ecad_editor::cad::snap::Modes { grid: s.snap.grid, ..Default::default() }
        };
        events.push(UiEvent::CadSettings { settings: s });
    }
    if i.key_pressed(egui::Key::F8) {
        let mut s = settings.clone();
        s.ortho = !s.ortho;
        events.push(UiEvent::CadSettings { settings: s });
    }
    if cmd {
        return;
    }
    for (key, tool) in [
        (egui::Key::L, "cad:line"),
        (egui::Key::P, "cad:polyline"),
        (egui::Key::C, "cad:circle"),
        (egui::Key::T, "cad:text"),
        (egui::Key::D, "cad:dimension:aligned"),
    ] {
        if i.key_pressed(key) {
            events.push(UiEvent::Tool { tool: tool.into() });
        }
    }
}

/// The status bar's CAD part: what the tool asks for and where the pointer snapped.
pub(super) fn status(ui: &mut egui::Ui, frame: &Frame) {
    if !frame.cad.prompt.is_empty() {
        ui.separator();
        ui.label(egui::RichText::new(&frame.cad.prompt).color(TARGET));
    }
    if let Some((p, kind)) = &frame.cad.cursor {
        ui.separator();
        ui.monospace(format!("{:.2}; {:.2} mm  {kind:?}", p.x, p.y));
    }
    let s = &frame.cad.settings;
    if s.ortho {
        ui.label(egui::RichText::new("ORTHO").color(ACCENT));
    }
    if !s.snap.any_object() {
        ui.label(egui::RichText::new("SNAP OFF").color(QUIET));
    }
}

fn at(rect: Rect, view: &Viewport, p: ecad_model::Point) -> Pos2 {
    let (x, y) = view.to_screen(p);
    Pos2::new(rect.min.x + x as f32, rect.min.y + y as f32)
}

/// The CAD overlays: selection and hover, previews, grips, the snap marker, the window and
/// stale-dimension warnings.
pub(super) fn paint_overlays(painter: &egui::Painter, rect: Rect, view: &Viewport, overlays: &[Overlay]) {
    let at = |p| at(rect, view, p);
    for o in overlays {
        match o {
            Overlay::CadShape { lines, mark } => {
                let stroke = match mark {
                    Mark::Hover => Stroke::new(2.0, QUIET),
                    Mark::Selected => Stroke::new(2.0, ACCENT),
                    Mark::Preview => Stroke::new(1.5, TARGET),
                };
                for l in lines {
                    painter.add(egui::Shape::line(l.iter().map(|p| at(*p)).collect(), stroke));
                }
            }
            Overlay::Grip { at: p, hot, .. } => {
                let r = Rect::from_center_size(at(*p), egui::vec2(8.0, 8.0));
                painter.rect_filled(r, 1.0, if *hot { TARGET } else { ACCENT });
                painter.rect_stroke(r, 1.0, Stroke::new(1.0, Color32::WHITE), egui::StrokeKind::Outside);
            }
            Overlay::Snap { at: p, kind } => {
                let c = at(*p);
                let s = Stroke::new(2.0, Color32::from_rgb(80, 220, 120));
                match kind {
                    Kind::Endpoint | Kind::Connection => {
                        painter.rect_stroke(
                            Rect::from_center_size(c, egui::vec2(12.0, 12.0)),
                            0.0,
                            s,
                            egui::StrokeKind::Middle,
                        );
                    }
                    Kind::Midpoint => {
                        let pts = vec![
                            c + egui::vec2(0.0, -7.0),
                            c + egui::vec2(7.0, 6.0),
                            c + egui::vec2(-7.0, 6.0),
                            c + egui::vec2(0.0, -7.0),
                        ];
                        painter.add(egui::Shape::line(pts, s));
                    }
                    Kind::Center | Kind::Quadrant => {
                        painter.circle_stroke(c, 6.0, s);
                    }
                    Kind::Intersection => {
                        painter.line_segment([c + egui::vec2(-6.0, -6.0), c + egui::vec2(6.0, 6.0)], s);
                        painter.line_segment([c + egui::vec2(-6.0, 6.0), c + egui::vec2(6.0, -6.0)], s);
                    }
                    Kind::Perpendicular => {
                        painter.line_segment([c + egui::vec2(-6.0, 6.0), c + egui::vec2(6.0, 6.0)], s);
                        painter.line_segment([c + egui::vec2(-6.0, 6.0), c + egui::vec2(-6.0, -6.0)], s);
                    }
                    Kind::Insertion | Kind::Grid | Kind::Free => {
                        painter.circle_filled(c, 2.5, s.color);
                    }
                }
                if !matches!(kind, Kind::Grid | Kind::Free) {
                    painter.text(
                        c + egui::vec2(10.0, -10.0),
                        egui::Align2::LEFT_BOTTOM,
                        format!("{kind:?}").to_lowercase(),
                        egui::FontId::proportional(11.0),
                        s.color,
                    );
                }
            }
            Overlay::Window { min, max, crossing } => {
                let r = Rect::from_two_pos(at(*min), at(*max));
                let (fill, stroke) = if *crossing {
                    (Color32::from_rgba_unmultiplied(80, 220, 120, 30), Color32::from_rgb(80, 220, 120))
                } else {
                    (Color32::from_rgba_unmultiplied(64, 156, 255, 30), ACCENT)
                };
                painter.rect_filled(r, 0.0, fill);
                painter.rect_stroke(r, 0.0, Stroke::new(1.0, stroke), egui::StrokeKind::Middle);
            }
            Overlay::Stale { at: p, .. } => {
                painter.text(at(*p), egui::Align2::CENTER_BOTTOM, "⚠ stale", egui::FontId::proportional(12.0), WARNING);
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
enum QuickIcon {
    Line,
    Polyline,
    Rectangle,
    Circle,
    Arc,
    Text,
    Hatch,
    Dimension,
}

impl QuickIcon {
    fn paint(self, painter: &egui::Painter, center: Pos2, color: Color32) {
        let p = |x, y| center + egui::vec2(x, y);
        let pen = Stroke::new(1.35, color);
        let path = |points: &[(f32, f32)]| {
            painter.add(egui::Shape::line(points.iter().map(|&(x, y)| p(x, y)).collect(), pen));
        };
        match self {
            Self::Line => path(&[(-6.0, 6.0), (6.0, -6.0)]),
            Self::Polyline => path(&[(-7.0, 5.0), (-3.0, -5.0), (3.0, 1.0), (7.0, -4.0)]),
            Self::Rectangle | Self::Hatch => {
                painter.rect_stroke(
                    Rect::from_center_size(center, egui::vec2(13.0, 10.0)),
                    0.0,
                    pen,
                    egui::StrokeKind::Middle,
                );
                if matches!(self, Self::Hatch) {
                    path(&[(-6.0, 1.0), (0.0, -5.0)]);
                    path(&[(-4.0, 5.0), (6.0, -5.0)]);
                    path(&[(2.0, 5.0), (6.0, 1.0)]);
                }
            }
            Self::Circle => {
                painter.circle_stroke(center, 6.2, pen);
            }
            Self::Arc => {
                let arc: Vec<_> = (0..=12)
                    .map(|i| {
                        let t = -2.75_f32 + i as f32 * 0.24;
                        p(t.cos() * 6.5, 1.5 + t.sin() * 6.5)
                    })
                    .collect();
                painter.add(egui::Shape::line(arc, pen));
            }
            Self::Text => {
                painter.text(center, egui::Align2::CENTER_CENTER, "T", egui::FontId::proportional(16.0), color);
            }
            Self::Dimension => {
                path(&[(-7.0, -4.0), (-7.0, 5.0)]);
                path(&[(7.0, -4.0), (7.0, 5.0)]);
                path(&[(-7.0, 1.0), (7.0, 1.0)]);
                path(&[(-4.0, -2.0), (-7.0, 1.0), (-4.0, 4.0)]);
                path(&[(4.0, -2.0), (7.0, 1.0), (4.0, 4.0)]);
            }
        }
    }
}

impl App {
    pub(super) fn cad_toolbar(&mut self, ui: &mut egui::Ui, frame: &Frame) {
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            ui.label("CAD");
            for (id, icon) in [
                ("cad:line", QuickIcon::Line),
                ("cad:polyline", QuickIcon::Polyline),
                ("cad:rectangle", QuickIcon::Rectangle),
                ("cad:circle", QuickIcon::Circle),
                ("cad:arc", QuickIcon::Arc),
                ("cad:text", QuickIcon::Text),
                ("cad:hatch", QuickIcon::Hatch),
                ("cad:dimension:aligned", QuickIcon::Dimension),
            ] {
                let (name, tip) = TOOLS
                    .iter()
                    .find_map(|&(tool, name, tip)| (tool == id).then_some((name, tip)))
                    .unwrap_or(("Aligned dimension", "D: pick two points, then place the dimension"));
                let active = frame.cad.tool == id;
                let response = ui.add(egui::Button::new("").selected(active).min_size(egui::vec2(25.0, 23.0)));
                let visuals = ui.style().interact_selectable(&response, active);
                icon.paint(ui.painter(), response.rect.center(), visuals.fg_stroke.color);
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, name));
                if response.on_hover_text(format!("{name}: {tip}")).clicked() {
                    pick = Some(id);
                }
            }
        });
        if let Some(id) = pick {
            self.send(UiEvent::Tool { tool: id.into() });
        }
    }

    pub(super) fn cad_window(&mut self, ctx: &egui::Context, frame: &Frame) {
        let mut events = Vec::new();
        let mut open = self.show_cad;
        let fields = &mut self.cad_fields;
        let cad = &frame.cad;
        let settings = cad.settings.clone();
        let mut s = settings.clone();
        egui::Window::new("CAD").open(&mut open).default_width(460.0).show(ctx, |ui| {
            egui::ScrollArea::vertical().max_height(720.0).show(ui, |ui| {
                // ---- tools ----
                ui.horizontal_wrapped(|ui| {
                    for (name, label, tip) in TOOLS {
                        let on = cad.tool == *name || (*name == "select" && frame.tool == "select");
                        if ui.selectable_label(on, *label).on_hover_text(*tip).clicked() {
                            if *name == "cad:image" {
                                if let Some(path) = rfd::FileDialog::new().add_filter("PNG", &["png"]).pick_file() {
                                    s.image = Some(path);
                                    events.push(UiEvent::CadSettings { settings: s.clone() });
                                    events.push(UiEvent::Tool { tool: (*name).into() });
                                }
                            } else {
                                events.push(UiEvent::Tool { tool: (*name).into() });
                            }
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Dimension:");
                    for (name, label) in DIMENSIONS {
                        if ui.selectable_label(cad.tool == *name, *label).clicked() {
                            events.push(UiEvent::Tool { tool: (*name).into() });
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled_ui(cad.selected > 0, |ui| {
                        for (name, label, tip) in TRANSFORMS {
                            if ui.selectable_label(cad.tool == *name, *label).on_hover_text(*tip).clicked() {
                                events.push(UiEvent::Tool { tool: (*name).into() });
                            }
                        }
                    });
                    if !cad.blocks.is_empty() {
                        egui::ComboBox::from_id_salt("cad-insert").selected_text("Insert block…").show_ui(ui, |ui| {
                            for (id, name, _) in &cad.blocks {
                                if ui.selectable_label(false, name).clicked() {
                                    events.push(UiEvent::Tool { tool: format!("cad:insert:{id}") });
                                }
                            }
                        });
                    }
                });
                // ---- typed coordinates ----
                ui.horizontal(|ui| {
                    ui.label("Type:");
                    let r = ui.add(egui::TextEdit::singleline(&mut fields.input).hint_text("x;y  @dx;dy  @d<angle  value"));
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !fields.input.trim().is_empty() {
                        events.push(UiEvent::CadInput { text: std::mem::take(&mut fields.input) });
                        r.request_focus();
                    }
                });
                // ---- snaps ----
                ui.collapsing("Snaps and drawing settings", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let m = &mut s.snap;
                        for (flag, label) in [
                            (&mut m.endpoint, "end"),
                            (&mut m.midpoint, "mid"),
                            (&mut m.center, "centre"),
                            (&mut m.quadrant, "quadrant"),
                            (&mut m.insertion, "insertion"),
                            (&mut m.intersection, "intersection"),
                            (&mut m.perpendicular, "perpendicular"),
                            (&mut m.connection, "connection point"),
                            (&mut m.grid, "grid"),
                        ] {
                            ui.checkbox(flag, label);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut s.ortho, "Ortho (F8)");
                        ui.label("Aperture");
                        ui.add(egui::DragValue::new(&mut s.aperture).range(2.0..=50.0).suffix(" px"));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Text");
                        ui.text_edit_singleline(&mut s.text);
                        ui.add(egui::DragValue::new(&mut s.text_height).range(0.5..=100.0).speed(0.1).suffix(" mm"));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Hatch");
                        let mut solid = matches!(s.hatch, Fill::Solid);
                        ui.checkbox(&mut solid, "solid");
                        s.hatch = match (solid, s.hatch) {
                            (true, _) => Fill::Solid,
                            (false, Fill::Lines { angle, spacing }) => {
                                let (mut a, mut sp) = (angle, spacing);
                                ui.add(egui::DragValue::new(&mut a).range(0.0..=180.0).suffix("°"));
                                ui.add(egui::DragValue::new(&mut sp).range(0.1..=100.0).speed(0.1).suffix(" mm"));
                                Fill::Lines { angle: a, spacing: sp }
                            }
                            (false, Fill::Solid) => Fill::Lines { angle: 45.0, spacing: 2.0 },
                        };
                    });
                    ui.horizontal(|ui| {
                        ui.label("Dimensions");
                        ui.add(egui::DragValue::new(&mut s.dimension_text_height).range(0.5..=50.0).speed(0.1).suffix(" mm"));
                        ui.add(egui::DragValue::new(&mut s.precision).range(0..=6).suffix(" decimals"));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Blocks");
                        ui.add(egui::DragValue::new(&mut s.block_rotation).suffix("°"));
                        ui.add(egui::DragValue::new(&mut s.block_scale).range(0.01..=1000.0).speed(0.01).prefix("×"));
                    });
                });
                // ---- layers ----
                ui.collapsing("Layers", |ui| {
                    egui::Grid::new("cad-layers").num_columns(7).show(ui, |ui| {
                        ui.label("active");
                        ui.label("name");
                        ui.label("on");
                        ui.label("lock");
                        ui.label("colour / style / weight");
                        ui.label("order");
                        ui.label("");
                        ui.end_row();
                        if ui.radio(s.layer.is_none(), "").clicked() {
                            s.layer = None;
                        }
                        ui.label("(no layer)");
                        ui.end_row();
                        for (i, row) in cad.layers.iter().enumerate() {
                            if ui.radio(row.active, "").on_hover_text("New geometry goes on this layer").clicked() {
                                s.layer = Some(ecad_model::cad::LayerId(row.id));
                            }
                            let name = fields.renames.entry(row.id).or_insert_with(|| row.name.clone());
                            let r = ui.add(egui::TextEdit::singleline(name).desired_width(90.0));
                            let mut record = row.record.clone();
                            let mut changed = false;
                            if r.lost_focus() && *name != row.name {
                                record["name"] = json!(name.trim());
                                changed = true;
                            }
                            let (mut visible, mut locked) = (row.visible, row.locked);
                            if ui.checkbox(&mut visible, "").changed() {
                                record["visible"] = json!(visible);
                                changed = true;
                            }
                            if ui.checkbox(&mut locked, "").changed() {
                                record["locked"] = json!(locked);
                                changed = true;
                            }
                            ui.horizontal(|ui| {
                                let mut color = row.color;
                                if ui.color_edit_button_srgb(&mut color).changed() {
                                    record["color"] = json!(color);
                                    changed = true;
                                }
                                egui::ComboBox::from_id_salt(("layer-style", row.id)).selected_text(style_name(row.line_style)).show_ui(ui, |ui| {
                                    for (st, n) in STYLES {
                                        if ui.selectable_label(st == row.line_style, n).clicked() {
                                            record["line_style"] = json!(st);
                                            changed = true;
                                        }
                                    }
                                });
                                egui::ComboBox::from_id_salt(("layer-weight", row.id)).selected_text(format!("{:.2}", f64::from(row.line_weight) / 100.0)).show_ui(ui, |ui| {
                                    for w in ecad_model::cad::LINE_WEIGHTS {
                                        if ui.selectable_label(w == row.line_weight, format!("{:.2} mm", f64::from(w) / 100.0)).clicked() {
                                            record["line_weight"] = json!(w);
                                            changed = true;
                                        }
                                    }
                                });
                            });
                            ui.horizontal(|ui| {
                                // Swap orders with the neighbour (rendering order).
                                let neighbour = |j: usize| cad.layers.get(j);
                                for (label, j) in [("▲", i.checked_sub(1)), ("▼", Some(i + 1))] {
                                    if let Some(other) = j.and_then(neighbour)
                                        && ui.small_button(label).clicked()
                                    {
                                        let (a, b) = if row.order == other.order { (other.order + 1, row.order) } else { (other.order, row.order) };
                                        let mut first = row.record.clone();
                                        first["order"] = json!(a);
                                        let mut second = other.record.clone();
                                        second["order"] = json!(b);
                                        events.push(UiEvent::CadOp { op: "put_cad_layer".into(), args: json!({ "record": first }) });
                                        events.push(UiEvent::CadOp { op: "put_cad_layer".into(), args: json!({ "record": second }) });
                                    }
                                }
                            });
                            if ui.small_button("Remove").on_hover_text(format!("{} annotations use it", row.annotations)).clicked() {
                                events.push(UiEvent::CadOp { op: "remove_cad_layer".into(), args: json!({ "layer": row.id.to_string() }) });
                            }
                            if changed {
                                events.push(UiEvent::CadOp { op: "put_cad_layer".into(), args: json!({ "record": record }) });
                            }
                            ui.end_row();
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut fields.new_layer);
                        if ui.button("New layer").clicked() && !fields.new_layer.trim().is_empty() {
                            let order = cad.layers.iter().map(|l| l.order).max().map_or(10, |o| o + 10);
                            events.push(UiEvent::CadOp {
                                op: "put_cad_layer".into(),
                                args: json!({"record": {"name": fields.new_layer.trim(), "color": [0, 0, 0], "line_weight": 25, "order": order}}),
                            });
                            fields.new_layer.clear();
                        }
                    });
                });
                // ---- selection ----
                if cad.selected > 0 {
                    ui.separator();
                    ui.heading(format!("{} selected", cad.selected));
                    let ids: Vec<String> = cad.selection.iter().map(|r| r.id.to_string()).collect();
                    let ids = ids.join(" ");
                    if cad.selected >= 2 {
                        ui.horizontal_wrapped(|ui| {
                            ui.label("Align:");
                            for (mode, label) in [("left", "left"), ("centerX", "centre ↔"), ("right", "right"), ("top", "top"), ("centerY", "centre ↕"), ("bottom", "bottom")] {
                                if ui.small_button(label).clicked() {
                                    events.push(UiEvent::CadOp { op: "align_annotations".into(), args: json!({"ids": ids, "mode": mode}) });
                                }
                            }
                        });
                    }
                    if cad.selected >= 3 {
                        ui.horizontal(|ui| {
                            ui.label("Distribute:");
                            for axis in ["horizontal", "vertical"] {
                                if ui.small_button(axis).clicked() {
                                    events.push(UiEvent::CadOp { op: "distribute_annotations".into(), args: json!({"ids": ids, "axis": axis}) });
                                }
                            }
                        });
                    }
                    for row in &cad.selection {
                        ui.separator();
                        let label = row.label.as_ref().map(|l| format!(" {l}")).unwrap_or_default();
                        ui.label(egui::RichText::new(format!("{}{label}", row.kind)).strong());
                        let mut record = row.record.clone();
                        let mut changed = false;
                        ui.horizontal(|ui| {
                            ui.label("Layer");
                            egui::ComboBox::from_id_salt(("ann-layer", row.id)).selected_text(row.layer.clone().unwrap_or_else(|| "(none)".into())).show_ui(ui, |ui| {
                                if ui.selectable_label(row.layer.is_none(), "(none)").clicked() {
                                    record["style"]["layer"] = serde_json::Value::Null;
                                    changed = true;
                                }
                                for l in &cad.layers {
                                    if ui.selectable_label(row.layer.as_deref() == Some(&l.name), &l.name).clicked() {
                                        record["style"]["layer"] = json!(l.id);
                                        changed = true;
                                    }
                                }
                            });
                        });
                        ui.horizontal(|ui| {
                            let mut own = row.color.is_some();
                            if ui.checkbox(&mut own, "own colour").changed() {
                                record["style"]["color"] = if own { json!(row.resolved_color) } else { serde_json::Value::Null };
                                changed = true;
                            }
                            let mut c = row.color.unwrap_or(row.resolved_color);
                            if own && ui.color_edit_button_srgb(&mut c).changed() {
                                record["style"]["color"] = json!(c);
                                changed = true;
                            }
                            egui::ComboBox::from_id_salt(("ann-style", row.id))
                                .selected_text(match row.line_style {
                                    Some(st) => style_name(st).to_owned(),
                                    None => format!("by layer ({})", style_name(row.resolved_line_style)),
                                })
                                .show_ui(ui, |ui| {
                                    if ui.selectable_label(row.line_style.is_none(), "by layer").clicked() {
                                        record["style"]["line_style"] = serde_json::Value::Null;
                                        changed = true;
                                    }
                                    for (st, n) in STYLES {
                                        if ui.selectable_label(row.line_style == Some(st), n).clicked() {
                                            record["style"]["line_style"] = json!(st);
                                            changed = true;
                                        }
                                    }
                                });
                            egui::ComboBox::from_id_salt(("ann-weight", row.id))
                                .selected_text(match row.line_weight {
                                    Some(w) => format!("{:.2} mm", f64::from(w) / 100.0),
                                    None => format!("by layer ({:.2})", f64::from(row.resolved_line_weight) / 100.0),
                                })
                                .show_ui(ui, |ui| {
                                    if ui.selectable_label(row.line_weight.is_none(), "by layer").clicked() {
                                        record["style"]["line_weight"] = serde_json::Value::Null;
                                        changed = true;
                                    }
                                    for w in ecad_model::cad::LINE_WEIGHTS {
                                        if ui.selectable_label(row.line_weight == Some(w), format!("{:.2} mm", f64::from(w) / 100.0)).clicked() {
                                            record["style"]["line_weight"] = json!(w);
                                            changed = true;
                                        }
                                    }
                                });
                        });
                        // Text and dimension properties.
                        let shape = &row.record["shape"];
                        match shape["type"].as_str() {
                            Some("text") => {
                                let entry = fields.text.get_or_insert_with(|| (row.id, shape["value"].as_str().unwrap_or_default().to_owned()));
                                if entry.0 != row.id {
                                    *entry = (row.id, shape["value"].as_str().unwrap_or_default().to_owned());
                                }
                                ui.horizontal(|ui| {
                                    ui.label("Text");
                                    let r = ui.text_edit_singleline(&mut entry.1);
                                    if r.lost_focus() && entry.1 != shape["value"].as_str().unwrap_or_default() {
                                        record["shape"]["value"] = json!(entry.1);
                                        changed = true;
                                    }
                                    let mut h = shape["height"].as_f64().unwrap_or(3.5);
                                    if ui.add(egui::DragValue::new(&mut h).range(0.5..=100.0).speed(0.1).suffix(" mm")).drag_stopped() {
                                        record["shape"]["height"] = json!(h);
                                        changed = true;
                                    }
                                });
                            }
                            Some("dimension") => {
                                ui.horizontal(|ui| {
                                    let mut precision = shape["precision"].as_u64().unwrap_or(0);
                                    if ui.add(egui::DragValue::new(&mut precision).range(0..=6).suffix(" decimals")).changed() {
                                        record["shape"]["precision"] = json!(precision);
                                        changed = true;
                                    }
                                    let mut h = shape["text_height"].as_f64().unwrap_or(2.5);
                                    if ui.add(egui::DragValue::new(&mut h).range(0.5..=50.0).speed(0.1).suffix(" mm")).drag_stopped() {
                                        record["shape"]["text_height"] = json!(h);
                                        changed = true;
                                    }
                                });
                                let entry = fields.text.get_or_insert_with(|| (row.id, shape["text"].as_str().unwrap_or_default().to_owned()));
                                if entry.0 != row.id {
                                    *entry = (row.id, shape["text"].as_str().unwrap_or_default().to_owned());
                                }
                                ui.horizontal(|ui| {
                                    ui.label("Text (<> is the value)");
                                    let r = ui.text_edit_singleline(&mut entry.1);
                                    if r.lost_focus() && entry.1 != shape["text"].as_str().unwrap_or_default() {
                                        record["shape"]["text"] = if entry.1.trim().is_empty() { serde_json::Value::Null } else { json!(entry.1) };
                                        changed = true;
                                    }
                                });
                                match &row.status {
                                    Some(ecad_model::cad::geometry::DimensionStatus::Stale { reason }) => {
                                        ui.colored_label(WARNING, format!("Stale: {reason}"));
                                        ui.horizontal(|ui| {
                                            if ui.button("Reconcile").on_hover_text("Fit it to the measured geometry again").clicked() {
                                                events.push(UiEvent::CadOp { op: "reconcile_dimension".into(), args: json!({"id": row.id.to_string()}) });
                                            }
                                            if ui.button("Detach").on_hover_text("Measure nothing: keep its points").clicked() {
                                                events.push(UiEvent::CadOp { op: "detach_dimension".into(), args: json!({"id": row.id.to_string()}) });
                                            }
                                        });
                                    }
                                    Some(ecad_model::cad::geometry::DimensionStatus::Current) => {
                                        ui.label("Measures its geometry (current)");
                                    }
                                    _ => {
                                        ui.label("Free dimension (measures its own points)");
                                    }
                                }
                            }
                            _ => {}
                        }
                        if changed {
                            events.push(UiEvent::CadOp { op: "update_annotation".into(), args: json!({ "record": record }) });
                        }
                    }
                }
                // ---- stale dimensions ----
                if !cad.stale.is_empty() {
                    ui.separator();
                    ui.colored_label(WARNING, format!("{} stale dimension(s): release is blocked until each is reconciled, detached or edited", cad.stale.len()));
                    for (id, page, why) in &cad.stale {
                        ui.horizontal(|ui| {
                            ui.label(format!("page {page}: {why}"));
                            if ui.small_button("Select").clicked() {
                                events.push(UiEvent::CadSelect { ids: vec![*id] });
                            }
                        });
                    }
                }
                ui.separator();
                ui.label(format!("{} annotations on this page; {} blocks", cad.annotations, cad.blocks.len()));
            });
        });
        if s != settings {
            events.push(UiEvent::CadSettings { settings: s });
        }
        self.show_cad = open;
        for e in events {
            self.send(e);
        }
    }
}
