//! Named versions of a design (#7733): the design as it was when the user kept it, under a name,
//! inside the design's own file, to look at or go back to later.
//!
//! A version is the container a save would have written then, taken apart: a list of the
//! container's parts, each held by its content. Parts with the same content are kept once, so an
//! imported STEP file that ten versions share is in the file once, and a version costs about what
//! changed since the one before. A version is read back by the same reader as a file, so one kept
//! by an older release is brought up to date as an older file is.
//!
//! Versions stand outside the undo history, as drawings' own steps do: undoing an edit never
//! loses a version kept since ([`with_versions_of`]).
use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::blob::Blob;
use crate::document::DesignPart;
use crate::{DocError, Document, Result};

/// The most versions a design keeps.
pub const MAX_VERSIONS: usize = 256;
/// The most different parts all of a design's versions may hold together: a design file holds
/// 10,000 parts in all, and the design itself needs its share.
pub const MAX_PARTS: usize = 4096;
/// The longest version name, in characters.
pub const MAX_NAME_CHARS: usize = 128;
/// The longest note, in characters.
pub const MAX_NOTE_CHARS: usize = 4000;

/// A named version of a design.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DesignVersion {
    /// Its name: no other version of the design has it.
    pub name: String,
    /// What the user wrote about it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// When it was kept, in seconds since 1970 (UTC); 0 when the clock could not be read.
    #[serde(default)]
    pub made: u64,
    /// The design's id counter then. Kept beside the parts, which are written without it, so two
    /// versions of the same model are the same parts however many ids were given out in between.
    #[serde(default)]
    pub next_id: u64,
    /// The parts of its container, by name (`document.json`, `drawings/…`).
    #[serde(default)]
    pub parts: BTreeMap<String, VersionPart>,
}

/// One part of a version: which part of the design's file holds its content, and the content.
/// Saved as the name alone; the file's reader fills in the bytes.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct VersionPart {
    /// `blobs/<sha256>.<extension>`, the SHA-256 being that of `bytes`.
    pub blob: String,
    pub bytes: Blob,
}

impl From<String> for VersionPart {
    fn from(blob: String) -> Self {
        Self { blob, bytes: Blob::default() }
    }
}

impl From<VersionPart> for String {
    fn from(part: VersionPart) -> Self {
        part.blob
    }
}

/// The name says what the bytes are, so parts are compared by it: comparing two designs never
/// reads through the versions they keep.
impl PartialEq for VersionPart {
    fn eq(&self, other: &Self) -> bool {
        self.blob == other.blob
    }
}

impl DesignVersion {
    /// Whether both hold the same design, whatever they are called and whenever they were kept.
    pub fn same_design(&self, other: &Self) -> bool {
        self.parts == other.parts
    }
}

/// How many different parts `versions` hold together, and their size in bytes as kept.
pub fn held(versions: &[DesignVersion]) -> (usize, u64) {
    let parts: BTreeMap<&str, u64> =
        versions.iter().flat_map(|v| v.parts.values()).map(|part| (part.blob.as_str(), part.bytes.len() as u64)).collect();
    (parts.len(), parts.values().fold(0, |sum, bytes| sum.saturating_add(*bytes)))
}

/// `then`, an earlier state of the design `now` (an undo step), keeping the versions `now` has.
/// `now` itself when they differ in nothing else, so going back to it evaluates nothing.
pub fn with_versions_of(now: &Arc<Document>, mut then: Arc<Document>) -> Arc<Document> {
    if now.design_versions == then.design_versions {
        return then;
    }
    if now.same_apart_from(&then, &[DesignPart::Versions]) {
        return now.clone();
    }
    Arc::make_mut(&mut then).design_versions = now.design_versions.clone();
    then
}

impl Document {
    /// Only the versions the design keeps changed: nothing to evaluate or draw again.
    pub fn differs_only_in_versions(&self, previous: &Document) -> bool {
        self.design_versions != previous.design_versions && self.same_apart_from(previous, &[DesignPart::Versions])
    }
}

/// The checks of a design being read.
pub(crate) fn check(versions: &[DesignVersion]) -> Result<()> {
    if versions.len() > MAX_VERSIONS {
        return Err(DocError::Invalid("document too large".into()));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn version(name: &str, content: &[u8]) -> DesignVersion {
        let bytes = Blob::from(content);
        let blob = crate::blob::part_name(&bytes, "part");
        DesignVersion { name: name.into(), parts: [("document.json".to_string(), VersionPart { blob, bytes })].into(), ..Default::default() }
    }

    #[test]
    fn a_version_is_saved_by_the_names_of_its_parts_and_shared_parts_count_once() {
        let (a, b, c) = (version("A", b"one"), version("B", b"one"), version("C", b"three"));
        let text = serde_json::to_string(&a).unwrap();
        assert!(text.contains(&a.parts["document.json"].blob) && !text.contains("bytes"), "{text}");
        let read: DesignVersion = serde_json::from_str(&text).unwrap();
        assert_eq!(read, a, "parts are compared by name");
        assert!(read.parts["document.json"].bytes.is_empty(), "the file's reader gives the bytes");
        assert!(a.same_design(&b) && !a.same_design(&c));
        assert_eq!(held(&[a, b, c]), (2, 8));
    }

    #[test]
    fn an_earlier_state_keeps_the_versions_kept_since() {
        let then = Arc::new(Document::new("Part"));
        let mut now = then.clone();
        Arc::make_mut(&mut now).design_versions = Arc::new(vec![version("A", b"one")]);
        assert!(now.differs_only_in_versions(&then) && *now != *then);
        assert!(Arc::ptr_eq(&with_versions_of(&now, then.clone()), &now), "nothing else changed");
        Arc::make_mut(&mut now).name = "Renamed".into();
        let back = with_versions_of(&now, then.clone());
        assert_eq!((back.name.as_str(), back.design_versions.len()), ("Part", 1));
        assert!(!now.differs_only_in_versions(&then));
    }

    #[test]
    fn a_file_with_too_many_versions_is_refused() {
        let mut doc = Document::new("Part");
        doc.design_versions = Arc::new(vec![DesignVersion::default(); MAX_VERSIONS + 1]);
        assert!(Document::from_json(&doc.to_json()).is_err());
        doc.design_versions = Arc::new(vec![DesignVersion::default(); MAX_VERSIONS]);
        assert_eq!(Document::from_json(&doc.to_json()).unwrap().design_versions.len(), MAX_VERSIONS);
    }
}
