//! Real 2-volume EPUB + SQLite outbox integration tests for EditorService (CP02-B04 / CP02-B05).
#[allow(dead_code)]
#[path = "../src/editor_service.rs"]
mod editor_service;
#[allow(dead_code, unused_imports)]
#[path = "../src/epub_dialog.rs"]
mod epub_dialog;
#[allow(dead_code, unused_imports)]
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

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use editor_service::EditorService;
use import_service::ImportService;
use nt_application::revision::{
    OutboxJobStatus, SyncConflictChoice, SyncConflictDecision, SyncUnitResolution,
};
use nt_application::workspace::create_workspace;
use nt_storage::{SqliteRevisionReader, SqliteWorkspaceRepository};
use nt_tui::{
    BookWorkspace, EditorCommands, EditorConfirmSyncRequest, EditorSaveError, EditorSaveRequest,
    VolumeCommands,
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nt-editor-service-int-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cp02_b04_b05_editor_service_two_volumes_real_title_outbox_preserve_and_competing_save() {
    let temp = Temp::new();
    let root = temp.0.join("series-editor");
    let created = create_workspace(&SqliteWorkspaceRepository, &root).unwrap();
    let mut workspace = BookWorkspace {
        path: root.clone(),
        series: created.series.id,
        generation: created.current_generation,
    };

    let service = Arc::new(ImportService::default());
    let epub1 = temp.0.join("Vol1_Moon.epub");
    let epub2 = temp.0.join("Vol2_Star.epub");
    std::fs::write(&epub1, fixtures::book(3, false, false)).unwrap();
    std::fs::write(&epub2, fixtures::book(2, false, false)).unwrap();

    let imp1 = service.import_epub(&workspace, &epub1).unwrap();
    workspace.generation = imp1.generation;
    let imp2 = service.import_epub(&workspace, &epub2).unwrap();
    workspace.generation = imp2.generation;

    let catalog = service.catalog(&workspace).unwrap();
    assert_eq!(catalog.volumes.len(), 2);

    let editor = EditorService::new(Arc::clone(&service));
    let v1 = editor.load_volume(&root, &imp1.volume).unwrap();
    let v2 = editor.load_volume(&root, &imp2.volume).unwrap();

    let expected_title1 = catalog
        .volumes
        .iter()
        .find(|v| v.id == imp1.volume)
        .unwrap()
        .title
        .clone();
    assert_eq!(v1.volume_title, expected_title1);
    assert!(!v1.chapters.is_empty());
    assert!(!v2.chapters.is_empty());

    // Per-volume outbox draft path separation:
    let md1 = v1.chapters[0].default_markdown_path.clone().unwrap();
    let md2 = v2.chapters[0].default_markdown_path.clone().unwrap();
    assert!(md1.starts_with(&format!("drafts/{}/", imp1.volume.as_str())));
    assert!(md2.starts_with(&format!("drafts/{}/", imp2.volume.as_str())));
    assert_ne!(md1, md2);

    let ch = &v1.chapters[0];
    let u0 = ch
        .units
        .iter()
        .find(|u| u.is_editable())
        .expect("editable unit");

    // First real save writes revision AND flushes Markdown projection via outbox!
    let saved1 = editor
        .save_revision(EditorSaveRequest {
            workspace_root: root.clone(),
            volume_id: imp1.volume.clone(),
            chapter_anchor: ch.chapter_anchor.clone(),
            unit_key: u0.unit_key.clone().unwrap(),
            unit_id: u0.unit_id.unwrap(),
            parent_revision_id: u0.current_revision_id.clone(),
            expected_parent_generation: v1.generation_id.clone(),
            new_vi_text: "Bản dịch chương 1".to_owned(),
            reason: "editor-int-test".to_owned(),
        })
        .unwrap();
    assert_eq!(saved1.notice, OutboxJobStatus::Completed.user_notice());
    let disk_path = root.join(&md1);
    assert!(disk_path.exists(), "outbox must project {md1} on disk");
    let projected_text = std::fs::read_to_string(&disk_path).unwrap();
    assert!(projected_text.contains("Bản dịch chương 1"));

    // Competing save using stale generation returns CompetingUpdate with fresh snapshot!
    let err = editor
        .save_revision(EditorSaveRequest {
            workspace_root: root.clone(),
            volume_id: imp1.volume.clone(),
            chapter_anchor: ch.chapter_anchor.clone(),
            unit_key: u0.unit_key.clone().unwrap(),
            unit_id: u0.unit_id.unwrap(),
            parent_revision_id: u0.current_revision_id.clone(),
            expected_parent_generation: v1.generation_id,
            new_vi_text: "Bản cạnh tranh".to_owned(),
            reason: "stale-gen".to_owned(),
        })
        .unwrap_err();
    match err {
        EditorSaveError::CompetingUpdate {
            latest_generation_id,
            latest_revision_id,
            current_text,
            ..
        } => {
            assert_eq!(latest_generation_id, saved1.new_generation_id);
            assert_eq!(latest_revision_id, Some(saved1.revision_id.clone()));
            assert_eq!(current_text, "Bản dịch chương 1");
        }
        other => panic!("expected CompetingUpdate, got {other:?}"),
    }

    // External edit to Markdown file BEFORE next Editor save must preserve disk bytes (DeferredConflict)!
    let ext_edited = projected_text.replace("Bản dịch chương 1", "Bản sửa tay ngoài đĩa");
    std::fs::write(&disk_path, ext_edited.as_bytes()).unwrap();

    let saved2 = editor
        .save_revision(EditorSaveRequest {
            workspace_root: root.clone(),
            volume_id: imp1.volume.clone(),
            chapter_anchor: ch.chapter_anchor.clone(),
            unit_key: u0.unit_key.clone().unwrap(),
            unit_id: u0.unit_id.unwrap(),
            parent_revision_id: Some(saved1.revision_id.clone()),
            expected_parent_generation: saved1.new_generation_id,
            new_vi_text: "Bản Editor r2".to_owned(),
            reason: "concurrent-disk".to_owned(),
        })
        .unwrap();
    assert_eq!(
        saved2.notice,
        OutboxJobStatus::DeferredConflict.user_notice()
    );
    assert_eq!(std::fs::read_to_string(&disk_path).unwrap(), ext_edited);

    // 3-way Markdown preview detects conflict and allows confirm_markdown_sync to resolve!
    let preview = editor
        .preview_markdown_sync(&root, &imp1.volume, &md1)
        .unwrap();
    let plan = preview
        .unit_plans
        .iter()
        .find(|p| p.unit_id == u0.unit_id.unwrap())
        .unwrap();
    assert_eq!(plan.resolution, SyncUnitResolution::Conflict);

    let confirmed = editor
        .confirm_markdown_sync(EditorConfirmSyncRequest {
            workspace_root: root.clone(),
            expected_parent_generation: preview.generation_id,
            volume_id: imp1.volume.clone(),
            projection_id: preview.projection_id,
            relative_path: md1,
            expected_disk_sha256: preview.disk_sha256,
            unit_expectations: preview
                .unit_plans
                .iter()
                .map(|p| (p.unit_id, p.current_revision_id.clone()))
                .collect(),
            conflict_decisions: vec![SyncConflictDecision {
                unit_id: u0.unit_id.unwrap(),
                choice: SyncConflictChoice::UseUserDisk,
            }],
            relink_assignments: Vec::new(),
            update_disk_projection: true,
        })
        .unwrap();
    assert!(!confirmed.created_revisions.is_empty());

    let mut reader = SqliteRevisionReader::open(&root).unwrap();
    let snap = reader.begin_snapshot().unwrap();
    let final_unit = snap
        .read_unit_snapshot(&imp1.volume, &u0.unit_id.unwrap())
        .unwrap()
        .unwrap();
    snap.finish().unwrap();
    assert_eq!(final_unit.current.body_utf8, "Bản sửa tay ngoài đĩa");
}
