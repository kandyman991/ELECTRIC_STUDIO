//! The app's native CAD panel (C0, C1): layers (visibility, lock, attributes, order, the active
//! layer) and blocks, the CAD tool's state (prompt, snapped cursor, settings), the selected
//! annotations' properties and the stale dimensions; the CAD edits by registry name, each one
//! undo step.

use super::Session;
use crate::registry;
use serde::Serialize;

/// What the CAD panel shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct CadInfo {
    /// Layers in rendering order.
    pub layers: Vec<CadLayerRow>,
    /// Blocks by name: (id, name, inserts).
    pub blocks: Vec<(uuid::Uuid, String, usize)>,
    /// Annotations on the shown page.
    pub annotations: usize,
    /// The CAD tool in use (`cad:line` …), empty for none.
    pub tool: String,
    /// What the tool or the selection asks for next.
    pub prompt: String,
    /// The pointer's snapped position and what it snapped to, while a CAD tool or drag is on.
    pub cursor: Option<(ecad_model::Point, crate::cad::snap::Kind)>,
    pub settings: crate::cad::Settings,
    /// The selected annotations (at most 200 listed).
    pub selection: Vec<AnnotationRow>,
    /// How many are selected.
    pub selected: usize,
    /// Stale dimensions in the project: (id, page name, why).
    pub stale: Vec<(uuid::Uuid, String, String)>,
}

/// A selected annotation, for the properties panel.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AnnotationRow {
    pub id: uuid::Uuid,
    pub kind: String,
    pub layer: Option<String>,
    /// The attributes it sets itself (`None`: by layer).
    pub color: Option<[u8; 3]>,
    pub line_style: Option<ecad_model::cad::LineStyle>,
    pub line_weight: Option<u16>,
    /// After inheritance.
    pub resolved_color: [u8; 3],
    pub resolved_line_style: ecad_model::cad::LineStyle,
    pub resolved_line_weight: u16,
    /// The complete annotation, for an edit that changes one property.
    pub record: serde_json::Value,
    /// A dimension's printed value and status.
    pub label: Option<String>,
    pub status: Option<ecad_model::cad::geometry::DimensionStatus>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CadLayerRow {
    pub id: uuid::Uuid,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    pub color: [u8; 3],
    pub annotations: usize,
    pub line_style: ecad_model::cad::LineStyle,
    pub line_weight: u16,
    pub order: u64,
    /// New geometry goes on this layer.
    pub active: bool,
    /// The complete layer, for an edit that changes one attribute.
    pub record: serde_json::Value,
}

impl Session {
    /// A CAD edit by registry name: one undo step, refused with the reason.
    pub(super) fn cad_op(&mut self, op: &str, args: &serde_json::Value) {
        if !registry::cad_operation(op) || registry::find(op).is_some_and(|d| d.class == registry::Class::Query) {
            self.message = Some(format!("`{op}` is not a CAD edit"));
            return;
        }
        let args = if args.is_null() { serde_json::json!({}) } else { args.clone() };
        let ctx = self.context();
        match registry::lower_with(&ctx, self.editor.project(), op, &args) {
            Ok(l) => {
                let r = self.editor.run(&l.label, l.commands);
                self.report(r);
                if self.message.is_none() {
                    self.message = Some(l.label);
                }
            }
            Err(e) => self.message = Some(e),
        }
    }

    pub(super) fn cad_info(&self) -> CadInfo {
        let p = self.editor.project();
        let mut layers: Vec<&ecad_model::cad::Layer> = p.cad.layers.values().collect();
        layers.sort_by_key(|l| (l.order, l.id));
        CadInfo {
            layers: layers
                .into_iter()
                .map(|l| CadLayerRow {
                    id: l.id.0,
                    name: l.name.clone(),
                    visible: l.visible,
                    locked: l.locked,
                    color: l.color,
                    annotations: p.annotations.values().filter(|a| a.style.layer == Some(l.id)).count(),
                    line_style: l.line_style,
                    line_weight: l.line_weight,
                    order: l.order,
                    active: self.editor.cad_settings().layer == Some(l.id),
                    record: serde_json::to_value(l).unwrap_or_default(),
                })
                .collect(),
            blocks: p
                .cad
                .blocks
                .values()
                .map(|b| {
                    let used = p
                        .annotations
                        .values()
                        .filter(|a| matches!(a.shape, ecad_model::cad::Shape::Insert { block, .. } if block == b.id))
                        .count();
                    (b.id.0, b.name.clone(), used)
                })
                .collect(),
            annotations: p.annotations.values().filter(|a| a.page == self.editor.page()).count(),
            tool: self.editor.cad_tool().map(|t| t.name()).unwrap_or_default(),
            prompt: self.editor.cad_prompt(),
            cursor: self.editor.cad_snap().map(|s| (s.at, s.kind)),
            settings: self.editor.cad_settings().clone(),
            selected: self.editor.cad_selection().len(),
            selection: self
                .editor
                .cad_selection()
                .iter()
                .take(200)
                .filter_map(|id| p.annotations.get(id))
                .map(|a| {
                    let r = p.cad.resolve(&a.style);
                    let (label, status) = match &a.shape {
                        ecad_model::cad::Shape::Dimension(d) => (Some(d.label()), p.dimension_status(a.id)),
                        _ => (None, None),
                    };
                    AnnotationRow {
                        id: a.id.0,
                        kind: a.shape.kind_name().into(),
                        layer: a.style.layer.and_then(|l| p.cad.layers.get(&l)).map(|l| l.name.clone()),
                        color: a.style.color,
                        line_style: a.style.line_style,
                        line_weight: a.style.line_weight,
                        resolved_color: r.color,
                        resolved_line_style: r.line_style,
                        resolved_line_weight: r.line_weight,
                        record: serde_json::to_value(a).unwrap_or_default(),
                        label,
                        status,
                    }
                })
                .collect(),
            stale: self
                .editor
                .stale_dimensions()
                .into_iter()
                .map(|(id, page, why)| (id.0, p.page(page).map(|pg| pg.name.clone()).unwrap_or_default(), why))
                .collect(),
        }
    }
}
