use super::*;

#[test]
fn edit_locator_follows_the_exact_saved_range_and_rejects_another_chapter() {
    let temp = Temp::new();
    let (workspace, volume) = imported(&temp, 2, false, false);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    let context = outline.context.as_ref().unwrap();
    let first = outline
        .entries
        .iter()
        .find(|entry| entry.title == "第一章　朝")
        .unwrap();
    let second = outline
        .entries
        .iter()
        .find(|entry| entry.title == "第二章　夜")
        .unwrap();
    let usage = first
        .image_uses
        .as_slice()
        .iter()
        .map(|id| &outline.occurrences[id.0])
        .find(|usage| usage.source.path.ends_with("/b.xhtml"))
        .unwrap();
    let position = reader
        .edit_position(context, first.id, Some(&usage.source))
        .unwrap();
    let saved = read_saved_volume(
        &workspace.path,
        &workspace.series,
        &volume,
        Some(&workspace.generation),
    )
    .unwrap();
    let record = saved.record.unwrap();
    let range = &ranges(&record, first.mapping_row).unwrap()[position.range];
    assert_eq!(position.row, first.mapping_row);
    assert_eq!(range.canonical_path, usage.source.path);
    assert_eq!(range.block_id.0, *usage.source.block.unwrap().as_bytes());
    assert_eq!(position.unit, usage.source.start.unwrap());
    assert!(matches!(
        reader.edit_position(context, first.id, second.source.as_ref()),
        Err(BookError::InvalidEdit)
    ));
    assert_eq!(current_generation(&workspace), workspace.generation);
}

#[test]
fn edit_locator_requires_current_full_context_and_starts_at_the_selected_entry() {
    let temp = Temp::new();
    let (workspace, volume) = imported(&temp, 3, false, false);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    let context = outline.context.as_ref().unwrap();
    let entry = outline
        .entries
        .iter()
        .find(|entry| entry.title == "第二章　夜")
        .unwrap();
    let position = reader.edit_position(context, entry.id, None).unwrap();
    assert_eq!(position.row, entry.mapping_row);
    assert_eq!(position.unit, entry.source.as_ref().unwrap().start.unwrap());
    let mut wrong = context.clone();
    wrong.version.mapping_version = [0; 32];
    assert!(matches!(
        reader.edit_position(&wrong, entry.id, None),
        Err(BookError::Stale)
    ));
    let updated = renamed(&workspace, &volume, entry.chapter.unwrap(), "名前");
    assert_ne!(updated.generation, workspace.generation);
    assert!(matches!(
        reader.edit_position(context, entry.id, None),
        Err(BookError::Stale)
    ));
}
use crate::import_workflow::{ImportTarget, Publication, prepare_registered_import};
use nt_application::volume_import::{GenerationId, OperationId};
use nt_application::workspace::create_workspace;
use nt_storage::{SqliteVolumeImportReader, SqliteWorkspaceRepository};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

#[path = "fixtures.rs"]
mod fixtures;
#[path = "../../tests/support/epub.rs"]
#[allow(dead_code)]
mod zip_fixture;

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nt-book-reader-{}-{}",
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

fn imported(temp: &Temp, version: u8, missing: bool, conflict: bool) -> (BookWorkspace, VolumeId) {
    imported_bytes(temp, &fixtures::book(version, missing, conflict))
}

fn imported_bytes(temp: &Temp, bytes: &[u8]) -> (BookWorkspace, VolumeId) {
    let workspace = temp.0.join("Bộ đọc 日本語");
    let created = create_workspace(&SqliteWorkspaceRepository, &workspace).unwrap();
    let source = temp.0.join("nguồn.epub");
    std::fs::write(&source, bytes).unwrap();
    let volume = VolumeId::parse("11111111111111111111111111111111").unwrap();
    let target = ImportTarget {
        series: created.series.id.clone(),
        volume: volume.clone(),
        expected_parent: GenerationId::parse("g0").unwrap(),
        operation: OperationId::parse("22222222222222222222222222222222").unwrap(),
        generation: GenerationId::parse("33333333333333333333333333333333").unwrap(),
    };
    let publication = prepare_registered_import(&workspace, &source, target)
        .unwrap()
        .submit()
        .unwrap();
    let Publication::Published { saved, .. } = publication else {
        panic!("fixture import must publish")
    };
    (
        BookWorkspace {
            path: workspace,
            series: created.series.id,
            generation: saved.generation,
        },
        volume,
    )
}

fn edit_book(bytes: &[u8], edit: impl FnOnce(&mut Vec<(String, Vec<u8>)>)) -> Vec<u8> {
    let mut archive = nt_epub::EpubZip::new(std::io::Cursor::new(bytes)).unwrap();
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
        .map(|(name, data)| (name.as_str(), data.as_slice()))
        .collect();
    zip_fixture::stored_zip(&borrowed)
}

fn current_generation(workspace: &BookWorkspace) -> GenerationId {
    let mut reader = SqliteVolumeImportReader::open(&workspace.path).unwrap();
    let snapshot = reader.begin_snapshot().unwrap();
    let id = snapshot.generation_id().clone();
    snapshot.finish().unwrap();
    id
}

fn renamed(
    workspace: &BookWorkspace,
    volume: &VolumeId,
    chapter: u32,
    label: &str,
) -> BookWorkspace {
    use crate::import_workflow::{prepare_mapping_confirmation, preview_mapping_edit};
    use nt_application::volume_import::chapter_map::edit::ChapterEdit;
    let before = current_generation(workspace);
    let draft = preview_mapping_edit(
        &workspace.path,
        &workspace.series,
        volume,
        &workspace.generation,
        ChapterEdit::Rename {
            chapter,
            label: label.into(),
        },
    )
    .unwrap();
    assert_eq!(
        current_generation(workspace),
        before,
        "preview must remain read-only"
    );
    let prepared = prepare_mapping_confirmation(
        &draft,
        OperationId::parse("44444444444444444444444444444444").unwrap(),
        GenerationId::parse("55555555555555555555555555555555").unwrap(),
    )
    .unwrap();
    let Publication::Published { saved, .. } = prepared.submit().unwrap() else {
        panic!("confirmed rename must publish")
    };
    BookWorkspace {
        generation: saved.generation,
        ..workspace.clone()
    }
}

#[test]
fn nested_navigation_stays_inside_the_chapter_and_keeps_each_parent() {
    let bytes = edit_book(&fixtures::book(3, false, false), |entries| {
        let body = &mut entries
            .iter_mut()
            .find(|(name, _)| name == "OEBPS/Text/book.xhtml")
            .unwrap()
            .1;
        *body=String::from_utf8(body.clone()).unwrap().replace("<p>朝の二段目。</p>","<h2 id=\"scene\">朝の場面</h2><p>朝の二段目。</p><h3 id=\"detail\">小さな場面</h3><p>まだ第一章の中。</p>").into_bytes();
        let nav = &mut entries
            .iter_mut()
            .find(|(name, _)| name == "OEBPS/nav.xhtml")
            .unwrap()
            .1;
        *nav=String::from_utf8(nav.clone()).unwrap().replace("<a href=\"Text/book.xhtml#c1\">第一章　朝</a></li>","<a href=\"Text/book.xhtml#c1\">第一章　朝</a><ol><li><a href=\"Text/book.xhtml#scene\">朝の場面</a><ol><li><a href=\"Text/book.xhtml#detail\">小さな場面</a></li></ol></li></ol></li>").into_bytes();
    });
    let temp = Temp::new();
    let (workspace, volume) = imported_bytes(&temp, &bytes);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    assert_eq!(
        outline.main_chapters, 2,
        "nested links are parts, not extra chapters"
    );
    let root = outline
        .entries
        .iter()
        .find(|entry| entry.title == "第一章　朝")
        .unwrap();
    let scene = outline
        .entries
        .iter()
        .find(|entry| entry.title == "朝の場面")
        .unwrap();
    let detail = outline
        .entries
        .iter()
        .find(|entry| entry.title == "小さな場面")
        .unwrap();
    assert_eq!(scene.parent, Some(root.id));
    assert_eq!(detail.parent, Some(scene.id));
    assert_eq!(scene.mapping_row, root.mapping_row);
    assert_eq!(detail.mapping_row, root.mapping_row);
    assert_eq!(scene.kind, BookEntryKind::Part);
    assert_eq!(detail.kind, BookEntryKind::Part);
    let content = events(&reader, &outline, detail.id, 512);
    assert!(content.iter().any(|item| item == "text:まだ第一章の中。"));
    assert!(!content.iter().any(|item| item.contains("第二章")));
    assert_eq!(scene.image_uses.len(), 1);
    assert_eq!(detail.image_uses.len(), 1);
}

#[test]
fn pages_keep_graphemes_ruby_and_images_atomic_and_do_not_write() {
    let temp = Temp::new();
    let (workspace, volume) = imported_bytes(&temp, &zip_fixture::book(3, zip_fixture::CHAPTER));
    let before = current_generation(&workspace);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    let chapter = outline
        .entries
        .iter()
        .find(|entry| entry.chapter.is_some())
        .unwrap();
    let values = events(&reader, &outline, chapter.id, 1);
    assert!(values.iter().any(|value| value == "text:e\u{301}"));
    assert!(values.iter().any(|value| value == "text:👩🏽‍💻"));
    let ruby = values
        .iter()
        .position(|value| value == "ruby:漢:かん")
        .unwrap();
    let image = values
        .iter()
        .position(|value| value == "image:OPS/Images/a.png")
        .unwrap();
    assert!(ruby < image);
    assert_eq!(values[image + 1], "line-break");
    assert_eq!(current_generation(&workspace), before);
    assert_eq!(reader.loads.load(Ordering::Relaxed), 1);
    let context = outline.context.as_ref().unwrap();
    assert!(matches!(
        reader.read_content(context, BookEntryId(usize::MAX), 0, 10),
        Err(BookError::InvalidEdit)
    ));
    assert!(matches!(
        reader.read_content(context, chapter.id, chapter.unit_count + 1, 10),
        Err(BookError::InvalidEdit)
    ));
}

#[test]
fn changed_mapping_rejects_old_context_and_preserves_confirmed_title() {
    let temp = Temp::new();
    let (workspace, volume) = imported(&temp, 3, false, false);
    let reader = BookReader::default();
    let old = reader.outline(&workspace, &volume).unwrap();
    let old_context = old.context.as_ref().unwrap();
    let chapter = old
        .entries
        .iter()
        .find(|entry| entry.title == "第一章　朝")
        .unwrap();
    let updated = renamed(
        &workspace,
        &volume,
        chapter.chapter.unwrap(),
        "Chương do Master đặt 日本",
    );
    assert!(matches!(
        reader.read_content(old_context, chapter.id, 0, 20),
        Err(BookError::Stale)
    ));
    assert!(matches!(
        reader.outline(&workspace, &volume),
        Err(BookError::Stale)
    ));
    let next = reader.outline(&updated, &volume).unwrap();
    assert!(
        next.entries
            .iter()
            .any(|entry| entry.title == "Chương do Master đặt 日本")
    );
    assert_ne!(
        old_context.version.mapping_version,
        next.context.as_ref().unwrap().version.mapping_version
    );
    let reopened = BookReader::default().outline(&updated, &volume).unwrap();
    assert_eq!(
        next.entries
            .iter()
            .map(|entry| &entry.title)
            .collect::<Vec<_>>(),
        reopened
            .entries
            .iter()
            .map(|entry| &entry.title)
            .collect::<Vec<_>>()
    );
    assert_eq!(current_generation(&updated), updated.generation);
    assert_eq!(
        reader.head_opens.load(Ordering::Relaxed),
        1,
        "generation checks reuse the validated metadata reader across mapping changes"
    );
    let mut wrong = next.context.clone().unwrap();
    wrong.version.mapping_version = [0; 32];
    assert!(matches!(
        reader.read_content(&wrong, chapter.id, 0, 20),
        Err(BookError::Stale)
    ));
}

#[test]
fn a_saved_whitespace_only_rename_is_not_replaced_by_source_typography() {
    let temp = Temp::new();
    let (workspace, volume) = imported(&temp, 3, false, false);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    let entry = outline
        .entries
        .iter()
        .find(|entry| entry.title == "第一章　朝")
        .unwrap();
    let changed = renamed(&workspace, &volume, entry.chapter.unwrap(), "第一章  朝");
    let reopened = BookReader::default().outline(&changed, &volume).unwrap();
    assert!(
        reopened
            .entries
            .iter()
            .any(|entry| entry.title == "第一章  朝")
    );
    assert!(
        !reopened
            .entries
            .iter()
            .any(|entry| entry.title == "第一章　朝")
    );
    assert_eq!(current_generation(&changed), changed.generation);
}

#[test]
fn paging_reuses_one_metadata_reader_without_reopening_full_workspace_validation() {
    let temp = Temp::new();
    let (workspace, volume) = imported(&temp, 3, false, false);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    for entry in &outline.entries {
        events(&reader, &outline, entry.id, 1);
    }
    for index in 0..outline.issue_records {
        reader
            .review_issues(outline.context.as_ref().unwrap(), index, 1)
            .unwrap();
    }
    assert!(Arc::ptr_eq(
        &outline,
        &reader.outline(&workspace, &volume).unwrap()
    ));
    assert_eq!(reader.loads.load(Ordering::Relaxed), 1);
    assert_eq!(reader.head_opens.load(Ordering::Relaxed), 1);
    assert_eq!(current_generation(&workspace), workspace.generation);
}

#[test]
fn a_publication_during_loading_is_rejected_before_cache_commit() {
    use crate::import_workflow::{ScopeChange, prepare_scope_change};
    use nt_application::volume_import::source_scope::ScopeMode;
    let temp = Temp::new();
    let (workspace, volume) = imported(&temp, 3, false, false);
    let reader = BookReader::default();
    let changed = workspace.clone();
    let changed_volume = volume.clone();
    *reader.before_cache.lock().unwrap() = Some(Box::new(move || {
        let target = ImportTarget {
            series: changed.series.clone(),
            volume: changed_volume,
            expected_parent: changed.generation,
            operation: OperationId::parse("66666666666666666666666666666666").unwrap(),
            generation: GenerationId::parse("77777777777777777777777777777777").unwrap(),
        };
        let prepared = prepare_scope_change(
            &changed.path,
            target,
            ScopeChange {
                mode: ScopeMode::Story,
                classifications: Vec::new(),
                save_as_series_default: false,
            },
        )
        .unwrap();
        assert!(matches!(
            prepared.submit().unwrap(),
            Publication::Published { .. }
        ));
    }));
    assert!(matches!(
        reader.outline(&workspace, &volume),
        Err(BookError::Stale)
    ));
    assert!(reader.cached.lock().unwrap().is_none());
    assert_eq!(
        current_generation(&workspace).as_str(),
        "77777777777777777777777777777777"
    );
}

#[test]
fn changing_volumes_and_workspaces_never_reuses_an_old_outline() {
    let first = Temp::new();
    let (one, volume) = imported(&first, 2, false, false);
    let second = Temp::new();
    let (two, other_volume) = imported(&second, 3, false, false);
    let reader = BookReader::default();
    let old = reader.outline(&one, &volume).unwrap();
    let next = reader.outline(&two, &other_volume).unwrap();
    assert!(!Arc::ptr_eq(&old, &next));
    assert_ne!(
        old.context.as_ref().unwrap().workspace.path,
        next.context.as_ref().unwrap().workspace.path
    );
    assert_eq!(reader.loads.load(Ordering::Relaxed), 2);
    let back = reader.outline(&one, &volume).unwrap();
    assert!(!Arc::ptr_eq(&old, &back));
    assert_eq!(reader.loads.load(Ordering::Relaxed), 3);
    assert_eq!(
        old.entries
            .iter()
            .map(|entry| &entry.title)
            .collect::<Vec<_>>(),
        back.entries
            .iter()
            .map(|entry| &entry.title)
            .collect::<Vec<_>>()
    );
}

#[test]
fn an_unimported_registered_volume_is_empty_and_read_failures_are_errors() {
    let temp = Temp::new();
    let path = temp.0.join("empty");
    let created = create_workspace(&SqliteWorkspaceRepository, &path).unwrap();
    let volume = VolumeId::parse("88888888888888888888888888888888").unwrap();
    let db = rusqlite::Connection::open(path.join("series.sqlite3")).unwrap();
    db.execute("INSERT INTO volumes (series_id,volume_id,display_title,created_at_utc_ms) VALUES (?1,?2,'Empty',0)",(created.series.id.as_str(),volume.as_str())).unwrap();
    drop(db);
    let workspace = BookWorkspace {
        path,
        series: created.series.id,
        generation: GenerationId::parse("g0").unwrap(),
    };
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    assert!(outline.context.is_none());
    assert!(outline.entries.is_empty());
    assert!(outline.images.is_empty());
    assert_eq!(outline.issue_records, 0);
    let mut missing = workspace.clone();
    missing.path = temp.0.join("missing");
    assert!(matches!(
        reader.outline(&missing, &volume),
        Err(BookError::NotSaved)
    ));
}

fn events(
    reader: &BookReader,
    outline: &BookOutline,
    entry: BookEntryId,
    limit: usize,
) -> Vec<String> {
    let context = outline.context.as_ref().unwrap();
    let mut start = 0;
    let mut result = Vec::new();
    loop {
        let page = reader.read_content(context, entry, start, limit).unwrap();
        for item in page.items {
            match item.content {
                BookReadContent::Text { text, .. } => result.push(format!("text:{text}")),
                BookReadContent::Image { occurrence } => {
                    let resource = outline.occurrences[occurrence.0].image.unwrap();
                    result.push(format!(
                        "image:{}",
                        outline.images[resource.0].canonical_path
                    ));
                }
                BookReadContent::Ruby { base, annotation } => {
                    result.push(format!("ruby:{base}:{annotation}"))
                }
                BookReadContent::LineBreak => result.push("line-break".into()),
                BookReadContent::SceneBreak => result.push("scene-break".into()),
                BookReadContent::Marker { label } => result.push(format!("marker:{label}")),
            }
        }
        let Some(next) = page.next else { break };
        assert!(next > start);
        start = next;
    }
    result
}

#[test]
fn real_epub2_cross_file_and_epub3_shared_file_keep_source_order() {
    for version in [2, 3] {
        let temp = Temp::new();
        let (workspace, volume) = imported(&temp, version, false, false);
        let reader = BookReader::default();
        let outline = reader.outline(&workspace, &volume).unwrap();
        assert_eq!(outline.main_chapters, 2);
        let chapter = outline
            .entries
            .iter()
            .find(|entry| entry.parent.is_none() && entry.title == "第一章　朝")
            .unwrap_or_else(|| {
                panic!(
                    "source title missing in EPUB {version}; got {:?}",
                    outline
                        .entries
                        .iter()
                        .map(|entry| &entry.title)
                        .collect::<Vec<_>>()
                )
            });
        let mut expected = vec![
            "text:第一章　朝",
            "text:朝の一段目。",
            "image:OEBPS/Images/shared.png",
            "text:朝の二段目。",
        ];
        if version == 2 {
            expected.push("text:第一章は別ファイルでも続く。");
        }
        expected.push("image:OEBPS/Images/A/same.png");
        assert_eq!(events(&reader, &outline, chapter.id, 512), expected);
        let next = outline
            .entries
            .iter()
            .find(|entry| entry.title == "第二章　夜")
            .unwrap();
        assert_eq!(
            events(&reader, &outline, next.id, 512),
            vec![
                "text:第二章　夜",
                "text:夜の一段目。",
                "image:OEBPS/Images/shared.png",
                "image:OEBPS/Images/B/same.png",
                "text:夜の二段目。"
            ]
        );
        assert_eq!(
            workspace.generation,
            reader
                .outline(&workspace, &volume)
                .unwrap()
                .context
                .as_ref()
                .unwrap()
                .workspace
                .generation
        );
        assert_eq!(
            reader.loads.load(Ordering::Relaxed),
            1,
            "navigation must not reread or re-extract the saved volume"
        );
    }
}

#[test]
fn unique_images_and_each_occurrence_keep_distinct_paths_and_positions() {
    let temp = Temp::new();
    let (workspace, volume) = imported(&temp, 3, false, false);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    assert_eq!(outline.images.len(), 4);
    assert_eq!(outline.occurrences.len(), 4);
    let repeated = outline
        .images
        .iter()
        .find(|image| image.name == "shared.png")
        .unwrap();
    assert_eq!(repeated.uses.len(), 2);
    let uses: Vec<_> = repeated
        .uses
        .iter()
        .map(|id| &outline.occurrences[id.0])
        .collect();
    assert_ne!(uses[0].source.block, uses[1].source.block);
    assert_ne!(uses[0].entry, uses[1].entry);
    assert!(
        uses.iter()
            .all(|usage| usage.entry_offset.is_some() && usage.source.start.is_some())
    );
    let same: Vec<_> = outline
        .images
        .iter()
        .filter(|image| image.name == "same.png")
        .collect();
    assert_eq!(same.len(), 2);
    assert_ne!(same[0].canonical_path, same[1].canonical_path);
    assert_ne!(same[0].object_sha256, same[1].object_sha256);
    let loose = outline
        .images
        .iter()
        .find(|image| image.name == "unassigned.png")
        .unwrap();
    assert!(loose.uses.is_empty());
    assert!(loose.unassigned_reason.is_some());
    assert!(
        loose.object_sha256.is_some(),
        "an unused declared image remains available in the immutable source store"
    );
}

#[test]
fn conflicting_labels_retain_both_navigation_name_and_original_heading() {
    let temp = Temp::new();
    let (workspace, volume) = imported(&temp, 2, false, true);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    let entry = outline
        .entries
        .iter()
        .find(|entry| entry.title.starts_with("第三章"))
        .unwrap();
    assert!(entry.evidence.contains("第三章"));
    assert!(entry.evidence.contains("第二章"));
    assert_ne!(entry.boundary_status, BookEvidenceStatus::Confirmed);
    let values = events(&reader, &outline, entry.id, 512);
    assert!(values.iter().any(|value| value == "text:第二章　夜"));
    assert_eq!(outline.main_chapters, 2);
}

#[test]
fn conflicting_nav_and_ncx_keep_unclassified_content_and_give_a_reason() {
    let bytes = edit_book(&fixtures::book(3, false, false), |entries| {
        let opf = &mut entries
            .iter_mut()
            .find(|(name, _)| name == "OEBPS/package.opf")
            .unwrap()
            .1;
        *opf=String::from_utf8(opf.clone()).unwrap().replace("</manifest>","<item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/></manifest>").replace("<spine>","<spine toc=\"ncx\">").into_bytes();
        entries.push(("OEBPS/toc.ncx".into(),br#"<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1"><head/><docTitle><text>Conflict</text></docTitle><navMap><navPoint id="one" playOrder="1"><navLabel><text>First</text></navLabel><content src="Text/book.xhtml#c2"/></navPoint><navPoint id="two" playOrder="2"><navLabel><text>Second</text></navLabel><content src="Text/book.xhtml#c1"/></navPoint></navMap></ncx>"#.to_vec()));
    });
    let temp = Temp::new();
    let (workspace, volume) = imported_bytes(&temp, &bytes);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    // ADR-003 keeps conflicting sources as alternative evidence. Neither Nav
    // nor NCX wins automatically, so this region must remain unclassified.
    assert!(outline.entries.iter().any(|entry| {
        entry.kind == BookEntryKind::Unclassified
            && entry.boundary_status == BookEvidenceStatus::NeedsReview
    }));
    let mut content = Vec::new();
    for entry in outline
        .entries
        .iter()
        .filter(|entry| entry.parent.is_none())
    {
        content.extend(events(&reader, &outline, entry.id, 512));
    }
    let first = content
        .iter()
        .position(|value| value == "text:第一章　朝")
        .unwrap();
    let second = content
        .iter()
        .position(|value| value == "text:第二章　夜")
        .unwrap();
    assert!(
        first < second,
        "saved spine order must survive conflicting navigation"
    );
    assert!(
        outline
            .entries
            .iter()
            .all(|entry| { entry.boundary_status != BookEvidenceStatus::Confirmed })
    );
    let page = reader
        .review_issues(outline.context.as_ref().unwrap(), 0, 100)
        .unwrap();
    assert!(
        page.issues
            .iter()
            .any(|issue| issue.kind == BookIssueKind::Mapping
                && issue.message.contains("mục lục")
                && (issue.message.contains("khác nhau")
                    || issue.message.contains("không thống nhất")))
    );
    assert!(
        page.issues
            .iter()
            .all(|issue| issue.entry.is_some() || issue.unlocated_reason.is_some())
    );
}

#[test]
fn a_nested_reference_reason_keeps_its_known_file_line_and_column() {
    use crate::import_codec::UnresolvedReference;
    let temp = Temp::new();
    let (workspace, volume) = imported(&temp, 3, false, false);
    let mut saved = read_saved_volume(
        &workspace.path,
        &workspace.series,
        &volume,
        Some(&workspace.generation),
    )
    .unwrap();
    let record = saved.record.as_mut().unwrap();
    let index = record.diagnostics.unresolved_resource_uses.len();
    // A projection-only probe: the verified on-disk source is never changed.
    record.diagnostics.unresolved_resource_uses.push(
        serde_json::from_value::<UnresolvedReference>(serde_json::json!({
            "kind":"Diagnostic", "data":{
                "source_path":"OEBPS/Text/book.xhtml", "location":null,
                "code":{"kind":"At", "data":{
                    "source_path":"OEBPS/Styles/book.css", "line":9, "column":5,
                    "reason":{"kind":"InvalidCss", "data":{}}
                }}
            }
        }))
        .unwrap(),
    );
    let book = projection::build(
        &workspace,
        &volume,
        saved.record,
        vec![ReviewIssue::ResourceReference(index)],
        saved.malformed_cover_marker_count,
    )
    .unwrap();
    let page = issues::page(&book, book.outline.context.as_ref().unwrap(), 0, 100).unwrap();
    let issue = &page.issues[0];
    assert!(issue.message.contains("CSS"));
    let source = issue.source.as_ref().unwrap();
    assert_eq!(source.path, "OEBPS/Styles/book.css");
    assert_eq!((source.line, source.column), (Some(9), Some(5)));
    assert!(issue.entry.is_none());
    assert!(issue.unlocated_reason.is_some());
    assert_eq!(current_generation(&workspace), workspace.generation);
}

#[test]
fn an_atomic_unit_larger_than_a_page_returns_an_explicit_limit_error() {
    let huge = format!("a{}", "\u{301}".repeat(MAX_PAGE_BYTES / 2 + 1));
    let chapter = format!(
        r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Large unit</title></head><body><h1 id="title">第一章</h1><p>{huge}</p></body></html>"#
    );
    let temp = Temp::new();
    let (workspace, volume) = imported_bytes(&temp, &zip_fixture::book(3, &chapter));
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    let context = outline.context.as_ref().unwrap();
    let entry = outline
        .entries
        .iter()
        .find(|entry| entry.chapter.is_some())
        .unwrap();
    let first = reader.read_content(context, entry.id, 0, 512).unwrap();
    assert_eq!(first.next, Some(3));
    assert!(matches!(
        reader.read_content(context, entry.id, 3, 512),
        Err(BookError::ReadLimit)
    ));
    assert_eq!(current_generation(&workspace), workspace.generation);
}

#[test]
fn review_records_keep_categories_source_or_explicit_unlocated_reason() {
    let temp = Temp::new();
    let (workspace, volume) = imported(&temp, 3, true, false);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    let context = outline.context.as_ref().unwrap();
    let mut index = 0;
    let mut total = 0;
    let mut saw_navigation = false;
    loop {
        let page = reader.review_issues(context, index, 7).unwrap();
        assert_eq!(page.total, outline.issue_records);
        for issue in &page.issues {
            assert!(!issue.message.is_empty());
            assert!(issue.entry.is_some() || issue.unlocated_reason.is_some());
            saw_navigation |= matches!(
                issue.kind,
                BookIssueKind::Navigation | BookIssueKind::Mapping
            );
        }
        total += page.issues.len();
        let Some(next) = page.next else { break };
        assert!(next > index);
        index = next;
    }
    assert!(saw_navigation);
    assert_eq!(total, outline.issue_records);
    assert_eq!(
        outline
            .issue_counts
            .iter()
            .map(|count| count.records)
            .sum::<usize>(),
        total
    );
}

#[test]
fn reparented_parts_use_final_siblings_for_text_and_image_ranges() {
    let bytes = edit_book(&fixtures::book(3, false, false), |entries| {
        let body = &mut entries
            .iter_mut()
            .find(|(name, _)| name == "OEBPS/Text/book.xhtml")
            .unwrap()
            .1;
        *body = String::from_utf8(body.clone())
            .unwrap()
            .replace(
                "<p>朝の二段目。</p>",
                "<h2 id=\"p10\">Part10</h2><p>Text10</p><h2 id=\"p30\">Part30</h2><p>Text30</p><h3 id=\"p40\">Part40</h3><p>Text40</p><img src=\"../Images/A/same.png\"/><h3 id=\"p50\">Part50</h3><p>Text50</p><h2 id=\"p60\">Part60</h2><p>Text60</p>",
            )
            .into_bytes();
        let nav = &mut entries
            .iter_mut()
            .find(|(name, _)| name == "OEBPS/nav.xhtml")
            .unwrap()
            .1;
        *nav = String::from_utf8(nav.clone())
            .unwrap()
            .replace(
                "<a href=\"Text/book.xhtml#c1\">第一章　朝</a></li>",
                "<a href=\"Text/book.xhtml#c1\">第一章　朝</a><ol><li><a href=\"Text/book.xhtml#p10\">Part10</a><ol><li><a href=\"Text/book.xhtml#p40\">Part40</a></li><li><a href=\"Text/book.xhtml#p50\">Part50</a></li></ol></li><li><a href=\"Text/book.xhtml#p30\">Part30</a></li><li><a href=\"Text/book.xhtml#p60\">Part60</a></li></ol></li>",
            )
            .into_bytes();
    });
    let temp = Temp::new();
    let (workspace, volume) = imported_bytes(&temp, &bytes);
    let before = current_generation(&workspace);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    let get = |name: &str| {
        outline
            .entries
            .iter()
            .find(|entry| entry.title == name)
            .unwrap()
    };
    let root = get("第一章　朝");
    let ten = get("Part10");
    let thirty = get("Part30");
    let forty = get("Part40");
    let fifty = get("Part50");
    let sixty = get("Part60");

    for part in [ten, thirty, forty, fifty, sixty] {
        assert_eq!(part.parent, Some(root.id));
    }
    assert_eq!(forty.boundary_status, BookEvidenceStatus::NeedsReview);
    assert!(ten.unit_count > 0);
    assert_eq!(forty.image_uses.len(), 1);
    assert_eq!(thirty.image_uses.len(), 0);
    assert_eq!(fifty.image_uses.len(), 0);

    let got10 = events(&reader, &outline, ten.id, 512);
    let got30 = events(&reader, &outline, thirty.id, 512);
    let got40 = events(&reader, &outline, forty.id, 512);
    let got50 = events(&reader, &outline, fifty.id, 512);
    assert!(got10.iter().any(|item| item == "text:Text10"));
    assert!(!got10.iter().any(|item| item.contains("Text30")));
    assert!(got30.iter().any(|item| item == "text:Text30"));
    assert!(
        !got30
            .iter()
            .any(|item| item.contains("Part40") || item.contains("Part50"))
    );
    assert!(!got30.iter().any(|item| item.starts_with("image:")));
    assert!(got40.iter().any(|item| item == "text:Text40"));
    assert!(
        got40
            .iter()
            .any(|item| item == "image:OEBPS/Images/A/same.png")
    );
    assert!(
        !got40
            .iter()
            .any(|item| item.contains("Part50") || item.contains("Text50"))
    );
    assert!(got50.iter().any(|item| item == "text:Text50"));
    assert!(!got50.iter().any(|item| item.starts_with("image:")));
    assert_eq!(current_generation(&workspace), before);
}

#[test]
fn reparenting_a_part_rechecks_nested_descendant_bounds() {
    let bytes = edit_book(&fixtures::book(3, false, false), |entries| {
        let body = &mut entries
            .iter_mut()
            .find(|(name, _)| name == "OEBPS/Text/book.xhtml")
            .unwrap()
            .1;
        *body = String::from_utf8(body.clone())
            .unwrap()
            .replace(
                "<p>朝の二段目。</p>",
                "<h2 id=\"p10\">Part10</h2><p>Text10</p><h2 id=\"p30\">Part30</h2><p>Text30</p><h3 id=\"p40\">Part40</h3><p>Text40</p><h3 id=\"p50\">Part50</h3><p>Text50</p><h3 id=\"p45\">Part45</h3><p>Text45</p><h2 id=\"p60\">Part60</h2><p>Text60</p>",
            )
            .into_bytes();
        let nav = &mut entries
            .iter_mut()
            .find(|(name, _)| name == "OEBPS/nav.xhtml")
            .unwrap()
            .1;
        *nav = String::from_utf8(nav.clone())
            .unwrap()
            .replace(
                "<a href=\"Text/book.xhtml#c1\">第一章　朝</a></li>",
                "<a href=\"Text/book.xhtml#c1\">第一章　朝</a><ol><li><a href=\"Text/book.xhtml#p10\">Part10</a><ol><li><a href=\"Text/book.xhtml#p40\">Part40</a><ol><li><a href=\"Text/book.xhtml#p45\">Part45</a></li></ol></li><li><a href=\"Text/book.xhtml#p50\">Part50</a></li></ol></li><li><a href=\"Text/book.xhtml#p30\">Part30</a></li><li><a href=\"Text/book.xhtml#p60\">Part60</a></li></ol></li>",
            )
            .into_bytes();
    });
    let temp = Temp::new();
    let (workspace, volume) = imported_bytes(&temp, &bytes);
    let reader = BookReader::default();
    let outline = reader.outline(&workspace, &volume).unwrap();
    let get = |name: &str| {
        outline
            .entries
            .iter()
            .find(|entry| entry.title == name)
            .unwrap()
    };
    let root = get("第一章　朝");
    let thirty = get("Part30");
    let forty = get("Part40");
    let fifty = get("Part50");
    let forty_five = get("Part45");
    let sixty = get("Part60");

    for part in [thirty, forty, fifty, forty_five, sixty] {
        assert_eq!(part.parent, Some(root.id));
    }
    assert_eq!(forty.boundary_status, BookEvidenceStatus::NeedsReview);
    assert_eq!(forty_five.boundary_status, BookEvidenceStatus::NeedsReview);
    assert!(forty.unit_count > 0);
    assert!(fifty.unit_count > 0);
    assert!(forty_five.unit_count > 0);
    let got30 = events(&reader, &outline, thirty.id, 512);
    let got40 = events(&reader, &outline, forty.id, 512);
    let got50 = events(&reader, &outline, fifty.id, 512);
    let got45 = events(&reader, &outline, forty_five.id, 512);
    assert!(
        !got30
            .iter()
            .any(|item| item.contains("Part40") || item.contains("Part45"))
    );
    assert!(
        !got40
            .iter()
            .any(|item| item.contains("Part50") || item.contains("Part45"))
    );
    assert!(!got50.iter().any(|item| item.contains("Part45")));
    assert!(got45.iter().any(|item| item == "text:Text45"));
    assert!(!got45.iter().any(|item| item.contains("Part60")));
}
