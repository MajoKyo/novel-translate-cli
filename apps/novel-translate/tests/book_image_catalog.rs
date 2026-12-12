//! T19 end-to-end catalog probes over self-authored EPUBs and temporary workspaces.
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
use novel_translate::book_reading::{BookReader, CoverFailure, CoverResolution};
use novel_translate::import_workflow::read_saved_volume;
use nt_application::workspace::create_workspace;
use nt_storage::SqliteWorkspaceRepository;
use nt_tui::book_reading::BookEntryKind;
use nt_tui::{BookEdit, BookError, BookWorkspace, VolumeCommands};
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nt-book-image-catalog-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rewrite_epub(source: &[u8], edit: impl FnOnce(&mut Vec<(String, Vec<u8>)>)) -> Vec<u8> {
    let mut archive = nt_epub::EpubZip::new(Cursor::new(source)).unwrap();
    let names: Vec<_> = archive
        .entries()
        .iter()
        .map(|entry| (entry.name().to_owned(), entry.id()))
        .collect();
    let mut entries: Vec<_> = names
        .into_iter()
        .map(|(name, id)| (name, archive.read_entry(id).unwrap()))
        .collect();
    edit(&mut entries);
    let borrowed: Vec<_> = entries
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    zip_fixture::stored_zip(&borrowed)
}

fn package(entries: &[(String, Vec<u8>)]) -> String {
    String::from_utf8(
        entries
            .iter()
            .find(|(path, _)| path == "OEBPS/package.opf")
            .unwrap()
            .1
            .clone(),
    )
    .unwrap()
}

fn set_package(entries: &mut [(String, Vec<u8>)], text: String) {
    entries
        .iter_mut()
        .find(|(path, _)| path == "OEBPS/package.opf")
        .unwrap()
        .1 = text.into_bytes();
}

fn epub2_with_cover(cover_id: Option<&str>) -> Vec<u8> {
    let source = fixtures::book(2, false, false);
    rewrite_epub(&source, |entries| {
        if let Some(cover_id) = cover_id {
            let text = package(entries).replace(
                "</metadata>",
                &format!("<meta name=\"cover\" content=\"{cover_id}\"/></metadata>"),
            );
            set_package(entries, text);
        }
    })
}

fn epub3_with_cover(cover_id: Option<&str>, conflicting: bool, alias: bool) -> Vec<u8> {
    let source = fixtures::book(3, false, false);
    rewrite_epub(&source, |entries| {
        let mut text = package(entries);
        if let Some(cover_id) = cover_id {
            let needle = format!(
                "id=\"{cover_id}\" href=\"Images/unassigned.png\" media-type=\"image/png\""
            );
            let replacement = format!("{needle} properties=\"cover-image\"");
            text = text.replace(&needle, &replacement);
        }
        if conflicting {
            let needle = "id=\"shared\" href=\"Images/shared.png\" media-type=\"image/png\"";
            text = text.replace(needle, &format!("{needle} properties=\"cover-image\""));
        }
        if alias {
            text = text.replace(
                "</manifest>",
                "<item id=\"shared-alias\" href=\"Images/shared.png\" media-type=\"image/png\"/></manifest>",
            );
        }
        set_package(entries, text);
    })
}

fn epub3_with_inline_image_before_later_block() -> Vec<u8> {
    let source = epub3_with_cover(None, false, false);
    rewrite_epub(&source, |entries| {
        let text = String::from_utf8(
            entries
                .iter()
                .find(|(path, _)| path == "OEBPS/Text/book.xhtml")
                .unwrap()
                .1
                .clone(),
        )
        .unwrap();
        let old = "<p>朝の一段目。</p><img src=\"../Images/shared.png\" alt=\"共通の絵\"/>";
        let new = "<p>朝の一段目。<img src=\"../Images/shared.png\" alt=\"共通の絵\"/></p>";
        assert!(
            text.contains(old),
            "fixture paragraph must be rewritten once"
        );
        let updated = text.replacen(old, new, 1);
        entries
            .iter_mut()
            .find(|(path, _)| path == "OEBPS/Text/book.xhtml")
            .unwrap()
            .1 = updated.into_bytes();
    })
}

fn epub3_with_missing_cover_source() -> Vec<u8> {
    let source = epub3_with_cover(Some("unused"), false, false);
    rewrite_epub(&source, |entries| {
        let text = package(entries).replace(
            "href=\"Images/unassigned.png\"",
            "href=\"Images/missing.png\"",
        );
        set_package(entries, text);
    })
}

fn epub2_without_cover_content(name: &str) -> Vec<u8> {
    let source = fixtures::book(2, false, false);
    rewrite_epub(&source, |entries| {
        let text = package(entries).replace(
            "</metadata>",
            &format!("<meta name=\"{name}\"/></metadata>"),
        );
        set_package(entries, text);
    })
}

fn epub2_with_empty_cover_content() -> Vec<u8> {
    let source = fixtures::book(2, false, false);
    rewrite_epub(&source, |entries| {
        let text = package(entries).replace(
            "</metadata>",
            "<meta name=\"cover\" content=\"\"/></metadata>",
        );
        set_package(entries, text);
    })
}

fn epub3_with_missing_legacy_cover_content(has_cover_image: bool) -> Vec<u8> {
    let source = epub3_with_cover(has_cover_image.then_some("unused"), false, false);
    rewrite_epub(&source, |entries| {
        let text = package(entries).replace("</metadata>", "<meta name=\"cover\"/></metadata>");
        set_package(entries, text);
    })
}

fn imported(
    temp: &Temp,
    source_bytes: &[u8],
) -> (
    ImportService,
    BookWorkspace,
    nt_application::volume_import::VolumeId,
    PathBuf,
) {
    let root = temp.0.join("試験 workspace");
    let created = create_workspace(&SqliteWorkspaceRepository, &root).unwrap();
    let mut workspace = BookWorkspace {
        path: root,
        series: created.series.id,
        generation: created.current_generation,
    };
    let source = temp.0.join("試験 book.epub");
    std::fs::write(&source, source_bytes).unwrap();
    let service = ImportService::default();
    let changed = service
        .import_epub(&workspace, &source)
        .unwrap_or_else(|error| panic!("importing self-authored fixture failed: {error:?}"));
    workspace.generation = changed.generation;
    (service, workspace, changed.volume, source)
}

fn entry_by_path<'a>(
    catalog: &'a novel_translate::book_reading::BookImageCatalog,
    path: &str,
) -> &'a novel_translate::book_reading::BookImageCatalogEntry {
    catalog
        .entries
        .iter()
        .find(|entry| entry.canonical_path.as_deref() == Some(path))
        .unwrap()
}

#[test]
fn epub2_and_epub3_declared_cover_are_first_without_filename_guessing() {
    for (version, source) in [
        (2, epub2_with_cover(Some("unused"))),
        (3, epub3_with_cover(Some("unused"), false, false)),
    ] {
        let temp = Temp::new();
        let (_service, workspace, volume, _source_path) = imported(&temp, &source);
        let reader = BookReader::default();
        let outline = reader.outline(&workspace, &volume).unwrap();
        let context = outline.context.as_ref().unwrap();
        let catalog = reader.image_catalog(context).unwrap();
        let CoverResolution::Declared { entry } = catalog.cover else {
            panic!("EPUB {version} should resolve its explicitly declared cover");
        };
        assert_eq!(catalog.entries.first().unwrap().id, entry);
        assert_eq!(
            catalog.entries.first().unwrap().canonical_path.as_deref(),
            Some("OEBPS/Images/unassigned.png"),
            "The fixture cover name deliberately does not contain the word cover"
        );
        assert_eq!(catalog.context, *context);
    }
}

#[test]
fn catalog_deduplicates_aliases_and_keeps_reading_order_locators() {
    let temp = Temp::new();
    let source = epub3_with_cover(Some("unused"), false, true);
    let (_service, workspace, volume, source_path) = imported(&temp, &source);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    let context = outline.context.as_ref().unwrap();
    let catalog = reader.image_catalog(context).unwrap();

    assert_eq!(
        catalog.entries.len(),
        4,
        "same-path manifest aliases count once"
    );
    assert_eq!(
        catalog
            .entries
            .iter()
            .map(|entry| entry.canonical_path.as_deref().unwrap())
            .collect::<Vec<_>>(),
        [
            "OEBPS/Images/unassigned.png",
            "OEBPS/Images/shared.png",
            "OEBPS/Images/A/same.png",
            "OEBPS/Images/B/same.png",
        ]
    );
    let same_names: Vec<_> = catalog
        .entries
        .iter()
        .filter(|entry| entry.name == "same.png")
        .collect();
    assert_eq!(same_names.len(), 2);
    assert_ne!(same_names[0].canonical_path, same_names[1].canonical_path);
    assert_eq!(
        entry_by_path(&catalog, "OEBPS/Images/shared.png").manifest_ids,
        ["shared", "shared-alias"]
    );
    assert_eq!(
        entry_by_path(&catalog, "OEBPS/Images/shared.png")
            .occurrences
            .len(),
        2
    );
    assert!(
        entry_by_path(&catalog, "OEBPS/Images/unassigned.png")
            .occurrences
            .is_empty()
    );

    let baseline_source = std::fs::read(&source_path).unwrap();
    let baseline_generation = workspace.generation.clone();
    let baseline_mapping = context.version.mapping_version;
    let image_id = entry_by_path(&catalog, "OEBPS/Images/shared.png")
        .image
        .unwrap();
    let occurrence = entry_by_path(&catalog, "OEBPS/Images/shared.png").occurrences[0];
    let bytes = reader
        .read_image_bytes(context, image_id, Some(occurrence))
        .unwrap();
    assert!(bytes.as_bytes().starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(bytes.context, *context);
    assert_eq!(workspace.generation, baseline_generation);
    assert_eq!(context.version.mapping_version, baseline_mapping);
    assert_eq!(std::fs::read(&source_path).unwrap(), baseline_source);
    assert_eq!(
        reader.image_catalog(context).unwrap().entries,
        catalog.entries,
        "repeated listing is stable and read-only"
    );
    let reopened = BookReader::default();
    assert_eq!(
        reopened.image_catalog(context).unwrap().entries,
        catalog.entries
    );
}

#[test]
fn inline_image_in_earlier_block_precedes_zero_offset_image_in_later_block() {
    let temp = Temp::new();
    let source = epub3_with_inline_image_before_later_block();
    let (_service, workspace, volume, _source_path) = imported(&temp, &source);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    let context = outline.context.as_ref().unwrap();
    let catalog = reader.image_catalog(context).unwrap();

    let first = entry_by_path(&catalog, "OEBPS/Images/shared.png");
    let second = entry_by_path(&catalog, "OEBPS/Images/A/same.png");
    let first_occurrence = &outline.occurrences[first.occurrences[0].0];
    let second_occurrence = &outline.occurrences[second.occurrences[0].0];
    assert_eq!(first_occurrence.source.start, Some(6));
    assert_eq!(second_occurrence.source.start, Some(0));
    assert_eq!(first.occurrences.len(), 2, "both source uses stay visible");
    assert_eq!(
        catalog
            .entries
            .iter()
            .filter(|entry| entry.image.is_some())
            .take(3)
            .map(|entry| entry.canonical_path.as_deref().unwrap())
            .collect::<Vec<_>>(),
        [
            "OEBPS/Images/shared.png",
            "OEBPS/Images/A/same.png",
            "OEBPS/Images/B/same.png",
        ],
        "document/block order wins over offsets that reset to zero in later blocks"
    );
}

#[test]
fn cover_conflict_bad_id_and_non_image_keep_typed_reasons() {
    for (source, expected) in [
        (
            epub3_with_cover(Some("unused"), true, false),
            CoverFailure::AmbiguousDeclaration,
        ),
        (
            epub2_with_cover(Some("does-not-exist")),
            CoverFailure::MissingTarget,
        ),
        (epub2_with_cover(Some("a")), CoverFailure::NonImageTarget),
        (
            epub3_with_missing_cover_source(),
            CoverFailure::SourceUnavailable,
        ),
        (
            epub2_without_cover_content("cover"),
            CoverFailure::MalformedDeclaration,
        ),
    ] {
        let temp = Temp::new();
        let (_service, workspace, volume, _source_path) = imported(&temp, &source);
        let reader = BookReader::default();
        let outline = reader.outline(&workspace, &volume).unwrap();
        let catalog = reader
            .image_catalog(outline.context.as_ref().unwrap())
            .unwrap();
        assert_eq!(catalog.cover, CoverResolution::Unavailable(expected));
    }
}

#[test]
fn missing_content_marker_survives_as_a_distinct_typed_cover_issue() {
    let temp_cover = Temp::new();
    let temp_other = Temp::new();
    let (_, workspace_cover, volume_cover, _) =
        imported(&temp_cover, &epub2_without_cover_content("cover"));
    let (_, workspace_other, volume_other, _) =
        imported(&temp_other, &epub2_without_cover_content("publisher"));
    let saved_cover = read_saved_volume(
        &workspace_cover.path,
        &workspace_cover.series,
        &volume_cover,
        Some(&workspace_cover.generation),
    )
    .unwrap();
    let saved_other = read_saved_volume(
        &workspace_other.path,
        &workspace_other.series,
        &volume_other,
        Some(&workspace_other.generation),
    )
    .unwrap();
    let record_cover = saved_cover.record.as_ref().unwrap();
    let record_other = saved_other.record.as_ref().unwrap();

    assert_eq!(
        record_cover.inventory.metadata.values,
        record_other.inventory.metadata.values
    );
    assert_eq!(
        record_cover.diagnostics.unresolved_resource_uses,
        record_other.diagnostics.unresolved_resource_uses
    );
    assert_eq!(saved_cover.malformed_cover_marker_count, 1);
    assert_eq!(saved_other.malformed_cover_marker_count, 0);
    assert_eq!(
        record_cover.inventory.resources,
        record_other.inventory.resources
    );

    let reader = BookReader::default();
    let outline = reader.outline(&workspace_cover, &volume_cover).unwrap();
    let catalog = reader
        .image_catalog(outline.context.as_ref().unwrap())
        .unwrap();
    assert_eq!(
        catalog.cover,
        CoverResolution::Unavailable(CoverFailure::MalformedDeclaration)
    );
}

#[test]
fn epub3_missing_legacy_cover_content_preserves_catalog_and_saved_evidence() {
    for has_cover_image in [false, true] {
        let temp = Temp::new();
        let (_, workspace, volume, _) = imported(
            &temp,
            &epub3_with_missing_legacy_cover_content(has_cover_image),
        );
        let saved = read_saved_volume(
            &workspace.path,
            &workspace.series,
            &volume,
            Some(&workspace.generation),
        )
        .unwrap();
        let record = saved.record.as_ref().unwrap();
        assert!(
            record.diagnostics.unresolved_resource_uses.is_empty(),
            "EPUB 3 legacy metadata without content must not add a reference issue"
        );
        assert_eq!(saved.malformed_cover_marker_count, 0);

        let reader = BookReader::default();
        let outline = reader.outline(&workspace, &volume).unwrap();
        let catalog = reader
            .image_catalog(outline.context.as_ref().unwrap())
            .unwrap();
        if has_cover_image {
            let CoverResolution::Declared { entry } = catalog.cover else {
                panic!("a valid EPUB 3 cover-image remains the declared cover");
            };
            assert_eq!(
                catalog.entries[entry.0].canonical_path.as_deref(),
                Some("OEBPS/Images/unassigned.png")
            );
        } else {
            assert_eq!(
                catalog.cover,
                CoverResolution::Unavailable(CoverFailure::NotDeclared)
            );
        }
    }
}

#[test]
fn epub2_present_empty_content_is_rejected_without_publishing_a_volume() {
    let temp = Temp::new();
    let root = temp.0.join("試験 workspace");
    let created = create_workspace(&SqliteWorkspaceRepository, &root).unwrap();
    let workspace = BookWorkspace {
        path: root.clone(),
        series: created.series.id,
        generation: created.current_generation,
    };
    let generation = workspace.generation.clone();
    let database = root.join("series.sqlite3");
    let baseline_database = std::fs::read(&database).unwrap();
    let source = temp.0.join("試験 book.epub");
    std::fs::write(&source, epub2_with_empty_cover_content()).unwrap();

    let result = ImportService::default().import_epub(&workspace, &source);
    assert!(
        matches!(result, Err(BookError::InvalidSource)),
        "unexpected import result for present-empty content: {result:?}"
    );
    assert_eq!(workspace.generation, generation);
    assert_eq!(std::fs::read(&database).unwrap(), baseline_database);
    assert!(
        ImportService::default()
            .catalog(&workspace)
            .unwrap()
            .volumes
            .is_empty(),
        "a rejected present-empty declaration does not publish a volume"
    );
}

#[test]
fn mapping_change_rejects_the_old_catalog_and_restart_reads_the_current_snapshot() {
    let temp = Temp::new();
    let source = epub3_with_cover(Some("unused"), false, false);
    let (service, mut workspace, volume, source_path) = imported(&temp, &source);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    let old_context = outline.context.as_ref().unwrap().clone();
    let catalog = reader.image_catalog(&old_context).unwrap();
    let old_image = entry_by_path(&catalog, "OEBPS/Images/shared.png")
        .image
        .unwrap();

    let chapter = outline
        .entries
        .iter()
        .find(|entry| entry.parent.is_none() && entry.kind == BookEntryKind::Chapter)
        .unwrap();
    let view = service.edit_view(&old_context, chapter.id, None).unwrap();
    let edit = BookEdit::Mapping {
        version: view.version.unwrap(),
        edit: nt_application::volume_import::chapter_map::edit::ChapterEdit::Rename {
            chapter: chapter.chapter.unwrap(),
            label: "Updated title".into(),
        },
    };
    let changed = service.save(&workspace, &volume, &edit).unwrap();
    assert_ne!(changed.generation, workspace.generation);
    assert!(matches!(
        reader.image_catalog(&old_context),
        Err(BookError::Stale)
    ));
    assert!(matches!(
        reader.read_image_bytes(&old_context, old_image, None),
        Err(BookError::Stale)
    ));

    workspace.generation = changed.generation;
    let fresh_reader = BookReader::default();
    let fresh_outline = fresh_reader.outline(&workspace, &volume).unwrap();
    let fresh_context = fresh_outline.context.as_ref().unwrap();
    let fresh_catalog = fresh_reader.image_catalog(fresh_context).unwrap();
    let fresh_image = entry_by_path(&fresh_catalog, "OEBPS/Images/shared.png")
        .image
        .unwrap();
    let before_generation = workspace.generation.clone();
    let before_mapping = fresh_context.version.mapping_version;
    let before_source = std::fs::read(&source_path).unwrap();
    let bytes = fresh_reader
        .read_image_bytes(fresh_context, fresh_image, None)
        .unwrap();
    assert!(bytes.as_bytes().starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(workspace.generation, before_generation);
    assert_eq!(fresh_context.version.mapping_version, before_mapping);
    assert_eq!(std::fs::read(&source_path).unwrap(), before_source);
}

#[test]
fn image_read_rejects_tampered_local_source_without_touching_the_original_book() {
    let temp = Temp::new();
    let source = epub3_with_cover(Some("unused"), false, false);
    let (_service, workspace, volume, source_path) = imported(&temp, &source);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    let context = outline.context.as_ref().unwrap();
    let catalog = reader.image_catalog(context).unwrap();
    let image_id = entry_by_path(&catalog, "OEBPS/Images/shared.png")
        .image
        .unwrap();
    let image = outline
        .images
        .iter()
        .find(|image| image.id == image_id)
        .unwrap();
    let stored_source = workspace
        .path
        .join(image.source_relative_path.as_ref().unwrap());
    let original_book = std::fs::read(&source_path).unwrap();
    let generation = workspace.generation.clone();
    let mapping_version = context.version.mapping_version;

    std::fs::write(&stored_source, b"changed image bytes").unwrap();
    assert!(matches!(
        reader.read_image_bytes(context, image_id, None),
        Err(BookError::InvalidSource)
    ));
    assert_eq!(std::fs::read(&source_path).unwrap(), original_book);
    assert_eq!(workspace.generation, generation);
    assert_eq!(context.version.mapping_version, mapping_version);
}
