//! Linked components in the configuration table (#22155): the rows of a linked design a
//! `component_configuration` cell can name, and the switch of the linked components when a row of
//! this design is put on it. The switch is Relink Source's own ([`take_design`]), so identities,
//! placements and joints are kept as a relink keeps them.

use solidcraft_doc::config::{Column, ConfigTable, LinkedRow, RowKey};

use super::*;
use crate::schema::config::SwitchedLink;

/// Whether a configuration column sets which configuration linked component `comp` shows.
pub(super) fn configured(doc: &Document, comp: u64) -> bool {
    doc.configs.columns.contains(&Column::ComponentConfiguration(comp))
}

pub(in crate::cmd) fn component_name(s: &Session, comp: u64) -> String {
    s.doc.components.iter().find(|c| c.id == comp).map_or_else(|| format!("component {comp}"), |c| c.name.clone())
}

/// The design file linked component `comp` shows, resolved, once it may be reached.
fn design_file(s: &Session, comp: u64) -> Result<PathBuf> {
    let own = own_path(s);
    let link = s.doc.design_link(comp).ok_or_else(|| EngineError::Other("it is not linked to a design".into()))?;
    if link.path.is_empty() {
        return Err(EngineError::Other("its design was never saved to a file, so it has no other configuration to read".into()));
    }
    link_refused(own.as_deref(), &link.path)?;
    let file = resolve(own.as_deref(), &link.path);
    // While another design opens, only the files that open lets it read.
    if READING.with(|reading| !reading.borrow().opening.is_empty()) && !may_read(&file) {
        return Err(EngineError::Other(format!("{} is in another folder, which is not read unasked; Update Links reads it", file.display())));
    }
    Ok(file)
}

/// The file this design is saved in; a scratch copy keeps it apart from the path it saves to.
fn own_path(s: &Session) -> Option<String> {
    s.path.clone().or_else(|| s.source_path.clone())
}

/// The configuration table of the design linked component `comp` shows, as its file has it now.
/// The error names the component.
pub(in crate::cmd) fn linked_table(s: &Session, comp: u64) -> Result<ConfigTable> {
    let read = || -> Result<ConfigTable> {
        let bytes = read_link_checked(&design_file(s, comp)?, own_path(s).as_deref())?;
        Ok(solidcraft_io::read_design(&bytes).map_err(|e| EngineError::Other(e.to_string()))?.configs)
    };
    read().map_err(|e| match e {
        EngineError::LinkCycle { .. } => e,
        _ => EngineError::Other(format!("{}: {e}", component_name(s, comp))),
    })
}

/// The configurations linked component `comp` can show, by name, as its design's file has them
/// now. Reads that file, so a window asks beside its own thread.
pub fn linked_configurations(s: &Session, comp: u64) -> Result<Vec<String>> {
    Ok(linked_table(s, comp)?.rows.iter().map(|row| row.name.clone()).collect())
}

fn linked_row(table: &ConfigTable, id: u64) -> Option<LinkedRow> {
    table.row(RowKey::Id(id)).map(|row| LinkedRow { id, identity: table.row_identity(id), name: row.name.clone() })
}

/// The cell for row `key` of the linked design's `table`.
pub(in crate::cmd) fn pick(table: &ConfigTable, key: RowKey<'_>) -> Option<LinkedRow> {
    linked_row(table, table.row(key)?.id)
}

/// `row` with the name its design's `table` gives it now, or why the design no longer has it: a
/// row deleted, or made again on the same id, is not the one that was picked.
pub(in crate::cmd) fn still_there(table: &ConfigTable, row: &LinkedRow) -> std::result::Result<LinkedRow, String> {
    match linked_row(table, row.id) {
        Some(now) if now == *row => Ok(now),
        found => {
            let why = if found.is_some() { "was replaced" } else { "was deleted from the linked design" };
            Err(format!("configuration `{}` {why}; pick another in the table", row.shown()))
        }
    }
}

/// Why each linked component's cell in row `id` can't be shown as its file is now, `<component>:
/// <why>` each. `tables` keeps what was read, for the next row.
pub(in crate::cmd) fn row_problems(
    s: &Session,
    id: u64,
    tables: &mut std::collections::BTreeMap<u64, std::result::Result<ConfigTable, String>>,
) -> Vec<String> {
    let Some(row) = s.doc.configs.row(RowKey::Id(id)) else { return Vec::new() };
    let mut out = Vec::new();
    for (column, cell) in s.doc.configs.columns.iter().zip(&row.cells) {
        let Column::ComponentConfiguration(comp) = column else { continue };
        let table = tables.entry(*comp).or_insert_with(|| linked_table(s, *comp).map_err(|e| e.to_string()));
        match (table, solidcraft_doc::config::linked_row_cell(cell)) {
            (Err(why), _) => out.push(why.clone()),
            (Ok(table), Ok(Some(row))) => {
                if let Err(why) = still_there(table, &row) {
                    out.push(format!("{}: {why}", component_name(s, *comp)));
                }
            }
            (Ok(_), Ok(None)) => {}
            (Ok(_), Err(e)) => out.push(format!("{}: {e}", component_name(s, *comp))),
        }
    }
    out
}

/// Show each linked component in the configuration row `key` of this design's table gives it.
/// Components that already show it are left alone, and their files not read. All or nothing is
/// the caller's: an error leaves the components before it switched.
pub(in crate::cmd) fn switch(s: &mut Session, key: RowKey<'_>, cmd: &str) -> Result<Vec<SwitchedLink>> {
    let change = s.doc.linked_rows_to_change(key).map_err(|e| bad(cmd, e.to_string()))?;
    if change.is_empty() {
        return Ok(Vec::new());
    }
    // A scratch copy has no path of its own, and the links are read as this design's.
    let held = s.path.clone();
    s.path = own_path(s);
    let switched = change.iter().map(|(comp, row)| switch_one(s, *comp, row.as_ref(), cmd)).collect();
    s.path = held;
    switched
}

fn switch_one(s: &mut Session, comp: u64, row: Option<&LinkedRow>, cmd: &str) -> Result<SwitchedLink> {
    let name = component_name(s, comp);
    let refused = |why: String| bad(cmd, format!("{name}: {why}"));
    let row = match row {
        Some(row) => {
            let table = linked_table(s, comp).map_err(|e| bad(cmd, e.to_string()))?;
            Some(still_there(&table, row).map_err(refused)?)
        }
        None => None,
    };
    let file = design_file(s, comp).map_err(|e| refused(e.to_string()))?;
    let link = s.doc.design_link(comp).cloned().ok_or_else(|| refused("it is not linked to a design".into()))?;
    let selected = row.as_ref().map(|row| SelectedConfiguration { row: Some(row.id), identity: row.identity, parameters: None });
    let selected = with_parameters(selected, &link.parameters);
    // The joints a flexible occurrence has from its design come and go with that design's own.
    let own: std::collections::BTreeSet<u64> =
        link.tree.iter().flat_map(|tree| tree.flexible.values()).flat_map(|joints| joints.values().copied()).collect();
    let before = RelinkRecords::of(s);
    let columns = s.doc.configs.columns.clone();
    let keep = tree::Keep::of(link.tree.as_ref());
    let (_, _, mut warnings, _) = take_design(s, comp, &link, &file, selected, keep, false, cmd).map_err(|e| match e {
        EngineError::BadParams { msg, .. } => refused(msg),
        other => other,
    })?;
    // Switching back would not bring these back, so the switch is refused rather than lose them.
    let (joints, links) = before.removed(s, &mut warnings);
    let mut lost: Vec<String> = joints.iter().filter(|j| !own.contains(&j.joint)).map(|j| format!("joint {}", j.name)).collect();
    lost.extend(
        links.iter().filter(|l| !(own.contains(&l.a) && own.contains(&l.b))).map(|l| format!("the motion link of {} and {}", l.a_name, l.b_name)),
    );
    lost.extend(columns.iter().filter(|c| !s.doc.configs.columns.contains(c)).map(|c| format!("the table's column {}", s.doc.config_key(c))));
    if !lost.is_empty() {
        let shown = row.as_ref().map_or_else(|| "its saved state".to_string(), |row| format!("configuration `{}`", row.shown()));
        return Err(refused(format!("{shown} doesn't have the parts these are on, and the switch would remove them: {}", lost.join(", "))));
    }
    Ok(SwitchedLink { component: comp, name, configuration: row.map(|row| row.name), warnings })
}

/// Give placement `occurrence` of a linked component a component of its own, linked to the same
/// design in the same configuration, so a configuration column can set it apart from the other
/// placements. Returns that component: the one it shows when it is the only placement.
pub(in crate::cmd) fn own_component(s: &mut Session, occurrence: u64, cmd: &str) -> Result<u64> {
    let comp = s.doc.occurrences.iter().find(|o| o.id == occurrence).map(|o| o.component);
    let comp = comp.ok_or_else(|| bad(cmd, format!("no occurrence {occurrence}")))?;
    let name = component_name(s, comp);
    let link = s.doc.design_link(comp).cloned().ok_or_else(|| bad(cmd, format!("{name} is not linked to a design")))?;
    if s.doc.occurrences.iter().filter(|o| o.component == comp).count() < 2 {
        return Ok(comp);
    }
    let file = design_file(s, comp).map_err(|e| bad(cmd, format!("{name}: {e}")))?;
    let mut keep = tree::Keep::of(link.tree.as_ref());
    if flexible_occurrences(s, comp).contains(&occurrence) {
        keep.flexible = Some(true);
    }
    let given = file.to_string_lossy().into_owned();
    let made = relink_placement(s, comp, &link, occurrence, &given, &file, selected_configuration(&link), keep, true)?;
    made["component"].as_u64().ok_or_else(|| bad(cmd, "the placement was not given a component of its own"))
}
