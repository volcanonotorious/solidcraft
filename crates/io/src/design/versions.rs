//! Named versions in a design's container (#7733, [`solidcraft_doc::design_versions`]): the
//! design taken apart into parts to keep, the parts written and read as blobs beside the design's
//! own, and a version put together and read again.
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Seek, Write};
use std::sync::Arc;

use solidcraft_doc::Document;
use solidcraft_doc::blob::Blob;
use solidcraft_doc::design_versions::{DesignVersion, VersionPart};

use super::{
    ContainerContents, DesignCompression, IoError, PackageReader, PackageWriter, Result, blob_reusing, invalid, part_limit, write_container,
};

/// The extension of a part kept for versions alone (`document.json`, a drawing's record): its
/// content deflated, so that a design holding many versions stays small in memory and a save
/// copies them as they are. A part the design's own blobs may share keeps its own name instead.
const OWN: &str = "part";

/// The design `doc` as a version keeps it: the parts of the container a save writes, without the
/// caches. Content `kept` versions already hold is shared with them. Versions are not kept in one
/// another, nor are review pictures, which belong to the comments on the design. The name, note
/// and time are the caller's.
pub fn freeze_design(doc: &Document, kept: &[DesignVersion]) -> Result<DesignVersion> {
    let mut design = doc.clone();
    design.design_versions = Arc::default();
    design.markup_images.clear();
    design.next_id = 0;
    let bytes = write_container(&design, DesignCompression::Fast, None, None, None, usize::MAX, ContainerContents::Design, None)?;
    let known: BTreeMap<&str, &Blob> = kept.iter().flat_map(|v| v.parts.values()).map(|part| (part.blob.as_str(), &part.bytes)).collect();
    let mut reader = PackageReader(super::Reader::new(Cursor::new(bytes.as_slice()), super::WRITTEN_LIMITS)?);
    let mut parts = BTreeMap::new();
    for name in reader.part_names() {
        if name.starts_with("cache/") {
            continue;
        }
        let content = reader.limited_part(&name, usize::MAX)?;
        let part = if blob_extension(&name).is_some() {
            VersionPart { blob: name.clone(), bytes: known.get(name.as_str()).map_or_else(|| content.into(), |held| (*held).clone()) }
        } else {
            let bytes = Blob::from(deflate(&content)?);
            let blob = solidcraft_doc::blob::part_name(&bytes, OWN);
            let bytes = known.get(blob.as_str()).map_or(bytes, |held| (*held).clone());
            VersionPart { blob, bytes }
        };
        parts.insert(name, part);
    }
    let version = DesignVersion { next_id: doc.next_id, parts, ..Default::default() };
    // Read back as a save is: a version that could not be opened again is no version.
    thaw_design(&version).map_err(|e| IoError::Invalid(format!("this design would not open again, so no version was kept: {e}")))?;
    Ok(version)
}

/// The design a version keeps, read as its file would be: brought up to date when an older
/// release kept it.
pub fn thaw_design(version: &DesignVersion) -> Result<Document> {
    let mut writer = PackageWriter::new();
    for (name, part) in &version.parts {
        if name.starts_with("blobs/") {
            writer.part(name, &part.bytes, false)?;
        } else {
            writer.part(name, &inflate(&part.bytes, part_limit(name).max(super::max_expanded()))?, false)?;
        }
    }
    let bytes = writer.finish()?;
    let mut doc = crate::limits::reading_back(|| super::read(&bytes))?;
    doc.design_versions = Arc::default();
    doc.next_id = doc.next_id.max(version.next_id);
    Ok(doc)
}

/// Write the content of the versions `doc` keeps, each once, copied from `reuse` where that holds
/// it already.
pub(super) fn write(writer: &mut PackageWriter, mut reuse: Option<&mut PackageReader<Cursor<&[u8]>>>, doc: &Document) -> Result<()> {
    let parts: BTreeMap<&str, &Blob> =
        doc.design_versions.iter().flat_map(|v| v.parts.values()).map(|part| (part.blob.as_str(), &part.bytes)).collect();
    for (name, bytes) in parts {
        let extension = blob_extension(name).ok_or_else(|| invalid(format!("a named version's part is called `{name}`")))?;
        let written = blob_reusing(writer, reuse.as_deref_mut(), bytes, extension, shrinks(extension))?;
        if written.as_str() != Some(name) {
            return Err(invalid("a named version's content is missing"));
        }
    }
    Ok(())
}

/// Give the versions `doc` names their content from its container. A version with a part that is
/// missing or damaged can't be restored: it is left out, a warning says so, and the design opens.
pub(super) fn hydrate<R: Read + Seek>(doc: &mut Document, reader: &mut PackageReader<R>) {
    if doc.design_versions.is_empty() {
        return;
    }
    let mut read: BTreeMap<String, Option<Blob>> = BTreeMap::new();
    let versions = Arc::make_mut(&mut doc.design_versions);
    let mut lost = Vec::new();
    versions.retain_mut(|version| {
        let whole = version.parts.contains_key("document.json")
            && version.parts.values_mut().all(|part| {
                let held = read.entry(part.blob.clone()).or_insert_with(|| content(reader, &part.blob));
                held.as_ref().is_some_and(|bytes| {
                    part.bytes = bytes.clone();
                    true
                })
            });
        if !whole {
            lost.push(version.name.clone());
        }
        whole
    });
    warn(doc, lost);
}

/// A plain JSON design holds no content for the versions it names, so it has none.
pub(crate) fn without_content(doc: &mut Document) {
    if !doc.design_versions.is_empty() {
        let lost = doc.design_versions.iter().map(|v| v.name.clone()).collect();
        doc.design_versions = Arc::default();
        warn(doc, lost);
    }
}

fn warn(doc: &mut Document, lost: Vec<String>) {
    for name in lost {
        doc.load_warnings.push(format!("The version `{name}` is damaged and was left out"));
    }
}

/// The part `name`, when it is a blob and holds what its name says.
fn content<R: Read + Seek>(reader: &mut PackageReader<R>, name: &str) -> Option<Blob> {
    let extension = blob_extension(name)?;
    let bytes = Blob::from(reader.limited_part(name, part_limit(name)).ok()?);
    (solidcraft_doc::blob::part_name(&bytes, extension) == name).then_some(bytes)
}

/// The extension of a blob's name, `blobs/<sha256>.<extension>`; `None` for any other name.
fn blob_extension(name: &str) -> Option<&str> {
    let (digest, extension) = name.strip_prefix("blobs/")?.split_once('.')?;
    (digest.len() == 64
        && digest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && !extension.is_empty()
        && extension.bytes().all(|b| b.is_ascii_alphanumeric()))
    .then_some(extension)
}

/// Whether a blob is worth deflating: pictures and a version's own parts are packed already.
fn shrinks(extension: &str) -> bool {
    matches!(extension, "step" | "records" | "mesh" | "points" | "complex")
}

fn deflate(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes).and_then(|()| encoder.finish()).map_err(invalid)
}

/// At most `limit` bytes: a small part can't fill the memory.
fn inflate(bytes: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut content = Vec::new();
    let mut decoder = flate2::read::DeflateDecoder::new(bytes).take((limit as u64).saturating_add(1));
    decoder.read_to_end(&mut content).map_err(invalid)?;
    if content.len() > limit {
        return Err(invalid("a named version's part is too large"));
    }
    Ok(content)
}

#[cfg(test)]
#[path = "versions_tests.rs"]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
