//! Named versions (#7733): the design as it was, kept under a name in its own file, to look at or
//! go back to. What a version holds, and how it is taken apart and read again, is
//! [`solidcraft_doc::design_versions`] and [`solidcraft_io::freeze_design`]; these commands decide
//! what is kept and what a restore leaves as it is.
//!
//! Restoring is a step Undo takes back, and first keeps the design as it was as a version of its
//! own, so nothing is lost either way. The list of versions itself is outside the undo history.

use std::sync::Arc;

use serde_json::Value;

use super::CommandSpec;
use crate::params::{bad, bool_};
use crate::schema::version::{
    VersionDeleteParams, VersionDeleted, VersionEntry, VersionListParams, VersionListResult, VersionRenameParams, VersionRenamed,
    VersionRestoreParams, VersionRestored, VersionSaveParams, VersionSaved,
};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Session, Snapshot};
use solidcraft_doc::Document;
use solidcraft_doc::design_versions::{DesignVersion, MAX_NAME_CHARS, MAX_NOTE_CHARS, MAX_PARTS, MAX_VERSIONS, held};

const SAVE_CONTRACT: TypedContract<VersionSaveParams> = TypedContract::new();
const RESTORE_CONTRACT: TypedContract<VersionRestoreParams> = TypedContract::new();
const RENAME_CONTRACT: TypedContract<VersionRenameParams> = TypedContract::new();
const DELETE_CONTRACT: TypedContract<VersionDeleteParams> = TypedContract::new();
const LIST_CONTRACT: TypedContract<VersionListParams> = TypedContract::new();

pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec::new("version.save", "Save Version", crate::checked!("version.save", save))
        .icon("checkpoint")
        .noundo()
        .doc_only()
        .any_part()
        .enabled(nothing_half_done)
        .contract(&SAVE_CONTRACT)
        .output(output_schema_for::<VersionSaved>)
        .params("name? (default: Version and the next number); note? → {version, count}: keeps the design as it is now under a name, in the design's own file (file.save writes it). Not an undo step"),
    CommandSpec::new("version.restore", "Restore Version", crate::checked!("version.restore", restore))
        .icon("restore")
        .noundo()
        .doc_only()
        .enabled(can_restore)
        .contract(&RESTORE_CONTRACT)
        .output(output_schema_for::<VersionRestored>)
        .params("version: name; keep_current?: bool (default true: the design as it is now becomes a version first, \"Before restoring …\", unless one already holds it) → {version, kept?, changed, warnings?}. The design keeps its name, file and versions. One undo step"),
    CommandSpec::new("version.rename", "Rename Version", crate::checked!("version.rename", rename))
        .icon("rename")
        .noundo()
        .doc_only()
        .any_part()
        .enabled(has_versions)
        .contract(&RENAME_CONTRACT)
        .output(output_schema_for::<VersionRenamed>)
        .params("version: name; name?; note? (empty removes it). Not an undo step"),
    CommandSpec::new("version.delete", "Delete Version", crate::checked!("version.delete", delete))
        .icon("delete")
        .noundo()
        .doc_only()
        .any_part()
        .enabled(has_versions)
        .contract(&DELETE_CONTRACT)
        .output(output_schema_for::<VersionDeleted>)
        .params("version: name. The design as it is now stays. Not an undo step: it can't be brought back"),
    CommandSpec::new("version.list", "List Versions", crate::checked!("version.list", list))
        .icon("list")
        .noundo()
        .read_only()
        .doc_only()
        .any_part()
        .contract(&LIST_CONTRACT)
        .output(output_schema_for::<VersionListResult>)
        .params("no parameters → versions: [{name, note?, made?}], oldest first; bytes: what they add to the file, about. Read-only"),
];

/// A version is a whole design: not one with a sketch, a form or a mode's work half done, which
/// its Cancel would still take back.
fn nothing_half_done(s: &Session) -> std::result::Result<(), String> {
    super::not_in_sketch(s)?;
    if s.active_sheet_sketch.is_some() {
        return Err("a sheet sketch is being edited: finish or cancel it first".into());
    }
    if s.forms_prototype.is_some() {
        return Err("a form is being edited: finish or cancel it first".into());
    }
    if s.mode_entry().is_some() {
        return Err("finish or cancel the open workspace mode first".into());
    }
    Ok(())
}

fn has_versions(s: &Session) -> std::result::Result<(), String> {
    if s.doc.design_versions.is_empty() { Err("the design has no named versions (version.save keeps one)".into()) } else { Ok(()) }
}

fn can_restore(s: &Session) -> std::result::Result<(), String> {
    has_versions(s)?;
    nothing_half_done(s)?;
    if s.open_drawing.is_some() { Err("close the drawing first: restoring a version brings back its drawings too".into()) } else { Ok(()) }
}

fn reply(cmd: &str, reply: impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(reply).map_err(|e| bad(cmd, e.to_string()))
}

fn index_of(s: &Session, name: &str, cmd: &str) -> Result<usize> {
    s.doc.design_versions.iter().position(|v| v.name == name).ok_or_else(|| bad(cmd, format!("no version `{name}`")))
}

fn named(s: &Session, p: &Value, cmd: &str) -> Result<usize> {
    let name = p.get("version").and_then(Value::as_str).ok_or_else(|| bad(cmd, "`version` must be a name"))?;
    index_of(s, name, cmd)
}

/// `name` when a version may have it: `at` is the version being renamed.
fn free_name(s: &Session, name: &str, at: Option<usize>, cmd: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
        return Err(bad(cmd, format!("`name` must be 1…{MAX_NAME_CHARS} characters")));
    }
    if s.doc.design_versions.iter().enumerate().any(|(i, v)| Some(i) != at && v.name == name) {
        return Err(bad(cmd, format!("another version is called `{name}`")));
    }
    Ok(name.to_string())
}

fn note(p: &Value, cmd: &str) -> Result<Option<String>> {
    let Some(note) = p.get("note").and_then(Value::as_str).map(str::trim) else { return Ok(None) };
    if note.chars().count() > MAX_NOTE_CHARS {
        return Err(bad(cmd, format!("`note` is longer than {MAX_NOTE_CHARS} characters")));
    }
    Ok(Some(note.to_string()))
}

/// The design as it is now, as a version without a name yet: with its hidden items, its links kept
/// as its file keeps them, and the bodies of its links, even when its file is saved without them.
fn frozen(s: &Session) -> Result<DesignVersion> {
    let made = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    Ok(DesignVersion { made, ..solidcraft_io::freeze_design(&s.design(), &s.doc.design_versions)? })
}

/// Put `version` at the end of the list, within what a design file holds.
fn keep(s: &mut Session, version: DesignVersion, cmd: &str) -> Result<()> {
    let mut versions = (*s.doc.design_versions).clone();
    versions.push(version);
    if versions.len() > MAX_VERSIONS || held(&versions).0 > MAX_PARTS {
        return Err(bad(cmd, "the design keeps as many versions as it can: delete some first"));
    }
    s.doc_mut().design_versions = Arc::new(versions);
    Ok(())
}

fn save(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "version.save";
    let name = match p.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) => free_name(s, name, None, cmd)?,
        None => (s.doc.design_versions.len() + 1..)
            .map(|k| format!("Version {k}"))
            .find(|name| s.doc.design_versions.iter().all(|v| v.name != *name))
            .unwrap_or_default(),
    };
    let note = note(p, cmd)?.unwrap_or_default();
    let version = DesignVersion { name: name.clone(), note, ..frozen(s)? };
    keep(s, version, cmd)?;
    reply(cmd, VersionSaved { version: name, count: s.doc.design_versions.len(), param_warnings: Vec::new() })
}

/// "Before restoring X", shortened to fit and numbered when it is taken.
fn before_restoring(s: &Session, name: &str) -> String {
    let short: String = name.chars().take(MAX_NAME_CHARS / 2).collect();
    let base = format!("Before restoring {short}");
    let taken = |name: &str| s.doc.design_versions.iter().any(|v| v.name == name);
    if !taken(&base) {
        return base;
    }
    (2..).map(|k| format!("{base} ({k})")).find(|name| !taken(name)).unwrap_or(base)
}

fn restore(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "version.restore";
    let at = named(s, p, cmd)?;
    let Some(version) = s.doc.design_versions.get(at).cloned() else { return Err(bad(cmd, "no such version")) };
    let mut next = version_design(&version, s.path.as_deref())?;
    let warnings = std::mem::take(&mut next.load_warnings);
    let now = frozen(s);
    if now.as_ref().is_ok_and(|now| now.same_design(&version)) {
        return reply(cmd, VersionRestored { version: version.name, kept: None, changed: false, warnings, param_warnings: Vec::new() });
    }
    let step = Snapshot { whole: true, ..Snapshot::of(s, "Restore Version") };
    let kept = if bool_(p, "keep_current") == Some(false) {
        None
    } else {
        let now = now
            .map_err(|e| bad(cmd, format!("the design as it is now can't be kept as a version ({e}): give keep_current false to restore anyway")))?;
        if s.doc.design_versions.iter().any(|v| v.same_design(&now)) {
            None
        } else {
            let name = before_restoring(s, &version.name);
            keep(s, DesignVersion { name: name.clone(), ..now }, cmd)?;
            Some(name)
        }
    };
    if solidcraft_doc::progress::cancelled() {
        return Err(EngineError::Cancelled(cmd.into()));
    }
    s.take_whole_design(next);
    // The steps that could be redone, a drawing's too, are of the design this one replaces.
    s.undo.push(step);
    s.trim_undo_history();
    s.redo.clear();
    reply(cmd, VersionRestored { version: version.name, kept, changed: true, warnings, param_warnings: Vec::new() })
}

/// The design `version` holds, its links found from `path`, the file of the design it is of.
fn version_design(version: &DesignVersion, path: Option<&str>) -> Result<Document> {
    let mut design =
        solidcraft_io::thaw_design(version).map_err(|e| EngineError::Other(format!("the version `{}` can't be read: {e}", version.name)))?;
    super::design_link::located(&mut design, path);
    Ok(design)
}

fn rename(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "version.rename";
    let at = named(s, p, cmd)?;
    let name = p.get("name").and_then(Value::as_str).map(|name| free_name(s, name, Some(at), cmd)).transpose()?;
    let note = note(p, cmd)?;
    if name.is_none() && note.is_none() {
        return Err(bad(cmd, "give a new `name`, a new `note`, or both"));
    }
    let mut now = String::new();
    if let Some(version) = Arc::make_mut(&mut s.doc_mut().design_versions).get_mut(at) {
        if let Some(name) = name {
            version.name = name;
        }
        if let Some(note) = note {
            version.note = note;
        }
        now.clone_from(&version.name);
    }
    reply(cmd, VersionRenamed { version: now, param_warnings: Vec::new() })
}

fn delete(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "version.delete";
    let at = named(s, p, cmd)?;
    let gone = Arc::make_mut(&mut s.doc_mut().design_versions).remove(at);
    reply(cmd, VersionDeleted { deleted: gone.name, param_warnings: Vec::new() })
}

fn list(s: &mut Session, _p: &Value) -> Result<Value> {
    let versions = s
        .doc
        .design_versions
        .iter()
        .map(|v| VersionEntry { name: v.name.clone(), note: v.note.clone(), made: (v.made > 0).then(|| crate::crash::utc(v.made)) })
        .collect();
    reply("version.list", VersionListResult { versions, bytes: held(&s.doc.design_versions).1, param_warnings: Vec::new() })
}

/// The version `name` of `design`, whose file is `path`, as a design of its own with no versions,
/// to look at beside this one. The caller opens it ([`Session::opened_at`], with no file).
pub fn version_copy(design: &Document, path: Option<&str>, name: &str) -> Result<Document> {
    let Some(version) = design.design_versions.iter().find(|v| v.name == name) else {
        return Err(EngineError::Other(format!("no version `{name}`")));
    };
    let mut copy = version_design(version, path)?;
    copy.name = format!("{} ({})", copy.name, version.name);
    Ok(copy)
}

impl Session {
    /// Put `next`, an earlier state of this design read back whole, in place of the design. Its
    /// name, versions and review pictures stay, and so do the ids given out since, which are never
    /// given again. The caller keeps the undo step; `execute` evaluates the design.
    fn take_whole_design(&mut self, mut next: Document) {
        next.name.clone_from(&self.doc.name);
        next.design_versions = self.doc.design_versions.clone();
        next.markup_images.clone_from(&self.doc.markup_images);
        next.next_id = next.next_id.max(self.doc.next_id);
        // The session keeps these; the file's copy carries them (`Session::opened_at`).
        self.visibility = std::mem::take(&mut next.visibility);
        next.linked_bodies_left_out = false;
        drop(super::realign_imports(&mut next));
        if self.active_component != 0 && !next.components.iter().any(|c| c.id == self.active_component) {
            self.active_component = 0;
        }
        self.active_occurrence_path = None;
        self.pending_moves = Default::default();
        self.pending_move_records.clear();
        self.pending_joint_bases = Default::default();
        self.last_capture_state = None;
        self.exploded = Default::default();
        self.config_baseline = None;
        self.study_model_baseline = None;
        self.row_models.clear();
        self.clear_selection();
        self.doc_generation = self.doc_generation.wrapping_add(1);
        self.doc = Arc::new(next);
    }
}
