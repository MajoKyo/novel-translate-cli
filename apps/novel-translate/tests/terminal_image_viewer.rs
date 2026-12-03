//! Actual T21 producer/consumer probes with an original long/repeated-image EPUB.
#[allow(dead_code, unused_imports)]
#[path = "../src/epub_dialog.rs"]
mod epub_dialog;
#[allow(dead_code)]
#[path = "../src/book_reading/fixtures.rs"]
mod fixtures;
#[allow(dead_code)]
#[path = "../src/import_commands.rs"]
mod import_commands;
#[allow(dead_code)]
#[path = "../src/import_service.rs"]
mod import_service;
#[allow(dead_code)]
#[path = "support/epub.rs"]
mod zip_fixture;

use import_service::ImportService;
use novel_translate::{book_reading::BookReader, import_workflow::read_saved_volume};
use nt_application::{volume_import::VolumeId, workspace::create_workspace};
use nt_storage::SqliteWorkspaceRepository;
use nt_tui::{BookEdit, BookError, BookWorkspace, VolumeCommands};
use std::{
    io::Cursor,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "nt-t21-viewer-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn epub(no_images: bool, bad_middle: bool, bad_path: bool) -> Vec<u8> {
    let original = fixtures::book(3, false, false);
    let mut zip = nt_epub::EpubZip::new(Cursor::new(&original)).unwrap();
    let mut pixels = Vec::new();
    for path in [
        "OEBPS/Images/shared.png",
        "OEBPS/Images/A/same.png",
        "OEBPS/Images/B/same.png",
    ] {
        let id = zip
            .entries()
            .iter()
            .find(|entry| entry.name() == path)
            .unwrap()
            .id();
        pixels.push(zip.read_entry(id).unwrap());
    }
    let metadata = r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">original-t21</dc:identifier><dc:title>Original viewer oracle</dc:title><dc:language>ja</dc:language></metadata>"#;
    let mut manifest=r#"<manifest><item id="one" href="one.xhtml" media-type="application/xhtml+xml"/><item id="two" href="two.xhtml" media-type="application/xhtml+xml"/><item id="nav" href="nav.xhtml" properties="nav" media-type="application/xhtml+xml"/>"#.to_owned();
    if !no_images {
        manifest.push_str(r#"<item id="outside" href="art/outside/shared.png" media-type="image/png"/><item id="repeat" href="art/repeat/shared.png" media-type="image/png"/><item id="repeat-alias" href="art/repeat/./shared.png" media-type="image/png"/><item id="cover" href="art/not-a-cover-name.png" media-type="image/png" properties="cover-image"/>"#);
        if bad_path {
            manifest.push_str(
                r#"<item id="invalid" href="../../outside.png" media-type="image/png"/>"#,
            );
        }
    }
    let package = format!(
        "{metadata}{manifest}</manifest><spine><itemref idref=\"one\"/><itemref idref=\"two\"/></spine></package>"
    );
    let mut one =
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><body><h1 id="chapter-one">Chapter 1</h1>"#
            .to_owned();
    for index in 1..=80 {
        one.push_str(&format!("<p id=\"p{index:03}\">段落 {index:03} · Long original line for a scrolled source locator.</p>"));
        if !no_images && [37, 70].contains(&index) {
            one.push_str(&format!("<p><img id=\"use-{index:03}\" src=\"art/repeat/shared.png\" alt=\"repeated {index}\"/></p>"));
        }
    }
    one.push_str("</body></html>");
    let two = format!(
        "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><h1 id=\"chapter-two\">Chapter 2</h1>{}</body></html>",
        if no_images {
            "<p>No image here.</p>"
        } else {
            "<p><img id=\"use-second\" src=\"art/repeat/shared.png\" alt=\"repeated second\"/></p>"
        }
    );
    let mut entries=vec![
        ("mimetype",b"application/epub+zip".to_vec()),
        ("META-INF/container.xml",br#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="OPS/package.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#.to_vec()),
        ("OPS/package.opf",package.into_bytes()),("OPS/one.xhtml",one.into_bytes()),("OPS/two.xhtml",two.into_bytes()),
        ("OPS/nav.xhtml",br#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc"><ol><li><a href="one.xhtml#chapter-one">Chapter 1</a></li><li><a href="two.xhtml#chapter-two">Chapter 2</a></li></ol></nav></body></html>"#.to_vec()),
    ];
    if !no_images {
        entries.extend([
            ("OPS/art/not-a-cover-name.png", pixels[0].clone()),
            (
                "OPS/art/repeat/shared.png",
                if bad_middle {
                    b"only middle payload is invalid".to_vec()
                } else {
                    pixels[1].clone()
                },
            ),
            ("OPS/art/outside/shared.png", pixels[2].clone()),
        ]);
    }
    let entries: Vec<_> = entries
        .iter()
        .map(|(name, bytes)| (*name, bytes.as_slice()))
        .collect();
    zip_fixture::stored_zip(&entries)
}

fn imported(temp: &Temp, source: &[u8]) -> (ImportService, BookWorkspace, VolumeId, PathBuf) {
    let root = temp.0.join("試験 workspace");
    let created = create_workspace(&SqliteWorkspaceRepository, &root).unwrap();
    let mut workspace = BookWorkspace {
        path: root,
        series: created.series.id,
        generation: created.current_generation,
    };
    let path = temp.0.join("original unicode 読書.epub");
    std::fs::write(&path, source).unwrap();
    let service = ImportService::default();
    let change = service.import_epub(&workspace, &path).unwrap();
    workspace.generation = change.generation;
    (service, workspace, change.volume, path)
}

#[test]
fn actual_catalog_bridge_matches_pre_application_order_alias_repeat_outside_and_no_source_writes() {
    let temp = Temp::new();
    let original = epub(false, false, false);
    let (service, workspace, volume, path) = imported(&temp, &original);
    let outline = service.outline(&workspace, &volume).unwrap();
    let context = outline.context.as_ref().unwrap();
    let before = read_saved_volume(&workspace.path, &workspace.series, &volume, None).unwrap();
    let before_record = serde_json::to_value(before.record.as_ref().unwrap()).unwrap();
    let catalog = service.terminal_image_catalog(context).unwrap().unwrap();
    assert_eq!(catalog.entries.len(), 3);
    assert_eq!(catalog.cover.unwrap().0, 0);
    assert_eq!(
        catalog
            .entries
            .iter()
            .map(|row| row.canonical_path.as_deref().unwrap())
            .collect::<Vec<_>>(),
        vec![
            "OPS/art/not-a-cover-name.png",
            "OPS/art/repeat/shared.png",
            "OPS/art/outside/shared.png"
        ]
    );
    assert_eq!(catalog.entries[1].occurrences.len(), 3);
    assert!(catalog.entries[2].occurrences.is_empty());
    let mut original_zip = nt_epub::EpubZip::new(Cursor::new(&original)).unwrap();
    for (index, row) in catalog.entries.iter().enumerate() {
        assert_eq!(row.key.0, index);
        let id = row.image.unwrap();
        let data = service.read_terminal_image_bytes(context, id).unwrap();
        assert_eq!(&data.context, context);
        assert_eq!(data.image, id);
        assert_eq!(data.bytes.len() as u64, row.byte_len.unwrap());
        let entry = original_zip
            .entries()
            .iter()
            .find(|entry| Some(entry.name()) == row.canonical_path.as_deref())
            .unwrap()
            .id();
        assert_eq!(data.bytes, original_zip.read_entry(entry).unwrap());
        if index > 0 {
            assert!(matches!(
                service.read_declared_cover_bytes(context, id),
                Err(BookError::InvalidSource)
            ));
        }
    }
    let reader = BookReader::default();
    for use_id in &catalog.entries[1].occurrences {
        let occurrence = &outline.occurrences[use_id.0];
        let entry = occurrence.entry.unwrap();
        let offset = occurrence.entry_offset.unwrap();
        let page = reader.read_content(context, entry, offset, 512).unwrap();
        assert!(
            matches!(page.items[0].content,nt_tui::book_reading::BookReadContent::Image{occurrence} if occurrence==*use_id)
        );
    }
    drop(service);
    let reopened = ImportService::default();
    let reopened_outline = reopened.outline(&workspace, &volume).unwrap();
    assert_eq!(reopened_outline.context.as_ref(), Some(context));
    let re_catalog = reopened.terminal_image_catalog(context).unwrap().unwrap();
    assert_eq!(catalog, re_catalog);
    let after = read_saved_volume(&workspace.path, &workspace.series, &volume, None).unwrap();
    assert_eq!(before.generation, after.generation);
    assert_eq!(
        before_record,
        serde_json::to_value(after.record.unwrap()).unwrap()
    );
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[test]
fn zero_images_and_invalid_middle_are_preserved_by_the_real_adapter() {
    for (no_images, bad_middle) in [(true, false), (false, true)] {
        let temp = Temp::new();
        let source = epub(no_images, bad_middle, false);
        let (service, workspace, volume, path) = imported(&temp, &source);
        let outline = service.outline(&workspace, &volume).unwrap();
        let context = outline.context.as_ref().unwrap();
        let catalog = service.terminal_image_catalog(context).unwrap().unwrap();
        if no_images {
            assert!(catalog.entries.is_empty());
            assert!(catalog.cover.is_none());
        } else {
            assert_eq!(catalog.entries.len(), 3);
            let middle = service
                .read_terminal_image_bytes(context, catalog.entries[1].image.unwrap())
                .unwrap();
            assert_eq!(middle.bytes, b"only middle payload is invalid");
            let next = service
                .read_terminal_image_bytes(context, catalog.entries[2].image.unwrap())
                .unwrap();
            assert!(next.bytes.starts_with(b"\x89PNG"));
        }
        assert_eq!(std::fs::read(path).unwrap(), source);
    }
}

#[test]
fn generic_image_contract_rejects_old_mapping_context_after_a_confirmed_rename() {
    let temp = Temp::new();
    let (service, workspace, volume, _) = imported(&temp, &epub(false, false, false));
    let outline = service.outline(&workspace, &volume).unwrap();
    let context = outline.context.as_ref().unwrap();
    let catalog = service.terminal_image_catalog(context).unwrap().unwrap();
    let entry = outline
        .entries
        .iter()
        .find(|entry| entry.chapter.is_some())
        .unwrap();
    let view = service.edit_view(context, entry.id, None).unwrap();
    let change = service
        .save(
            &workspace,
            &volume,
            &BookEdit::Mapping {
                version: view.version.unwrap(),
                edit: nt_application::volume_import::chapter_map::edit::ChapterEdit::Rename {
                    chapter: entry.chapter.unwrap(),
                    label: "Original renamed chapter".into(),
                },
            },
        )
        .unwrap();
    assert_ne!(change.generation, workspace.generation);
    assert!(matches!(
        service.terminal_image_catalog(context),
        Err(BookError::Stale)
    ));
    assert!(matches!(
        service.read_terminal_image_bytes(context, catalog.entries[1].image.unwrap()),
        Err(BookError::Stale)
    ));
}
