//! The app's native CAD panel (C0): layers (visibility, lock, attributes) and blocks, and the
//! CAD edits by registry name, each one undo step. Interactive drawing tools, grips and
//! snapping are C1; this is the shared foundation they will use.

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
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CadLayerRow {
    pub id: uuid::Uuid,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    pub color: [u8; 3],
    pub annotations: usize,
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
        }
    }
}
