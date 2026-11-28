//! Real import/reader/edit-adapter composition. Native tests cover the private UI.
#[allow(dead_code, unused_imports)]
#[path = "../src/epub_dialog.rs"]
mod epub_dialog;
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
use nt_application::volume_import::GenerationId;
use nt_application::volume_import::chapter_map::edit::ChapterEdit;
use nt_application::workspace::create_workspace;
use nt_storage::{SqliteVolumeImportReader, SqliteWorkspaceRepository};
use nt_tui::book_reading::{BookEntryKind, BookReadContent};
use nt_tui::{BookEdit, BookError, BookWorkspace, VolumeCommands};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nt-browser-composition-{}-{}",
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
fn generation(workspace: &BookWorkspace) -> GenerationId {
    let mut reader = SqliteVolumeImportReader::open(&workspace.path).unwrap();
    let snapshot = reader.begin_snapshot().unwrap();
    let id = snapshot.generation_id().clone();
    snapshot.finish().unwrap();
    id
}

#[test]
fn real_epub2_and_epub3_source_selection_targets_the_existing_edit_adapter() {
    for version in [2, 3] {
        let temp = Temp::new();
        let root = temp.0.join("Bộ thử 日本語");
        let created = create_workspace(&SqliteWorkspaceRepository, &root).unwrap();
        let mut workspace = BookWorkspace {
            path: root,
            series: created.series.id,
            generation: created.current_generation,
        };
        let source = temp.0.join("巻 1 日本語.epub");
        std::fs::write(&source, fixtures::book(version, false, false)).unwrap();
        let service = ImportService::default();
        assert!(service.has_book_browser());
        let published = service.import_epub(&workspace, &source).unwrap();
        workspace.generation = published.generation;
        let catalog = service.catalog(&workspace).unwrap();
        assert_eq!(catalog.volumes.len(), 1);
        assert_eq!(catalog.volumes[0].id, published.volume);
        let outline = service.outline(&workspace, &published.volume).unwrap();
        let context = outline.context.as_ref().unwrap();
        assert_eq!(outline.main_chapters, 2);
        assert_eq!(outline.images.len(), 4);
        assert_eq!(
            outline
                .entries
                .iter()
                .filter(|entry| entry.parent.is_none() && entry.chapter.is_some())
                .map(|entry| entry.title.as_str())
                .collect::<Vec<_>>(),
            ["序章", "第一章　朝", "第二章　夜", "あとがき"]
        );
        let chapters: Vec<_> = outline
            .entries
            .iter()
            .filter(|entry| entry.parent.is_none() && entry.kind == BookEntryKind::Chapter)
            .collect();
        assert_eq!(
            chapters
                .iter()
                .map(|entry| entry.title.as_str())
                .collect::<Vec<_>>(),
            ["第一章　朝", "第二章　夜"]
        );
        let mut text = String::new();
        let mut image_count = 0;
        let mut next = Some(0);
        while let Some(start) = next {
            let page = service
                .read_content(context, chapters[0].id, start, 3)
                .unwrap();
            assert_eq!(page.start, start);
            assert!(page.next.is_none_or(|end| end > start));
            for item in page.items {
                match item.content {
                    BookReadContent::Text { text: value, .. } => text.push_str(&value),
                    BookReadContent::Image { .. } => image_count += 1,
                    _ => {}
                }
            }
            next = page.next;
        }
        assert!(text.contains("朝の一段目。"));
        assert!(!text.contains("夜の一段目。"));
        assert_eq!(image_count, 2);
        assert_eq!(text.contains("第一章は別ファイルでも続く。"), version == 2);
        for chapter in &chapters {
            for id in chapter.image_uses.as_slice() {
                let usage = &outline.occurrences[id.0];
                let view = service
                    .edit_view(context, chapter.id, Some(&usage.source))
                    .unwrap();
                assert_eq!(view.version.as_ref(), Some(&context.version));
                assert_eq!(view.position.row, chapter.mapping_row);
                assert_eq!(view.position.unit, usage.source.start.unwrap());
                let source = view.source.unwrap();
                assert_eq!(source.start.canonical_path, usage.source.path);
                assert_eq!(source.start.block_id, usage.source.block.unwrap());
            }
        }
        assert!(matches!(
            service.edit_view(context, chapters[0].id, chapters[1].source.as_ref()),
            Err(BookError::InvalidEdit)
        ));
        let mut wrong = context.clone();
        wrong.version.mapping_version = [0; 32];
        assert!(matches!(
            service.edit_view(&wrong, chapters[0].id, None),
            Err(BookError::Stale)
        ));
        assert_eq!(
            generation(&workspace),
            workspace.generation,
            "Browsing and adapter calls remain read-only"
        );
    }
}

#[test]
fn preview_is_read_only_and_confirmed_mapping_invalidates_the_old_browser_context() {
    let temp = Temp::new();
    let root = temp.0.join("Bộ lưu 日本語");
    let created = create_workspace(&SqliteWorkspaceRepository, &root).unwrap();
    let mut workspace = BookWorkspace {
        path: root,
        series: created.series.id,
        generation: created.current_generation,
    };
    let source = temp.0.join("book.epub");
    std::fs::write(&source, fixtures::book(3, false, false)).unwrap();
    let service = ImportService::default();
    let saved = service.import_epub(&workspace, &source).unwrap();
    workspace.generation = saved.generation;
    let outline = service.outline(&workspace, &saved.volume).unwrap();
    let context = outline.context.as_ref().unwrap();
    let chapter = outline
        .entries
        .iter()
        .find(|entry| entry.title == "第二章　夜")
        .unwrap();
    let view = service.edit_view(context, chapter.id, None).unwrap();
    let edit = BookEdit::Mapping {
        version: view.version.unwrap(),
        edit: ChapterEdit::Rename {
            chapter: chapter.chapter.unwrap(),
            label: "Chương mới 日本語".into(),
        },
    };
    let before = generation(&workspace);
    assert!(
        service
            .preview(&workspace, &saved.volume, &edit)
            .unwrap()
            .contains("Chương mới 日本語")
    );
    assert_eq!(
        generation(&workspace),
        before,
        "Closing a preview without save cannot change generation"
    );
    assert_eq!(
        service.outline(&workspace, &saved.volume).unwrap().entries[chapter.id.0].title,
        "第二章　夜"
    );
    let changed = service.save(&workspace, &saved.volume, &edit).unwrap();
    assert_ne!(changed.generation, before);
    assert!(matches!(
        service.edit_view(context, chapter.id, None),
        Err(BookError::Stale)
    ));
    assert!(matches!(
        service.read_content(context, chapter.id, 0, 512),
        Err(BookError::Stale)
    ));
    workspace.generation = changed.generation;
    let reopened = ImportService::default();
    let fresh = reopened.outline(&workspace, &saved.volume).unwrap();
    assert_eq!(fresh.entries[chapter.id.0].title, "Chương mới 日本語");
    assert_eq!(fresh.main_chapters, 2);
    assert_eq!(fresh.images.len(), 4);
    assert_eq!(generation(&workspace), workspace.generation);
}
