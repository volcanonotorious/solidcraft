//! Contracts and result types for the named version commands in `cmd/version.rs` (#7733): the
//! design as it was, kept under a name in its own file.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Keep the design as it is now as a named version, in the design itself: saving the design saves
/// its versions. Not an undo step: undoing earlier edits never removes a version.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct VersionSaveParams {
    /// The name, at most 128 characters once surrounding spaces are cut; no other version may have
    /// it. Default: "Version" and the next number.
    #[serde(default)]
    pub name: Option<String>,
    /// What to remember about it, at most 4000 characters.
    #[serde(default)]
    pub note: Option<String>,
}

/// What `version.save` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct VersionSaved {
    /// The name it was kept under.
    pub version: String,
    /// How many versions the design keeps now.
    pub count: usize,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Bring the design back to a named version. One undo step. The design keeps its name, its file
/// and all its versions, those made after this one too.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct VersionRestoreParams {
    /// The version, by name.
    pub version: String,
    /// Keep the design as it is now as a version of its own first ("Before restoring …"), unless
    /// a version already holds it. Default: true.
    #[serde(default)]
    pub keep_current: Option<bool>,
}

/// What `version.restore` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct VersionRestored {
    /// The version the design is at now.
    pub version: String,
    /// The version made of the design as it was before; left out when none was needed or asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
    /// False when the design already was as the version has it, and nothing changed.
    pub changed: bool,
    /// What could not be read of the version as it was.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Change a version's name or note; the design it holds stays as it was. Not an undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct VersionRenameParams {
    /// The version, by name.
    pub version: String,
    /// The new name, 1 to 128 characters once surrounding spaces are cut; no other version may
    /// have it. Default: its name stays.
    #[serde(default)]
    pub name: Option<String>,
    /// The new note, at most 4000 characters; empty removes it. Default: its note stays.
    #[serde(default)]
    pub note: Option<String>,
}

/// What `version.rename` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct VersionRenamed {
    /// Its name now.
    pub version: String,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// Delete a version. The design as it is now does not change. Not an undo step: a deleted version
/// can't be brought back, except from a copy of the file that has it.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct VersionDeleteParams {
    /// The version, by name.
    pub version: String,
}

/// What `version.delete` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct VersionDeleted {
    /// The name of the version that is gone.
    pub deleted: String,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// `version.list` takes no parameters.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct VersionListParams {}

/// A version, as `version.list` gives it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct VersionEntry {
    pub name: String,
    /// What was written about it; left out when nothing was.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// When it was made, UTC (`2026-10-12T14:03:22Z`); left out when that is not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<String>,
}

/// What `version.list` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct VersionListResult {
    /// The design's versions, oldest first.
    pub versions: Vec<VersionEntry>,
    /// How much the versions add to the design's memory and, about, to its file, in bytes. Content
    /// that several share counts once.
    pub bytes: u64,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}
