//! Linked components in the Configurations table (#22155): their columns' names, and the rows of
//! each one's own design to pick from. Those rows are in the linked files, so they are read beside
//! the window, as the Browser reads the links' badges.
use crate::{SolveApp, ui_kit};
use serde_json::{Value, json};
use solidcraft_engine::Session;
use solidcraft_engine::doc::Document;
use solidcraft_engine::doc::config::Column;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

/// The kind of column that sets a linked component's configuration ([`super::column_parts`]).
pub(super) const KIND: &str = "component_configuration";

/// Each linked component's configurations, or why its design can't be read.
type Names = BTreeMap<u64, Result<Vec<String>, String>>;

/// The configurations each linked component in the table can show, as last read.
#[derive(Clone, Debug, Default)]
pub(super) struct LinkedRows {
    /// The design's own file and the table's linked files, by component, that were asked for.
    asked: Option<(Option<String>, BTreeMap<u64, String>)>,
    answer: Option<Arc<OnceLock<Names>>>,
    shown: Names,
}

impl LinkedRows {
    /// Once a frame: take what was read, and read again when the table's linked files change or
    /// the window comes back to the front, as another program may have saved one of them.
    pub(super) fn refresh(&mut self, app: &SolveApp, ctx: &egui::Context) {
        let doc = &app.session.doc;
        let files: BTreeMap<u64, String> = doc.configs.columns.iter().filter_map(|column| linked_file(doc, column)).collect();
        if files.is_empty() {
            *self = Self::default();
            return;
        }
        if let Some(names) = self.answer.as_ref().and_then(|answer| answer.get()) {
            self.shown = names.clone();
            self.answer = None;
        }
        let asked = Some((app.session.path.clone(), files));
        let back = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true))));
        if self.asked != asked || (back && self.answer.is_none()) {
            let components = asked.iter().flat_map(|(_, files)| files.keys().copied()).collect();
            self.asked = asked;
            self.answer = Some(read_beside(app.session.scratch_for_links(), components));
        }
        if self.answer.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    /// The menu of a cell in the column of `component`: its design's saved state, then each of its
    /// configurations. Returns the text the picked one's cell takes.
    pub(super) fn menu(&self, ui: &mut egui::Ui, component: &str) -> Option<String> {
        let mut choice = None;
        if ui_kit::button(ui, tr!("insert_design.saved_state"), ui_kit::Button::Normal).clicked() {
            choice = Some(String::new());
        }
        match component.parse::<u64>().ok().and_then(|id| self.shown.get(&id)) {
            None => {
                ui_kit::text(ui, tr!("insert_design.configuration_loading"), ui_kit::Text::Note("linked_configurations"));
            }
            Some(Err(why)) => {
                ui_kit::text(ui, why, ui_kit::Text::Error("linked_configurations"));
            }
            Some(Ok(names)) if names.is_empty() => {
                ui_kit::text(ui, tr!("insert_design.no_saved_configurations"), ui_kit::Text::Note("linked_configurations"));
            }
            Some(Ok(names)) => {
                // A catalogue part can have hundreds.
                egui::ScrollArea::vertical().max_height(solidcraft_theme::Tokens::get().space_24 * 12.0).show(ui, |ui| {
                    for name in names {
                        if ui_kit::button(ui, name, ui_kit::Button::Normal).clicked() {
                            choice = Some(name.clone());
                        }
                    }
                });
            }
        }
        if choice.is_some() {
            ui.close();
        }
        choice
    }
}

/// The component of a linked-component column and the file it is linked to.
fn linked_file(doc: &Document, column: &Column) -> Option<(u64, String)> {
    let Column::ComponentConfiguration(id) = column else { return None };
    Some((*id, doc.design_link(*id)?.path.clone()))
}

fn read(copy: &Session, components: Vec<u64>) -> Names {
    components.into_iter().map(|id| (id, solidcraft_engine::cmd::linked_configurations(copy, id).map_err(|e| e.to_string()))).collect()
}

#[cfg(not(target_arch = "wasm32"))]
fn read_beside(copy: Session, components: Vec<u64>) -> Arc<OnceLock<Names>> {
    let answer = Arc::new(OnceLock::new());
    let (to, failed) = (answer.clone(), components.clone());
    let spawned = std::thread::Builder::new().name("linked-configurations".into()).spawn(move || {
        let _ = to.set(read(&copy, components));
    });
    if let Err(e) = spawned {
        let _ = answer.set(failed.into_iter().map(|id| (id, Err(e.to_string()))).collect());
    }
    answer
}

/// No threads on the web, where the files are in memory.
#[cfg(target_arch = "wasm32")]
fn read_beside(copy: Session, components: Vec<u64>) -> Arc<OnceLock<Names>> {
    Arc::new(OnceLock::from(read(&copy, components)))
}

/// A label for each component linked to a design that no other one has. A placement set apart has
/// a component of its own with the first one's name, so it is called by its placement.
pub(super) fn labels(doc: &Document, occurrences: &BTreeMap<u64, String>) -> BTreeMap<u64, String> {
    let mut counts = BTreeMap::<&str, usize>::new();
    for component in &doc.components {
        *counts.entry(component.name.as_str()).or_default() += 1;
    }
    let label = |component: &solidcraft_engine::doc::Component| {
        if counts.get(component.name.as_str()).copied().unwrap_or(0) < 2 {
            return component.name.clone();
        }
        let mut placed = doc.occurrences.iter().filter(|o| o.component == component.id);
        match (placed.next().and_then(|o| occurrences.get(&o.id)), placed.next()) {
            (Some(only), None) => only.clone(),
            _ => format!("{} (#{})", component.name, component.id),
        }
    };
    doc.components.iter().filter(|c| doc.design_link(c.id).is_some()).map(|c| (c.id, label(c))).collect()
}

/// The heading of the column of linked component `component` (its id, as the column key has it).
pub(super) fn header(tb: &super::Table, component: &str) -> String {
    let label = component.parse::<u64>().ok().and_then(|id| tb.linked_names.get(&id)).map_or(component, String::as_str);
    tr!("config.component_configuration", name = label)
}

/// What Add Column offers for linked components: each one without a column yet, and each
/// placement of one that has several, which then gets a configuration apart from the others.
pub(super) fn column_choices(doc: &Document, tb: &super::Table) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for (&id, name) in &tb.linked_names {
        // A design never saved to a file has nothing to read other configurations from.
        if doc.design_link(id).is_none_or(|link| link.path.is_empty()) {
            continue;
        }
        if !doc.configs.columns.contains(&Column::ComponentConfiguration(id)) {
            out.push((tr!("config.add_component_configuration", name = name), json!({"component_configuration": id})));
        }
        let placed: Vec<u64> = doc.occurrences.iter().filter(|o| o.component == id).map(|o| o.id).collect();
        if placed.len() < 2 {
            continue;
        }
        for occurrence in placed {
            if let Some(name) = tb.occurrence_names.get(&occurrence) {
                out.push((tr!("config.add_occurrence_configuration", name = name), json!({"occurrence_configuration": occurrence})));
            }
        }
    }
    out
}
