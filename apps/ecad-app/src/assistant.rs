//! The assistant panel (AI1): a docked conversation about the open project with a local model.
//! It is read-only and off until a person turns it on for this project. Everything it may do
//! is decided in `ecad-assist`; this panel paints its state and forwards input. Answers are
//! computed on background threads: this panel only polls, so the app never waits for a model.

use super::{App, ERROR, QUIET, UiEvent, WARNING, egui};
use ecad_assist::assistant::{EntryState, ProviderState};
use ecad_assist::settings::{Excluded, Settings, default_path, project_key, project_settings_path};
use ecad_assist::{Assistant, Snapshot};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// The panel's state: settings, the conversation (lazily created), the input box.
#[derive(Default)]
pub(super) struct Panel {
    pub open: bool,
    core: Option<Assistant>,
    settings: Settings,
    path: Option<PathBuf>,
    loaded: bool,
    error: Option<String>,
    endpoint: String,
    input: String,
    /// The open folder and its key (canonicalised once per folder).
    dir: Option<PathBuf>,
    key: Option<String>,
}

impl Panel {
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        match default_path().and_then(|path| {
            let dir = self.dir.as_deref().ok_or_else(|| ecad_assist::AssistError::Settings("no project".into()))?;
            project_settings_path(&path, dir)
        }) {
            Ok(p) => {
                self.error = None;
                match Settings::load(&p) {
                    Ok(s) => self.settings = s,
                    // A damaged file is reported and the assistant stays off.
                    Err(e) => {
                        self.path = None;
                        self.error = Some(e.to_string());
                        return;
                    }
                }
                self.path = Some(p);
            }
            Err(e) => self.error = Some(e.to_string()),
        }
        self.endpoint = self.settings.endpoint.clone();
    }

    fn save(&mut self) {
        let r = match &self.path {
            Some(p) => self.settings.save(p).map_err(|e| e.to_string()),
            None => Err("no settings file".into()),
        };
        self.error = r.err();
    }

    /// The assistant on the configured endpoint (refused unless it is a loopback address).
    fn connect(&mut self) {
        match ecad_assist::ollama(&self.settings.endpoint) {
            Ok(p) => {
                let provider: Arc<dyn ecad_assist::Provider> = Arc::new(p);
                match &mut self.core {
                    Some(core) => core.set_provider(provider),
                    None => self.core = Some(Assistant::new(provider)),
                }
                if let Some(c) = &mut self.core {
                    c.refresh();
                }
            }
            Err(e) => {
                self.error = Some(e.to_string());
                if let Some(c) = &mut self.core {
                    c.clear();
                }
                self.core = None;
            }
        }
    }

    pub(super) fn reset_project(&mut self) {
        if let Some(mut core) = self.core.take() {
            core.shutdown(Duration::ZERO);
        }
        self.input.clear();
        self.settings = Settings::default();
        self.loaded = false;
        self.path = None;
        self.error = None;
    }

    /// Called every frame, open or not: applies background updates and follows the open project.
    pub fn tick(&mut self, ctx: &egui::Context, dir: &std::path::Path) {
        if self.dir.as_deref() != Some(dir) {
            self.reset_project();
            self.dir = Some(dir.to_owned());
            self.key = Some(project_key(dir));
        }
        if let Some(core) = &mut self.core {
            // Another project: the conversation and anything running go.
            core.observe(self.key.as_deref());
            core.poll();
            if core.busy() || core.provider_state == ProviderState::Checking {
                ctx.request_repaint_after(Duration::from_millis(80));
            }
        }
    }
}

impl App {
    pub(super) fn assistant_panel(&mut self, ui: &mut egui::Ui, frame: &super::Frame) {
        let reload = !self.assistant.loaded;
        self.assistant.load();
        if reload && self.assistant.settings.policy(self.assistant.key.as_deref().unwrap_or_default()).enabled {
            self.assistant.connect();
        }
        let revision = self.session.editor().revision();
        let mut events = Vec::new();
        let panel = &mut self.assistant;
        let key = panel.key.clone().unwrap_or_default();
        let mut policy = panel.settings.policy(&key);

        ui.horizontal(|ui| {
            ui.heading("Assistant");
            ui.label(egui::RichText::new("read-only · local").strong().color(QUIET))
                .on_hover_text("It can only run Electric Studio's read-only queries on this project. It cannot change, approve, release, import, run commands, read files or reach the internet.");
        });
        ui.label(egui::RichText::new(format!("Project: {}", frame.title)).color(QUIET));
        if let Some(e) = &panel.error {
            ui.label(egui::RichText::new(e).color(ERROR));
        }
        ui.separator();

        // Per-project activation: a person's explicit act, stored outside the project.
        let mut changed = ui
            .add_enabled(panel.path.is_some(), egui::Checkbox::new(&mut policy.enabled, "Let the assistant read this project"))
            .on_hover_text("Stored in your own settings, not in the project: turning it on or off changes no project file, revision or approval.")
            .changed();
        if !policy.enabled {
            ui.label(egui::RichText::new("Off. When on, it reads this project only through Electric Studio's read-only queries and gives the results to a model on this computer (Ollama). It never changes the project, and nothing is sent anywhere else.").color(QUIET));
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label("Never give the model:");
                for e in Excluded::ALL {
                    let mut on = policy.exclude.contains(&e);
                    if ui.checkbox(&mut on, e.label()).changed() {
                        if on {
                            policy.exclude.insert(e);
                        } else {
                            policy.exclude.remove(&e);
                        }
                        changed = true;
                    }
                }
            });
        }
        if changed {
            panel.settings.set_policy(&key, policy.clone());
            panel.save();
            if let Some(c) = &mut panel.core {
                c.clear();
            }
            if policy.enabled && panel.error.is_none() {
                panel.connect();
            }
            if panel.error.is_some() {
                return;
            }
        }
        if !policy.enabled {
            return;
        }
        if panel.core.is_none() && panel.error.is_none() {
            panel.connect();
        }

        // The provider: endpoint, status, model.
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Ollama at");
            let r = ui.add(egui::TextEdit::singleline(&mut panel.endpoint).desired_width(170.0));
            if (r.lost_focus() && panel.endpoint != panel.settings.endpoint) || ui.button("Check").clicked() {
                panel.settings.endpoint = panel.endpoint.trim().to_owned();
                panel.save();
                if panel.error.is_none() {
                    panel.connect();
                }
            }
        });
        let Some(core) = panel.core.as_mut() else { return };
        let models: Vec<String> = match &core.provider_state {
            ProviderState::Available { status, models } => {
                ui.label(
                    egui::RichText::new(format!(
                        "Connected: {} {} at {}",
                        status.provider, status.version, status.endpoint
                    ))
                    .color(QUIET),
                );
                if models.is_empty() {
                    ui.label(egui::RichText::new("No models installed. Install one with Ollama (`ollama pull <model>`); Electric Studio never downloads models.").color(WARNING));
                }
                models.iter().map(|m| m.name.clone()).collect()
            }
            ProviderState::Unavailable(e) => {
                ui.label(egui::RichText::new(format!("Not available: {e}")).color(WARNING));
                ui.label(egui::RichText::new("Start Ollama on this computer and press Check. Everything else in Electric Studio works without it.").color(QUIET));
                Vec::new()
            }
            ProviderState::Checking => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Checking…");
                });
                Vec::new()
            }
            ProviderState::Unknown => Vec::new(),
        };
        let mut model = panel.settings.model.clone().unwrap_or_default();
        if !models.is_empty() {
            let before = model.clone();
            egui::ComboBox::from_label("Model")
                .selected_text(if model.is_empty() { "choose…" } else { &model })
                .show_ui(ui, |ui| {
                    for m in &models {
                        ui.selectable_value(&mut model, m.clone(), m);
                    }
                });
            if model != before {
                panel.settings.model = Some(model.clone());
                let r = panel.path.as_ref().map(|p| panel.settings.save(p));
                panel.error = r.and_then(|r| r.err()).map(|e| e.to_string());
            }
            if !model.is_empty() && !models.contains(&model) {
                ui.label(egui::RichText::new(format!("`{model}` isn't installed in Ollama.")).color(WARNING));
            }
        }

        // The conversation.
        ui.separator();
        let bottom = 110.0;
        egui::ScrollArea::vertical().stick_to_bottom(true).max_height((ui.available_height() - bottom).max(80.0)).show(
            ui,
            |ui| {
                for e in &core.entries {
                    ui.label(egui::RichText::new(format!("You: {}", e.question)).strong());
                    if e.revision != revision {
                        ui.label(
                            egui::RichText::new(format!(
                                "The project has changed since this was asked (revision {} → {revision}).",
                                e.revision
                            ))
                            .color(WARNING),
                        );
                    }
                    match &e.state {
                        EntryState::Running => {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    egui::RichText::new(format!("{} — reading the project…", e.model)).color(QUIET),
                                );
                            });
                            for a in &e.activity {
                                ui.label(egui::RichText::new(a).small().color(QUIET));
                            }
                            if !e.streaming.is_empty() {
                                ui.label(&e.streaming);
                            }
                        }
                        EntryState::Done(a) => {
                            ui.label(
                                egui::RichText::new(format!("Model-generated explanation ({}):", a.model))
                                    .small()
                                    .color(QUIET),
                            );
                            ui.add(egui::Label::new(&a.text).wrap());
                            if a.truncated {
                                ui.label(egui::RichText::new("(cut at the answer size limit)").small().color(WARNING));
                            }
                            let grounded: Vec<_> = a.references.iter().filter(|r| r.grounded).collect();
                            let ungrounded: Vec<_> = a.references.iter().filter(|r| !r.grounded).collect();
                            if !grounded.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(egui::RichText::new("In the project:").small());
                                    for r in grounded {
                                        match r.device.filter(|_| e.revision == revision) {
                                            Some(d) => {
                                                if ui
                                                    .small_button(&r.text)
                                                    .on_hover_text("Show in the schematic")
                                                    .clicked()
                                                {
                                                    events.push(UiEvent::ShowInSchematic { device: d });
                                                }
                                                if ui.small_button("⌖").on_hover_text("Show on the layout").clicked()
                                                {
                                                    events.push(UiEvent::ShowOnLayout { device: d });
                                                }
                                            }
                                            None => {
                                                ui.label(egui::RichText::new(&r.text).small());
                                            }
                                        }
                                    }
                                });
                            }
                            if !ungrounded.is_empty() {
                                let names: Vec<&str> = ungrounded.iter().map(|r| r.text.as_str()).collect();
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Not found in the project data it read: {}",
                                        names.join(", ")
                                    ))
                                    .small()
                                    .color(WARNING),
                                );
                            }
                            egui::CollapsingHeader::new(format!("Project data read ({} queries)", a.evidence.len()))
                                .id_salt(("evidence", e.id))
                                .show(ui, |ui| {
                                    for ev in &a.evidence {
                                        let args = if ev.arguments.as_object().is_some_and(|o| o.is_empty()) {
                                            String::new()
                                        } else {
                                            ev.arguments.to_string()
                                        };
                                        let mut line = format!("{} {args}", ev.query);
                                        if ev.ok {
                                            line.push_str(&format!(" — {} chars", ev.chars));
                                            if ev.truncated {
                                                line.push_str(", truncated");
                                            }
                                            if ev.withheld > 0 {
                                                line.push_str(&format!(
                                                    ", {} confidential values withheld",
                                                    ev.withheld
                                                ));
                                            }
                                        } else if let Some(err) = &ev.error {
                                            line.push_str(&format!(" — failed: {err}"));
                                        }
                                        ui.label(egui::RichText::new(line).small().monospace());
                                    }
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Revision {}; {} turns; {} ms",
                                            a.revision, a.rounds, a.elapsed_ms
                                        ))
                                        .small()
                                        .color(QUIET),
                                    );
                                });
                            if !a.refusals.is_empty() {
                                egui::CollapsingHeader::new(format!("Refused ({})", a.refusals.len()))
                                    .id_salt(("refused", e.id))
                                    .show(ui, |ui| {
                                        for r in &a.refusals {
                                            ui.label(
                                                egui::RichText::new(format!("{}: {}", r.tool, r.reason))
                                                    .small()
                                                    .color(WARNING),
                                            );
                                        }
                                    });
                            }
                        }
                        EntryState::Failed(err) => {
                            ui.label(egui::RichText::new(err).color(ERROR));
                        }
                        EntryState::Stopped => {
                            ui.label(egui::RichText::new("Stopped.").color(QUIET));
                        }
                    }
                    ui.separator();
                }
            },
        );

        // Input and controls.
        let workspace = frame.workspace.is_some();
        let input_id = ui.scope_id().with("assistant-question");
        let shortcut = ui.memory(|m| m.has_focus(input_id))
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        ui.add(
            egui::TextEdit::multiline(&mut panel.input)
                .id(input_id)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("Ask about this project…"),
        );
        let mut status = None;
        ui.horizontal(|ui| {
            let can_send = panel.error.is_none()
                && !core.busy()
                && !panel.input.trim().is_empty()
                && !model.is_empty()
                && models.contains(&model)
                && !workspace;
            let send = ui.add_enabled(can_send, egui::Button::new("Send"));
            if send.clicked() || (can_send && shortcut) {
                let dir = self.session.dir().to_owned();
                let current_settings = panel
                    .path
                    .as_ref()
                    .and_then(|path| project_settings_path(path, &dir).ok())
                    .and_then(|path| Settings::load(&path).ok());
                if current_settings.as_ref() != Some(&panel.settings) {
                    panel.loaded = false;
                    core.clear();
                    panel.error =
                        Some("Assistant settings changed. Review the current settings before asking again.".into());
                    return;
                }
                let snapshot = Snapshot::new(dir, self.session.editor().project().clone(), revision, policy);
                match core.ask(snapshot, &model, &panel.input) {
                    Ok(()) => panel.input.clear(),
                    Err(e) => status = Some(e.to_string()),
                }
            }
            if ui.add_enabled(core.busy(), egui::Button::new("Stop")).clicked() {
                core.stop();
            }
            if ui.button("Clear").clicked() {
                core.clear();
            }
        });
        if workspace {
            ui.label(
                egui::RichText::new("Close the symbol or component editor to ask about the project.")
                    .small()
                    .color(QUIET),
            );
        }
        if let Some(s) = status {
            ui.label(egui::RichText::new(s).color(ERROR));
        }
        for e in events {
            self.send(e);
        }
    }
}
