//! Linked-component columns (#22155): which row of its own design's configuration table a linked
//! component shows in each row of this one.

use serde::{Deserialize, Serialize};

use super::{Column, RowKey};
use crate::{DesignLink, DocError, Document, Result};

/// A row of a linked design's table, as a cell keeps it: by its id and creation identity, as the
/// link itself does ([`DesignLink::configuration`]), so renaming the row keeps the choice and a row
/// made later never takes it over. The name is only to show, as it was when the row was picked.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LinkedRow {
    #[serde(rename = "row")]
    pub id: u64,
    /// Absent for a row made before rows had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<u64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

/// The same row, whatever it was called when each was picked.
impl PartialEq for LinkedRow {
    fn eq(&self, other: &Self) -> bool {
        (self.id, self.identity) == (other.id, other.identity)
    }
}

impl LinkedRow {
    /// The row `link` shows; `None` while it follows its design's saved state.
    fn of(link: &DesignLink) -> Option<Self> {
        link.configuration.map(|id| LinkedRow { id, identity: link.configuration_identity, name: String::new() })
    }

    /// What to show for the row: its name, or its id while that is not known.
    pub fn shown(&self) -> String {
        if self.name.is_empty() { format!("#{}", self.id) } else { self.name.clone() }
    }
}

/// Read a linked-component cell: `None` for an empty one, the linked design's saved state.
pub fn linked_row_cell(value: &str) -> Result<Option<LinkedRow>> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str(value)
        .map(Some)
        .map_err(|_| DocError::Invalid("a linked component's configuration cell must hold a row of its design".into()))
}

/// The cell that keeps `row` ([`linked_row_cell`] reads it back).
pub fn linked_row_text(row: Option<&LinkedRow>) -> String {
    row.and_then(|row| serde_json::to_string(row).ok()).unwrap_or_default()
}

impl Document {
    /// The link of component `id` when it shows a design, the only kind with configurations.
    pub fn design_link(&self, id: u64) -> Option<&DesignLink> {
        self.links.get(&id).filter(|link| link.is_design())
    }

    /// The cell for the row linked component `id` shows now, with the name another cell of its
    /// column has for that row: the link keeps none.
    pub(super) fn linked_row_current(&self, id: u64) -> Option<String> {
        let mut row = LinkedRow::of(self.design_link(id)?);
        if let Some(row) = &mut row
            && let Some(index) = self.configs.columns.iter().position(|c| *c == Column::ComponentConfiguration(id))
            && let Some(known) =
                self.configs.rows.iter().filter_map(|r| linked_row_cell(r.cells.get(index)?).ok().flatten()).find(|known| known == row)
        {
            row.name = known.name;
        }
        Some(linked_row_text(row.as_ref()))
    }

    /// Whether linked component `id` shows the row its cell `value` names.
    pub(super) fn linked_row_matches(&self, id: u64, value: &str) -> bool {
        self.design_link(id).is_some_and(|link| linked_row_cell(value).is_ok_and(|row| row == LinkedRow::of(link)))
    }

    /// The linked components that row `key` shows in another configuration of their design than
    /// they have now, with the row of it each takes. Applying a row to the document alone doesn't
    /// change them: their bodies are in the linked file, which the engine reads.
    pub fn linked_rows_to_change(&self, key: RowKey<'_>) -> Result<Vec<(u64, Option<LinkedRow>)>> {
        let Some(row) = self.configs.row(key) else { return Ok(Vec::new()) };
        let mut change = Vec::new();
        for (column, cell) in self.configs.columns.iter().zip(&row.cells) {
            if let Column::ComponentConfiguration(id) = column
                && !self.linked_row_matches(*id, cell)
            {
                change.push((*id, linked_row_cell(cell)?));
            }
        }
        Ok(change)
    }

    /// Drop the columns of components that no longer show a linked design, with their cells.
    /// Returns the components.
    pub fn remove_unlinked_configuration_columns(&mut self) -> Vec<u64> {
        let gone = |c: &Column| match c {
            Column::ComponentConfiguration(id) if self.design_link(*id).is_none() => Some(*id),
            _ => None,
        };
        let removed: Vec<u64> = self.configs.columns.iter().filter_map(gone).collect();
        let keep: Vec<bool> = self.configs.columns.iter().map(|c| gone(c).is_none()).collect();
        self.retain_configuration_columns(&keep);
        removed
    }
}
