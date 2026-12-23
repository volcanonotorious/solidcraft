//! Named versions in a design file (#7733).
use super::*;
use crate::{read_design, write_design_container, write_design_container_reusing};

/// A design holding a picture of `picture`'s bytes, called `name`.
fn design(name: &str, picture: &[u8]) -> Document {
    let mut doc = Document::new(name);
    doc.canvases.push(solidcraft_doc::canvas::Canvas {
        id: solidcraft_doc::ids::ObjectId::numbered(1),
        name: "Photo".into(),
        format: "png".into(),
        data: picture.into(),
        pixels: [1, 1],
        orientation: 1,
        plane: solidcraft_doc::PlaneRef::Origin { name: "XY".into() },
        center: cad_values::Vec2::new(0.0, 0.0),
        width: 10.0,
        height: None,
        angle: 0.0,
        opacity: 0.5,
        flip: false,
        visible: true,
        locked: false,
        component: 0,
        anchor: None,
    });
    doc
}

fn kept(doc: &Document, name: &str, versions: &[DesignVersion]) -> DesignVersion {
    DesignVersion { name: name.into(), made: 1_800_000_000, ..freeze_design(doc, versions).unwrap() }
}

/// The names of the blobs a container holds.
fn blobs(bytes: &[u8]) -> Vec<String> {
    PackageReader::new(Cursor::new(bytes)).unwrap().part_names().into_iter().filter(|name| name.starts_with("blobs/")).collect()
}

/// A container's parts, changed by `edit`, as a container again.
fn edited(bytes: &[u8], edit: impl Fn(&str, Vec<u8>) -> Option<Vec<u8>>) -> Vec<u8> {
    let mut reader = PackageReader::new(Cursor::new(bytes)).unwrap();
    let mut writer = PackageWriter::new();
    for name in reader.part_names() {
        if let Some(content) = edit(&name, reader.limited_part(&name, usize::MAX).unwrap()) {
            writer.part(&name, &content, true).unwrap();
        }
    }
    writer.finish().unwrap()
}

#[test]
fn versions_come_back_from_a_file_and_share_what_they_have_in_common() {
    let picture = vec![7u8; 100_000];
    let mut doc = design("Part", &picture);
    doc.next_id = 40;
    let first = kept(&doc, "First", &[]);
    doc.next_id = 90;
    assert!(first.same_design(&kept(&doc, "Again", &[])), "ids given out since are no change to the design");
    doc.name = "Part, changed".into();
    let second = kept(&doc, "Second", std::slice::from_ref(&first));
    assert!(!first.same_design(&second));
    doc.design_versions = Arc::new(vec![first, second]);

    let bytes = write_design_container(&doc).unwrap();
    assert_eq!(blobs(&bytes).iter().filter(|name| name.ends_with(".png")).count(), 1, "the picture is in the file once");
    let opened = read_design(&bytes).unwrap();
    assert!(opened.load_warnings.is_empty(), "{:?}", opened.load_warnings);
    assert_eq!(opened, doc);
    let back = thaw_design(&opened.design_versions[0]).unwrap();
    assert_eq!((back.name.as_str(), back.next_id), ("Part", 40));
    assert_eq!(back.canvases[0].data.as_bytes(), picture);
    assert!(back.design_versions.is_empty());
    assert_eq!(thaw_design(&opened.design_versions[1]).unwrap().name, "Part, changed");

    // Saving over the file it came from copies the versions' parts and writes the same file.
    assert_eq!(write_design_container_reusing(&opened, DesignCompression::Fast, None, None, None, &bytes).unwrap(), bytes);
    // An autosave keeps them, and a plain JSON file can't.
    let autosave = crate::write_recovery_container(&opened, None).unwrap();
    assert_eq!(crate::read_recovery_container(&autosave).unwrap().0.design_versions, doc.design_versions);
    assert!(crate::json_refusal(&opened).unwrap().contains("named versions"));
}

#[test]
fn a_damaged_version_is_left_out_and_the_design_and_the_others_open() {
    let mut doc = design("Part", &[1, 2, 3]);
    let first = kept(&doc, "First", &[]);
    doc.name = "Changed".into();
    let second = kept(&doc, "Second", &[]);
    let own = first.parts["document.json"].blob.clone();
    doc.design_versions = Arc::new(vec![first, second]);
    let bytes = write_design_container(&doc).unwrap();

    let missing = edited(&bytes, |name, content| (name != own).then_some(content));
    let other_content = edited(&bytes, |name, content| Some(if name == own { b"something else".to_vec() } else { content }));
    for damaged in [missing, other_content] {
        let opened = read_design(&damaged).unwrap();
        assert_eq!(opened.name, "Changed");
        assert_eq!(opened.design_versions.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["Second"]);
        assert!(opened.load_warnings.iter().any(|w| w.contains("`First`")), "{:?}", opened.load_warnings);
        thaw_design(&opened.design_versions[0]).unwrap();
        // It saves again without the damaged one.
        assert!(read_design(&write_design_container(&opened).unwrap()).unwrap().load_warnings.is_empty());
    }
}

#[test]
fn hostile_versions_never_stop_a_design_opening() {
    let doc = design("Part", &[1, 2, 3]);
    let bytes = write_design_container(&doc).unwrap();
    for part in ["document.json", "../../etc/passwd", "blobs/x.part", "blobs/", ""] {
        let hostile = edited(&bytes, |name, content| {
            if name != "document.json" {
                return Some(content);
            }
            let mut json: serde_json::Value = serde_json::from_slice(&content).unwrap();
            json["design_versions"] = serde_json::json!([{"name": "A", "parts": {"document.json": part}}, {"name": "B"}]);
            Some(serde_json::to_vec(&json).unwrap())
        });
        let opened = read_design(&hostile).unwrap();
        assert!(opened.design_versions.is_empty() && opened.load_warnings.len() == 2, "{part}: {:?}", opened.load_warnings);
    }
    // A plain JSON file names versions it can't hold.
    let mut json: serde_json::Value = serde_json::from_str(&Document::new("Plain").to_json()).unwrap();
    json["design_versions"] = serde_json::json!([{"name": "A", "parts": {"document.json": "blobs/x.part"}}]);
    let opened = read_design(json.to_string().as_bytes()).unwrap();
    assert!(opened.design_versions.is_empty() && opened.load_warnings.len() == 1);
    // Content that inflates past the limit is refused, not read.
    assert!(inflate(&deflate(&[0u8; 10_000]).unwrap(), 9_999).is_err());
    assert_eq!(inflate(&deflate(&[0u8; 10_000]).unwrap(), 10_000).unwrap().len(), 10_000);
}
