//! The symbol and component editors in the app (C2): a [`Workspace`] whose scratch editor
//! takes the session's place while it is open, so every C1 tool, snap, grip, typed coordinate,
//! layer and undo works on it unchanged, and the project is out of reach until the workspace is
//! saved (through the registry operation every interface uses) or cancelled.

use super::{Session, UiEvent};
use crate::registry;
use crate::workspace::{ComponentMeta, SymbolMeta, Target, Workspace};
use ecad_model::Point;
use ecad_model::cad::LayerId;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// An open workspace and what it put aside.
#[derive(Debug)]
pub(super) struct Open {
    /// While open, `ws.editor` holds the project's editor; the session's is the scratch one.
    ws: Workspace,
    view: crate::view::Viewport,
    /// The last impact preview, for the scratch editor's revision it was made at.
    preview: Option<(u64, Value)>,
    /// The exact worker result whose report was displayed, with its source and requested scale.
    import_preview: Option<(String, Option<f64>, ecad_view::import::Imported)>,
}

/// What the workspace panel shows.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WorkspaceInfo {
    pub target: Target,
    pub title: String,
    pub symbol: Option<SymbolMeta>,
    pub component: Option<ComponentMeta>,
    /// The definition as drawn now (symbol or component geometry), or why it can't be read.
    pub record: Option<Value>,
    pub problems: Vec<String>,
    /// Checks: (error, message).
    pub issues: Vec<(bool, String)>,
    /// What the component geometry leaves unresolved.
    pub unresolved: Vec<String>,
    /// The product fields the geometry states (component).
    pub fields: Option<Value>,
    /// The last impact preview, while still current.
    pub impact: Option<Value>,
    /// The last import's report.
    pub imported: Option<ecad_view::import::Report>,
    /// A file read and not placed yet.
    pub import_preview: Option<ecad_view::import::Report>,
    pub changed: bool,
}

/// Events accepted while a workspace is open: drawing, viewing and the workspace's own.
pub(super) fn allowed(ev: &UiEvent) -> bool {
    matches!(
        ev,
        UiEvent::Resize { .. }
            | UiEvent::PointerMove { .. }
            | UiEvent::PointerDown { .. }
            | UiEvent::PointerUp { .. }
            | UiEvent::Wheel { .. }
            | UiEvent::Key { .. }
            | UiEvent::Fit
            | UiEvent::ShowPage { .. }
            | UiEvent::CadOp { .. }
            | UiEvent::CadSettings { .. }
            | UiEvent::CadInput { .. }
            | UiEvent::CadSelect { .. }
            | UiEvent::Modifiers { .. }
            | UiEvent::WorkspaceImport { .. }
            | UiEvent::WorkspaceMeta { .. }
            | UiEvent::WorkspaceAddPoint { .. }
            | UiEvent::WorkspaceSetOrigin { .. }
            | UiEvent::WorkspacePreview { .. }
            | UiEvent::WorkspaceSave { .. }
            | UiEvent::WorkspaceCancel
    ) || matches!(ev, UiEvent::Tool { tool } if tool == "select" || tool.starts_with("cad:"))
}

impl Session {
    /// The project's editor: the session's own, or the one a workspace put aside.
    pub(super) fn project_editor_mut(&mut self) -> &mut crate::Editor {
        match self.workspace.as_mut() {
            Some(open) => &mut open.ws.editor,
            None => &mut self.editor,
        }
    }

    pub(super) fn workspace_open(&self) -> bool {
        self.workspace.is_some()
    }

    fn enter(&mut self, mut ws: Workspace) {
        std::mem::swap(&mut self.editor, &mut ws.editor);
        let view = self.view;
        self.workspace = Some(Box::new(Open { ws, view, preview: None, import_preview: None }));
        self.fit();
    }

    /// Run `f` with the workspace holding its own scratch editor again.
    fn with_ws<R>(&mut self, f: impl FnOnce(&mut Workspace) -> R) -> Option<R> {
        let mut open = self.workspace.take()?;
        std::mem::swap(&mut self.editor, &mut open.ws.editor);
        let r = f(&mut open.ws);
        std::mem::swap(&mut self.editor, &mut open.ws.editor);
        self.workspace = Some(open);
        Some(r)
    }

    /// Close the workspace: the project's editor and view come back.
    fn leave(&mut self) -> Option<Workspace> {
        let mut open = self.workspace.take()?;
        std::mem::swap(&mut self.editor, &mut open.ws.editor);
        self.view = open.view;
        Some(open.ws)
    }

    /// Open the symbol editor: `mode` edit (an existing symbol), new (an empty one called
    /// `id`) or duplicate (`symbol` copied as `id`, added when saved).
    pub(super) fn open_symbol_editor(&mut self, symbol: &str, mode: &str, id: &str) {
        if self.workspace_open() {
            self.message = Some("Another editor is open: save or cancel it first".into());
            return;
        }
        let p = self.editor.project();
        let ws = match mode {
            "edit" => Workspace::symbol(p, symbol, false),
            "new" => Workspace::symbol(p, id, true),
            "duplicate" => p.symbol(&ecad_model::SymbolId::new(symbol)).map_err(|e| e.to_string()).and_then(|def| {
                if p.symbols.keys().any(|k| k.0.eq_ignore_ascii_case(id)) {
                    return Err(format!("symbol {id} already exists"));
                }
                let mut copy = def.clone();
                copy.id = ecad_model::SymbolId::new(id);
                Workspace::from_symbol(&copy, true)
            }),
            other => Err(format!("`{other}`: edit, new or duplicate")),
        };
        match ws {
            Ok(ws) => self.enter(ws),
            Err(e) => self.message = Some(e),
        }
    }

    pub(super) fn open_component_editor(&mut self, product: &str) {
        if self.workspace_open() {
            self.message = Some("Another editor is open: save or cancel it first".into());
            return;
        }
        let ws = registry::products::find_product(self.editor.project(), product)
            .and_then(|id| Workspace::component(self.editor.project(), id));
        match ws {
            Ok(ws) => self.enter(ws),
            Err(e) => self.message = Some(e),
        }
    }

    pub(super) fn workspace_event(&mut self, ev: UiEvent) {
        if !self.workspace_open() {
            self.message = Some("No symbol or component editor is open".into());
            return;
        }
        if matches!(&ev, UiEvent::WorkspaceMeta { .. })
            && let Some(open) = self.workspace.as_mut()
        {
            open.preview = None;
        }
        let r: Result<String, String> = match ev {
            UiEvent::WorkspaceImport { file, scale, preview, layers } => {
                self.workspace_import(&file, scale, preview, &layers)
            }
            UiEvent::WorkspaceMeta { record } => self
                .with_ws(|ws| match &ws.target {
                    Target::Symbol { id, .. } => serde_json::from_value::<SymbolMeta>(record)
                        .map_err(|e| format!("invalid symbol properties: {e}"))
                        .and_then(|m| {
                            if &m.id != id {
                                return Err("the symbol id is chosen when the editor opens".into());
                            }
                            ws.symbol = Some(m);
                            Ok("Symbol properties set".into())
                        }),
                    Target::Component { .. } => serde_json::from_value::<ComponentMeta>(record)
                        .map_err(|e| format!("invalid component properties: {e}"))
                        .map(|m| {
                            ws.component = Some(m);
                            "Component properties set".into()
                        }),
                })
                .unwrap_or_else(|| Err("no editor".into())),
            UiEvent::WorkspaceAddPoint { name, x, y, leaves } => self
                .with_ws(|ws| {
                    ws.add_point(&name, Point::new(x, y), leaves).map(|()| format!("Connection point {name} added"))
                })
                .unwrap_or_else(|| Err("no editor".into())),
            UiEvent::WorkspaceSetOrigin { x, y } => self
                .with_ws(|ws| ws.set_origin(Point::new(x, y)).map(|()| "Origin set".to_owned()))
                .unwrap_or_else(|| Err("no editor".into())),
            UiEvent::WorkspacePreview { remap } => self.workspace_preview(&remap),
            UiEvent::WorkspaceSave { remap, confirm, fields } => self.workspace_save(&remap, confirm, fields),
            UiEvent::WorkspaceCancel => {
                self.leave();
                Ok("Editor closed; nothing changed".into())
            }
            _ => Err("not a workspace event".into()),
        };
        self.message = Some(r.unwrap_or_else(|e| e));
        let revision = self.editor.revision();
        if let Some(open) = self.workspace.as_mut()
            && open.preview.as_ref().is_some_and(|(rev, _)| *rev != revision)
        {
            open.preview = None;
        }
    }

    fn workspace_import(
        &mut self,
        file: &str,
        scale: Option<f64>,
        preview: bool,
        layers: &BTreeMap<String, String>,
    ) -> Result<String, String> {
        if preview {
            if let Some(open) = self.workspace.as_mut() {
                open.import_preview = None;
            }
            let bytes = registry::geometry_read_file(file)?;
            let name = std::path::Path::new(file)
                .file_name()
                .map_or_else(|| file.to_owned(), |n| n.to_string_lossy().into_owned());
            let imported = crate::geometry_import::import(&bytes, &name, scale)?;
            let summary = imported.report.summary();
            let open = self.workspace.as_mut().ok_or("no editor")?;
            open.import_preview = Some((file.to_owned(), scale, imported));
            return Ok(format!("Read, not placed: {summary}"));
        }
        let open = self.workspace.as_mut().ok_or("no editor")?;
        if !open.import_preview.as_ref().is_some_and(|(path, factor, _)| path == file && *factor == scale) {
            return Err("Read and report this file at the chosen scale before placing it".into());
        }
        let pending = open.import_preview.take().ok_or("Read and report this file before placing it")?;
        let summary = pending.2.report.summary();
        let r = self.with_ws(|ws| {
            let mut map: BTreeMap<String, LayerId> = BTreeMap::new();
            for (source, target) in layers {
                let id = ws.layer(target).ok_or_else(|| format!("the editor has no layer `{target}`"))?;
                map.insert(source.clone(), id);
            }
            ws.import(&pending.2, &map)
        });
        match r.unwrap_or_else(|| Err("no editor".into())) {
            Ok(n) => Ok(format!("Imported {n} shapes: {summary}")),
            Err(error) => {
                if let Some(open) = self.workspace.as_mut() {
                    open.import_preview = Some(pending);
                }
                Err(error)
            }
        }
    }

    /// The registry operation saving the workspace would run: name and arguments.
    fn workspace_operation(
        &mut self,
        remap: &BTreeMap<String, String>,
        confirm: Option<String>,
        fields: bool,
    ) -> Result<(&'static str, Value), String> {
        self.with_ws(|ws| -> Result<(&'static str, Value), String> {
            match ws.target.clone() {
                Target::Symbol { new, .. } => {
                    let def = ws.to_symbol()?;
                    if new {
                        Ok(("add_symbol_definition", json!({ "record": def })))
                    } else {
                        let mut args = json!({ "record": def });
                        if !remap.is_empty() {
                            args["remap"] = json!(remap);
                        }
                        if let Some(c) = confirm {
                            args["confirm"] = json!(c);
                        }
                        Ok(("update_symbol", args))
                    }
                }
                Target::Component { product } => {
                    let g = ws.to_component()?;
                    let mut args = json!({ "product": product.0.to_string(), "record": g });
                    if fields {
                        args["fields"] = json!("yes");
                    }
                    Ok(("set_product_geometry", args))
                }
            }
        })
        .unwrap_or_else(|| Err("no editor".into()))
    }

    fn workspace_preview(&mut self, remap: &BTreeMap<String, String>) -> Result<String, String> {
        let (op, args) = self.workspace_operation(remap, None, false)?;
        let revision = self.editor.revision();
        let ctx = self.context();
        let project = self.workspace.as_ref().map(|o| o.ws.editor.project()).ok_or("no editor")?;
        let preview = match op {
            "update_symbol" => registry::query_with(&ctx, project, "symbol_impact", &args)?,
            _ => registry::lower_with(&ctx, project, op, &args)?.result,
        };
        let summary = preview["summary"].as_str().map_or_else(|| "Previewed".to_owned(), str::to_owned);
        if let Some(open) = self.workspace.as_mut() {
            open.preview = Some((revision, preview));
        }
        Ok(summary)
    }

    fn workspace_save(
        &mut self,
        remap: &BTreeMap<String, String>,
        confirm: Option<String>,
        fields: bool,
    ) -> Result<String, String> {
        let (op, args) = self.workspace_operation(remap, confirm, fields)?;
        let ctx = self.context();
        let project = self.workspace.as_ref().map(|o| o.ws.editor.project()).ok_or("no editor")?;
        if let Some(why) = self.workspace.as_ref().and_then(|o| o.ws.editor.locked()) {
            return Err(format!("{why}: the editor stays open (save or cancel later)"));
        }
        let lowered = registry::lower_with(&ctx, project, op, &args)?;
        let notes: Vec<String> = ["layout", "warnings", "unresolved"]
            .iter()
            .flat_map(|k| lowered.result[*k].as_array().cloned().unwrap_or_default())
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        let open = self.workspace.as_mut().ok_or("no editor")?;
        open.ws.editor.run(&lowered.label, lowered.commands).map_err(|e| e.to_string())?;
        self.leave();
        Ok(if notes.is_empty() { lowered.label } else { format!("{}: {}", lowered.label, notes.join("; ")) })
    }

    pub(super) fn workspace_info(&self) -> Option<WorkspaceInfo> {
        let open = self.workspace.as_ref()?;
        // While open, the session's editor is the scratch one; `open.ws.editor` the project's.
        let scratch = self.editor.project();
        let mut info = WorkspaceInfo {
            target: open.ws.target.clone(),
            title: match &open.ws.target {
                Target::Symbol { id, new: true } => format!("New symbol {id}"),
                Target::Symbol { id, new: false } => format!("Symbol {id}"),
                Target::Component { product } => format!(
                    "Component geometry: {}",
                    open.ws.editor.project().parts.get(product).map(|p| p.label()).unwrap_or_default()
                ),
            },
            symbol: open.ws.symbol.clone(),
            component: open.ws.component.clone(),
            record: None,
            problems: Vec::new(),
            issues: Vec::new(),
            unresolved: Vec::new(),
            fields: None,
            impact: open.preview.as_ref().filter(|(rev, _)| *rev == self.editor.revision()).map(|(_, v)| v.clone()),
            imported: open.ws.imported.clone(),
            import_preview: open.import_preview.as_ref().map(|(_, _, i)| i.report.clone()),
            changed: self.editor.undo_label().is_some(),
        };
        match (&open.ws.symbol, &open.ws.component) {
            (Some(meta), _) => match crate::workspace::symbol_of(scratch, meta) {
                Ok(def) => {
                    info.issues = def.check().into_iter().map(|i| (i.error, i.message)).collect();
                    info.record = serde_json::to_value(&def).ok();
                }
                Err(e) => info.problems.push(e),
            },
            (None, Some(meta)) => match crate::workspace::component_of(scratch, meta) {
                Ok(g) => {
                    info.unresolved = g.unresolved();
                    info.fields = serde_json::to_value(g.product_fields()).ok();
                    info.record = serde_json::to_value(&g).ok();
                }
                Err(e) => info.problems.push(e),
            },
            (None, None) => {}
        }
        Some(info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecad_model::SymbolId;

    fn session() -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::open(dir.path()).unwrap();
        s.handle(UiEvent::Resize { width: 800.0, height: 600.0 });
        (dir, s)
    }

    fn rect(s: &mut Session, layer: &str, min: (f64, f64), max: (f64, f64)) {
        let page = s.editor().project().pages[&s.editor().page()].name.clone();
        let layer = s.editor().project().cad.layers.values().find(|l| l.name == layer).unwrap().id;
        s.handle(UiEvent::CadOp {
            op: "add_annotation".into(),
            args: json!({ "page": page, "record": {
                "shape": { "type": "rectangle", "min": { "x": min.0, "y": min.1 }, "max": { "x": max.0, "y": max.1 } },
                "style": { "layer": layer.0.to_string() } } }),
        });
    }

    fn used_symbol(s: &Session) -> SymbolId {
        let p = s.editor().project();
        p.functions
            .values()
            .map(|f| &f.symbol)
            .find(|id| p.symbols[*id].connection_points.len() >= 2 && !p.symbols[*id].bridged)
            .unwrap()
            .clone()
    }

    #[test]
    fn a_new_symbol_is_drawn_in_the_editor_and_saved_as_one_undo_step() {
        let (_d, mut s) = session();
        let before = s.editor().project().clone();
        s.handle(UiEvent::OpenSymbolEditor { symbol: String::new(), mode: "new".into(), id: "SAFETY-RELAY".into() });
        assert!(s.frame(None, [255; 3]).workspace.is_some(), "{:?}", s.frame(None, [255; 3]).status);
        rect(&mut s, "Graphics", (0.0, 0.0), (30.0, 40.0));
        assert_eq!(s.editor().project().annotations.len(), 3, "{}", s.frame(None, [255; 3]).status);
        for (n, x, y, d) in [("A1", 5.0, 40.0, "Up"), ("A2", 5.0, 0.0, "Down")] {
            let leaves = serde_json::from_value(json!(d)).unwrap();
            s.handle(UiEvent::WorkspaceAddPoint { name: n.into(), x, y, leaves });
        }
        // The project is out of reach meanwhile.
        s.handle(UiEvent::Save);
        assert!(s.frame(None, [255; 3]).status.contains("save or cancel"));
        let info = s.frame(None, [255; 3]).workspace.unwrap();
        assert!(info.problems.is_empty() && info.issues.iter().all(|(e, _)| !e), "{info:?}");
        s.handle(UiEvent::WorkspaceSave { remap: BTreeMap::new(), confirm: None, fields: false });
        let f = s.frame(None, [255; 3]);
        assert!(f.workspace.is_none(), "{}", f.status);
        let def = &s.editor().project().symbols[&SymbolId::new("SAFETY-RELAY")];
        assert_eq!(def.connection_points.len(), 2);
        s.handle(UiEvent::Key { key: super::super::KeyName::Undo });
        assert_eq!(s.editor().project(), &before);
    }

    #[test]
    fn a_used_symbols_point_change_needs_the_previewed_confirmation_and_cancel_changes_nothing() {
        let (_d, mut s) = session();
        let id = used_symbol(&s);
        let before = s.editor().project().clone();
        s.handle(UiEvent::OpenSymbolEditor { symbol: id.0.clone(), mode: "edit".into(), id: String::new() });
        // Moving everything moves the connection points: a semantic change.
        s.handle(UiEvent::WorkspaceSetOrigin { x: 2.5, y: 0.0 });
        s.handle(UiEvent::WorkspaceSave { remap: BTreeMap::new(), confirm: None, fields: false });
        let f = s.frame(None, [255; 3]);
        assert!(f.workspace.is_some() && f.status.contains("confirm"), "{}", f.status);
        s.handle(UiEvent::WorkspacePreview { remap: BTreeMap::new() });
        let impact = s.frame(None, [255; 3]).workspace.unwrap().impact.unwrap();
        assert_eq!(impact["consequential"], json!(true));
        let digest = impact["digest"].as_str().unwrap().to_owned();
        // Cancelling instead changes nothing.
        s.handle(UiEvent::WorkspaceCancel);
        assert_eq!(s.editor().project(), &before);
        // Reopened, changed the same way and confirmed, it applies with identities kept.
        s.handle(UiEvent::OpenSymbolEditor { symbol: id.0.clone(), mode: "edit".into(), id: String::new() });
        s.handle(UiEvent::WorkspaceSetOrigin { x: 2.5, y: 0.0 });
        s.handle(UiEvent::WorkspaceSave { remap: BTreeMap::new(), confirm: Some(digest), fields: false });
        let f = s.frame(None, [255; 3]);
        assert!(f.workspace.is_none(), "{}", f.status);
        let names = |p: &ecad_model::Project| {
            p.connections.values().map(|c| (c.from.clone(), c.to.clone())).collect::<Vec<_>>()
        };
        assert_eq!(names(s.editor().project()), names(&before));
        assert_ne!(s.editor().project().symbols[&id], before.symbols[&id]);
    }

    #[test]
    fn placement_uses_only_the_previewed_file_and_scale() {
        let (dir, mut s) = session();
        let file = dir.path().join("geometry.svg");
        std::fs::write(&file, r#"<svg xmlns="http://www.w3.org/2000/svg" width="10mm" height="10mm" viewBox="0 0 10 10"><line x1="1" y1="1" x2="9" y2="9" stroke="black"/></svg>"#).unwrap();
        let path = file.display().to_string();
        s.handle(UiEvent::OpenSymbolEditor {
            symbol: String::new(),
            mode: "new".into(),
            id: "es.preview-bound".into(),
        });
        let before = s.editor().project().annotations.len();
        let event = |file: &str, scale, preview| UiEvent::WorkspaceImport {
            file: file.into(),
            scale,
            preview,
            layers: BTreeMap::new(),
        };
        s.handle(event(&path, None, false));
        assert!(s.frame(None, [255; 3]).status.contains("before placing"));
        assert_eq!(s.editor().project().annotations.len(), before);
        s.handle(event(&path, None, true));
        let report = s.frame(None, [255; 3]).workspace.unwrap().import_preview.unwrap();
        s.handle(event(&path, Some(2.0), false));
        assert!(s.frame(None, [255; 3]).status.contains("before placing"));
        s.handle(event("different.svg", None, false));
        assert!(s.frame(None, [255; 3]).status.contains("before placing"));
        std::fs::remove_file(&file).unwrap();
        s.handle(event(&path, None, false));
        let info = s.frame(None, [255; 3]).workspace.unwrap();
        assert_eq!(info.imported.unwrap(), report);
        assert!(info.import_preview.is_none());
        assert_eq!(s.editor().project().annotations.len(), before + 1);
        s.handle(event(&path, None, false));
        assert_eq!(s.editor().project().annotations.len(), before + 1);
    }

    #[test]
    fn component_geometry_is_drawn_per_role_and_saved_to_the_product() {
        let (_d, mut s) = session();
        let Some(product) = s.editor().project().parts.keys().next().copied() else { return };
        s.handle(UiEvent::OpenComponentEditor { product: product.0.to_string() });
        assert!(s.frame(None, [255; 3]).workspace.is_some(), "{}", s.frame(None, [255; 3]).status);
        rect(&mut s, "Body", (0.0, 0.0), (45.0, 90.0));
        rect(&mut s, "Clearance", (-5.0, -30.0), (50.0, 120.0));
        let info = s.frame(None, [255; 3]).workspace.unwrap();
        assert!(info.problems.is_empty(), "{info:?}");
        assert!(info.unresolved.iter().any(|u| u.contains("mounting")), "{:?}", info.unresolved);
        s.handle(UiEvent::WorkspaceSave { remap: BTreeMap::new(), confirm: None, fields: true });
        let f = s.frame(None, [255; 3]);
        assert!(f.workspace.is_none(), "{}", f.status);
        let part = &s.editor().project().parts[&product];
        assert!(part.geometry_asset().is_some());
        assert_eq!((part.width, part.height), (Some(45.0), Some(90.0)));
    }
}
