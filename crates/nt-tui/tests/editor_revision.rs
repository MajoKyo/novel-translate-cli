//! V-07 contract tests: UI-04 Editor reading, multiline compose, key routing, async guard,
//! 3-way conflict resolution, multi-candidate marker relinking, and UI-10 Phase 06 badges.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use crossterm::event::{KeyCode, KeyModifiers};
use nt_application::revision::{
    AuthorKind, BlockUnitRange, GenerationId, ProjectionId, QualityState, RelinkCandidate,
    RelinkChoice, RelinkSegment, RelinkSegmentReason, RevisionAuthor, RevisionHistoryEntry,
    RevisionId, SourceScopeAnchor, SyncConflictChoice, SyncMarkdownConfirmOutcome,
    SyncMarkdownPreviewOutcome, SyncUnitPlan, SyncUnitResolution, ThreeAxisState,
    TranslationUnitId, TranslationUnitKey, TranslationUnitKind, VolumeId, body_object_reference,
};
use nt_tui::editor::{
    EditorChapterSeed, EditorCommands, EditorConfirmSyncRequest, EditorRubySpan, EditorSaveError,
    EditorSaveOutcome, EditorSaveRequest, EditorShellSession, EditorUnitView, EditorVolumeData,
};

#[derive(Default)]
struct FakeEditorBackend {
    volumes: Mutex<BTreeMap<String, EditorVolumeData>>,
    history: Mutex<BTreeMap<TranslationUnitId, Vec<RevisionHistoryEntry>>>,
    save_calls: Mutex<Vec<EditorSaveRequest>>,
    confirm_calls: Mutex<Vec<EditorConfirmSyncRequest>>,
    confirm_created_units: Mutex<Vec<TranslationUnitId>>,
    preview_reply: Mutex<Option<SyncMarkdownPreviewOutcome>>,
    competing_save_reply: Mutex<Option<EditorSaveError>>,
    fail_load_volumes: Mutex<bool>,
    load_calls: Mutex<usize>,
    gate: Arc<(Mutex<bool>, Condvar)>,
}

impl FakeEditorBackend {
    fn hold_saves(&self) {
        *self.gate.0.lock().unwrap() = true;
    }

    fn release_saves(&self) {
        let mut locked = self.gate.0.lock().unwrap();
        *locked = false;
        self.gate.1.notify_all();
    }
}

impl EditorCommands for FakeEditorBackend {
    fn load_volume(
        &self,
        _workspace_root: &Path,
        volume_id: &VolumeId,
    ) -> Result<EditorVolumeData, String> {
        *self.load_calls.lock().unwrap() += 1;
        if *self.fail_load_volumes.lock().unwrap() {
            return Err("Lỗi giả lập khi tải tập".to_owned());
        }
        self.volumes
            .lock()
            .unwrap()
            .get(volume_id.as_str())
            .cloned()
            .ok_or_else(|| "volume not found".to_owned())
    }

    fn load_history(
        &self,
        _workspace_root: &Path,
        _volume_id: &VolumeId,
        unit_id: &TranslationUnitId,
    ) -> Result<Vec<RevisionHistoryEntry>, String> {
        Ok(self
            .history
            .lock()
            .unwrap()
            .get(unit_id)
            .cloned()
            .unwrap_or_default())
    }

    fn save_revision(
        &self,
        request: EditorSaveRequest,
    ) -> Result<EditorSaveOutcome, EditorSaveError> {
        {
            let mut held = self.gate.0.lock().unwrap();
            while *held {
                held = self.gate.1.wait(held).unwrap();
            }
        }
        if let Some(err) = self.competing_save_reply.lock().unwrap().take() {
            return Err(err);
        }
        let n = {
            let mut calls = self.save_calls.lock().unwrap();
            calls.push(request.clone());
            calls.len()
        };
        let rev_id = RevisionId::parse(format!("e{:031x}", n + 10)).unwrap();
        let gen_id = GenerationId::parse(format!("f{:031x}", n + 10)).unwrap();
        Ok(EditorSaveOutcome {
            new_generation_id: gen_id,
            revision_id: rev_id,
            unit_id: request.unit_id,
            quality_state: QualityState::PendingReview,
            notice: "Đã lưu revision mới (Chờ kiểm duyệt)".to_owned(),
        })
    }

    fn preview_markdown_sync(
        &self,
        _workspace_root: &Path,
        _volume_id: &VolumeId,
        _relative_path: &str,
    ) -> Result<SyncMarkdownPreviewOutcome, String> {
        self.preview_reply
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| "no sync preview configured".to_owned())
    }

    fn confirm_markdown_sync(
        &self,
        request: EditorConfirmSyncRequest,
    ) -> Result<SyncMarkdownConfirmOutcome, String> {
        self.confirm_calls.lock().unwrap().push(request);
        let override_units = self.confirm_created_units.lock().unwrap().clone();
        let rev_id = RevisionId::parse("e0000000000000000000000000000099").unwrap();
        let created_revisions = if override_units.is_empty() {
            vec![(TranslationUnitId::from_bytes([1; 32]), rev_id)]
        } else {
            override_units
                .into_iter()
                .map(|uid| (uid, rev_id.clone()))
                .collect()
        };
        Ok(SyncMarkdownConfirmOutcome {
            generation: nt_application::volume_import::GenerationCommitResult {
                generation_id: GenerationId::parse("f0000000000000000000000000000099").unwrap(),
                replayed: false,
            },
            created_revisions,
            new_projection_id: None,
            disk_file_updated: true,
        })
    }
}

fn make_unit(
    scope: SourceScopeAnchor,
    seed: u8,
    label: &str,
    jp: &str,
    vi: Option<&str>,
    rev_num: Option<u128>,
    ruby: Vec<EditorRubySpan>,
) -> EditorUnitView {
    let key = TranslationUnitKey {
        scope,
        kind: TranslationUnitKind::Body,
        unit_ranges: vec![BlockUnitRange {
            canonical_path: "OEBPS/ch01.xhtml".to_owned(),
            block_id: nt_application::volume_import::source_range::SourceBlockId::from_bytes(
                [seed; 32],
            ),
            start: 0,
            end: 10,
        }],
    };
    let unit_id = key.derive_unit_id().unwrap();
    let rev = rev_num.map(|n| RevisionId::parse(format!("b{:031x}", n)).unwrap());
    let state = rev
        .clone()
        .map(|r| ThreeAxisState::new_for_revision(r, true));
    EditorUnitView {
        unit_key: Some(key),
        unit_id: Some(unit_id),
        order_label: label.to_owned(),
        source_jp: jp.to_owned(),
        ruby_spans: ruby,
        current_revision_id: rev,
        current_vi: vi.map(str::to_owned),
        state,
        outbox_notice: None,
        edit_blocked_reason: None,
    }
}

fn make_anchorless_unit(label: &str, jp: &str) -> EditorUnitView {
    EditorUnitView {
        unit_key: None,
        unit_id: None,
        order_label: label.to_owned(),
        source_jp: jp.to_owned(),
        ruby_spans: Vec::new(),
        current_revision_id: None,
        current_vi: None,
        state: None,
        outbox_notice: None,
        edit_blocked_reason: Some(
            "Đoạn nguyên tác thiếu block/range trong mapping nên chỉ xem (không lưu revision)."
                .to_owned(),
        ),
    }
}

fn sample_backend() -> (Arc<FakeEditorBackend>, VolumeId, VolumeId, EditorUnitView) {
    let backend = Arc::new(FakeEditorBackend::default());
    let series =
        nt_application::revision::SeriesId::parse("00000000000000000000000000000001").unwrap();
    let vol1 = VolumeId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
    let vol2 = VolumeId::parse("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").unwrap();

    let scope1 = SourceScopeAnchor {
        series_id: series.clone(),
        volume_id: vol1.clone(),
        epub_sha256: [1; 32],
        parser_version: "p1".to_owned(),
        mapping_version: [2; 32],
    };
    let u0 = make_unit(
        scope1.clone(),
        1,
        "Đoạn 1",
        "魔法の夜が始まる。",
        None,
        None,
        vec![EditorRubySpan {
            surface: "魔法".to_owned(),
            reading: "まほう".to_owned(),
        }],
    );
    let u1 = make_unit(
        scope1.clone(),
        2,
        "Đoạn 2",
        "月明かりの下で。",
        Some("Dưới ánh trăng."),
        Some(1),
        Vec::new(),
    );

    let scope2 = SourceScopeAnchor {
        series_id: series.clone(),
        volume_id: vol2.clone(),
        epub_sha256: [3; 32],
        parser_version: "p1".to_owned(),
        mapping_version: [4; 32],
    };
    let u2 = make_unit(
        scope2,
        3,
        "Đoạn 1",
        "第二巻の序章。",
        None,
        None,
        Vec::new(),
    );

    backend.history.lock().unwrap().insert(
        u1.unit_id.unwrap(),
        vec![RevisionHistoryEntry {
            revision_id: RevisionId::parse(format!("b{:031x}", 1)).unwrap(),
            parent_revision_id: None,
            generation_id: GenerationId::parse(format!("d{:031x}", 1)).unwrap(),
            body_object: body_object_reference("Dưới ánh trăng."),
            body_utf8: "Dưới ánh trăng.".to_owned(),
            author: RevisionAuthor {
                kind: AuthorKind::Human,
                label: "owner".to_owned(),
            },
            reason: "initial-draft".to_owned(),
            quality_state: QualityState::PendingReview,
            created_at_utc_ms: 100,
        }],
    );

    let mut vols = backend.volumes.lock().unwrap();
    vols.insert(
        vol1.as_str().to_owned(),
        EditorVolumeData {
            workspace_root: PathBuf::from("/tmp/ws"),
            series_id: series.clone(),
            generation_id: GenerationId::parse("d0000000000000000000000000000001").unwrap(),
            volume_id: vol1.clone(),
            volume_title: "Tập 1".to_owned(),
            chapters: vec![EditorChapterSeed {
                volume_id: vol1.clone(),
                chapter_anchor: "ch-0001".to_owned(),
                chapter_title: "Chương 1".to_owned(),
                document_id: "vol1:ch-0001".to_owned(),
                default_markdown_path: Some("chapters/ch-0001.md".to_owned()),
                units: vec![u0.clone(), u1.clone()],
            }],
        },
    );
    vols.insert(
        vol2.as_str().to_owned(),
        EditorVolumeData {
            workspace_root: PathBuf::from("/tmp/ws"),
            series_id: series,
            generation_id: GenerationId::parse("d0000000000000000000000000000001").unwrap(),
            volume_id: vol2.clone(),
            volume_title: "Tập 2".to_owned(),
            chapters: vec![EditorChapterSeed {
                volume_id: vol2.clone(),
                chapter_anchor: "ch-0001".to_owned(),
                chapter_title: "Mở đầu Tập 2".to_owned(),
                document_id: "vol2:ch-0001".to_owned(),
                default_markdown_path: None,
                units: vec![u2],
            }],
        },
    );
    drop(vols);
    (backend, vol1, vol2, u0)
}

fn wait_for_poll(session: &mut EditorShellSession) {
    for _ in 0..40 {
        if session.poll() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn tc11_reads_source_ruby_honestly_and_history_is_read_only_across_resizes_and_switches() {
    let (backend, vol1, vol2, _u0) = sample_backend();
    let mut session = EditorShellSession::new(backend.clone());
    session.open_volume(PathBuf::from("/tmp/ws"), vol1.clone(), Some(0));
    wait_for_poll(&mut session);

    let wide = session.render(160, 45);
    assert!(wide.contains("魔法の夜が始まる。"), "WIDE:\n{wide}");
    assert!(wide.contains("魔法[まほう]"));
    assert!(wide.contains("Chưa có bản dịch"));
    assert!(!wide.contains("Đang phát triển"));

    // Select Unit 2, inspect read-only revision history without mutating DB.
    session.send_key(KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(session.snapshot().selected_unit, 1);
    session.send_key(KeyCode::Char('h'), KeyModifiers::NONE);
    wait_for_poll(&mut session);
    let hist = session.render(120, 40);
    assert!(hist.contains("Chỉ đọc"));
    assert!(hist.contains("initial-draft"));
    assert!(backend.save_calls.lock().unwrap().is_empty());

    // Esc exits history to Editor (not Overview).
    session.send_key(KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(session.snapshot().screen_title, "Editor");
    assert!(!session.snapshot().history_open);

    // Switch to vol2, resize to 80x24 minimum, switch back to vol1 -> preserves unit 1 selection!
    session.open_volume(PathBuf::from("/tmp/ws"), vol2, Some(0));
    wait_for_poll(&mut session);
    let small = session.render(80, 24);
    assert!(small.contains("第二巻の序章。"));

    session.open_volume(PathBuf::from("/tmp/ws"), vol1, Some(0));
    wait_for_poll(&mut session);
    assert_eq!(session.snapshot().selected_unit, 1);
}

#[test]
fn tc12_compose_routing_preserves_digits_slash_enter_ime_and_overlays_without_losing_draft() {
    let (backend, vol1, _, _) = sample_backend();
    let mut session = EditorShellSession::new(backend.clone());
    session.open_volume(PathBuf::from("/tmp/ws"), vol1, Some(0));
    wait_for_poll(&mut session);

    session.send_key(KeyCode::Char('e'), KeyModifiers::NONE);
    assert!(session.snapshot().composing);
    assert!(session.snapshot().text_input_active);

    // Digits 1-4, '/', Japanese IME, Vietnamese IME, Enter MUST all insert into compose box!
    for ch in ['1', '4', '/', '魔', ' ', 'Đ', 'ê', 'm'] {
        session.send_key(KeyCode::Char(ch), KeyModifiers::NONE);
    }
    session.send_key(KeyCode::Enter, KeyModifiers::NONE);
    for ch in ['2', '3', 't', 'h', 'ơ'] {
        session.send_key(KeyCode::Char(ch), KeyModifiers::NONE);
    }
    assert_eq!(session.snapshot().screen_title, "Editor");
    assert_eq!(
        session.snapshot().draft_text.as_deref(),
        Some("14/魔 Đêm\n23thơ")
    );

    // Opening Help (F1) / Palette (Ctrl+P) / Shaula (F3) keeps draft & Editor intact.
    session.send_key(KeyCode::F(1), KeyModifiers::NONE);
    session.send_key(KeyCode::Esc, KeyModifiers::NONE);
    session.send_key(KeyCode::Char('p'), KeyModifiers::CONTROL);
    let palette_screen = session.render(120, 40);
    assert!(palette_screen.contains("Phase 06"));
    session.send_key(KeyCode::Esc, KeyModifiers::NONE);
    session.send_key(KeyCode::F(3), KeyModifiers::NONE);
    assert_eq!(
        session.snapshot().draft_text.as_deref(),
        Some("14/魔 Đêm\n23thơ")
    );

    // Esc exits compose mode cleanly WITHOUT leaving Editor or erasing unsaved draft!
    session.send_key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(!session.snapshot().composing);
    assert_eq!(session.snapshot().screen_title, "Editor");
    assert!(session.snapshot().draft_dirty);
    assert_eq!(
        session.snapshot().draft_text.as_deref(),
        Some("14/魔 Đêm\n23thơ")
    );
}

#[test]
fn tc12_async_late_reply_tuple_guard_does_not_overwrite_newer_unsaved_typing() {
    let (backend, vol1, _, _) = sample_backend();
    backend.hold_saves();

    let mut session = EditorShellSession::new(backend.clone());
    session.open_volume(PathBuf::from("/tmp/ws"), vol1, Some(0));
    wait_for_poll(&mut session);

    session.send_key(KeyCode::Char('e'), KeyModifiers::NONE);
    for ch in ['B', 'ả', 'n', ' ', '1'] {
        session.send_key(KeyCode::Char(ch), KeyModifiers::NONE);
    }
    // Trigger background Save at draft version V1 while save worker is blocked.
    session.send_key(KeyCode::Char('s'), KeyModifiers::CONTROL);
    let v1 = session.snapshot().draft_version.unwrap();

    // User continues typing BEFORE background Save finishes!
    for ch in [' ', '+', ' ', 'm', 'ớ', 'i'] {
        session.send_key(KeyCode::Char(ch), KeyModifiers::NONE);
    }
    assert!(session.snapshot().draft_version.unwrap() > v1);
    assert!(session.snapshot().draft_dirty);

    // Unblock worker reply for V1.
    backend.release_saves();
    wait_for_poll(&mut session);

    // Newer draft text and dirty=true MUST survive the late reply!
    assert_eq!(
        session.snapshot().draft_text.as_deref(),
        Some("Bản 1 + mới")
    );
    assert!(session.snapshot().draft_dirty);
}

#[test]
fn tc12_conflict_and_multi_candidate_relink_require_explicit_selection_and_ui10_is_phase06() {
    let (backend, vol1, _, u0) = sample_backend();
    let u0_id = u0.unit_id.unwrap();
    let u1_id = backend.volumes.lock().unwrap()[vol1.as_str()].chapters[0].units[1]
        .unit_id
        .unwrap();

    *backend.preview_reply.lock().unwrap() = Some(SyncMarkdownPreviewOutcome {
        projection_id: ProjectionId::from_bytes([9; 32]),
        chapter_anchor: "ch-0001".to_owned(),
        relative_path: "chapters/ch-0001.md".to_owned(),
        disk_sha256: [7; 32],
        generation_id: GenerationId::parse("d0000000000000000000000000000001").unwrap(),
        unit_plans: vec![SyncUnitPlan {
            unit_id: u1_id,
            kind: TranslationUnitKind::Body,
            base_revision_id: RevisionId::parse("b0000000000000000000000000000001").unwrap(),
            current_revision_id: RevisionId::parse("b0000000000000000000000000000002").unwrap(),
            base_text: "Gốc".to_owned(),
            user_text: "Bản Đĩa".to_owned(),
            current_text: "Bản DB".to_owned(),
            resolution: SyncUnitResolution::Conflict,
        }],
        relink_segments: vec![RelinkSegment {
            segment_key: "orphan:0".to_owned(),
            start_line: 12,
            end_line: 14,
            hint_unit_id: None,
            reason: RelinkSegmentReason::OrphanOutsideMarkers,
            text: "Đoạn mất marker cần gắn lại".to_owned(),
            candidates: vec![
                RelinkCandidate {
                    unit_id: u0_id,
                    kind: TranslationUnitKind::Body,
                    current_revision_id: RevisionId::parse("b0000000000000000000000000000001")
                        .unwrap(),
                    base_text: "base0".to_owned(),
                    current_text: "Ứng viên 0".to_owned(),
                    is_missing_from_file: true,
                },
                RelinkCandidate {
                    unit_id: u1_id,
                    kind: TranslationUnitKind::Body,
                    current_revision_id: RevisionId::parse("b0000000000000000000000000000002")
                        .unwrap(),
                    base_text: "base1".to_owned(),
                    current_text: "Ứng viên 1".to_owned(),
                    is_missing_from_file: true,
                },
            ],
        }],
        marker_issues: Vec::new(),
    });

    let mut session = EditorShellSession::new(backend.clone());
    session.open_volume(PathBuf::from("/tmp/ws"), vol1, Some(0));
    wait_for_poll(&mut session);

    session.send_key(KeyCode::Char('y'), KeyModifiers::NONE);
    wait_for_poll(&mut session);
    let rendered = session.render(120, 40);
    assert!(rendered.contains("Bản Đĩa"));
    assert!(rendered.contains("Bản DB"));
    assert!(rendered.contains("Chọn 1 trong 2 ứng viên đích"));

    // Confirm before explicit selection must fail cleanly and NOT commit!
    session.send_key(KeyCode::Enter, KeyModifiers::NONE);
    assert!(backend.confirm_calls.lock().unwrap().is_empty());

    // Select conflict option (item 0 -> Space -> UseUserDisk), move down to relink, pick candidate 2!
    session.send_key(KeyCode::Char(' '), KeyModifiers::NONE);
    session.send_key(KeyCode::Down, KeyModifiers::NONE);
    session.send_key(KeyCode::Right, KeyModifiers::NONE);
    session.send_key(KeyCode::Right, KeyModifiers::NONE);
    session.send_key(KeyCode::Enter, KeyModifiers::NONE);
    wait_for_poll(&mut session);

    let confirms = backend.confirm_calls.lock().unwrap();
    assert_eq!(confirms.len(), 1);
    assert_eq!(
        confirms[0].conflict_decisions[0].choice,
        SyncConflictChoice::UseUserDisk
    );
    assert_eq!(
        confirms[0].relink_assignments[0].choice,
        RelinkChoice::AssignUnit(u1_id)
    );
    drop(confirms);

    // In Normal mode, digit '3' routes to Context group where Skills UI is Phase 06 (PR-05)!
    session.send_key(KeyCode::Char('3'), KeyModifiers::NONE);
    let skills = session.render(120, 40);
    assert!(skills.contains("Đang phát triển · Phase 06"));
    assert!(!skills.contains("Đang phát triển · Phase 03"));
}

#[test]
fn cp02_b03_failed_volume_load_stops_retry_spam_and_steady_ticks_keep_chapter() {
    let (backend, vol1, _, u0) = sample_backend();
    // Give vol1 two chapters so chapter switch can be tested across ticks.
    backend
        .volumes
        .lock()
        .unwrap()
        .get_mut(vol1.as_str())
        .unwrap()
        .chapters
        .push(EditorChapterSeed {
            volume_id: vol1.clone(),
            chapter_anchor: "ch-0002".to_owned(),
            chapter_title: "Chương 2".to_owned(),
            document_id: "vol1:ch-0002".to_owned(),
            default_markdown_path: None,
            units: vec![u0],
        });

    *backend.fail_load_volumes.lock().unwrap() = true;
    let mut session = EditorShellSession::new(backend.clone());
    session.open_volume(PathBuf::from("/tmp/ws"), vol1.clone(), Some(0));
    wait_for_poll(&mut session);
    for _ in 0..5 {
        session.open_volume(PathBuf::from("/tmp/ws"), vol1.clone(), Some(0));
    }
    assert_eq!(*backend.load_calls.lock().unwrap(), 1);
    let err_ui = session.render(120, 40);
    assert!(err_ui.contains("Thử tải lại (r)"), "ERR UI:\n{err_ui}");

    *backend.fail_load_volumes.lock().unwrap() = false;
    session.send_key(KeyCode::Char('r'), KeyModifiers::NONE);
    wait_for_poll(&mut session);
    assert_eq!(*backend.load_calls.lock().unwrap(), 2);

    session.send_key(KeyCode::Char(']'), KeyModifiers::NONE);
    assert_eq!(session.snapshot().active_chapter_idx, 1);
    session.open_volume(PathBuf::from("/tmp/ws"), vol1, Some(0));
    assert_eq!(session.snapshot().active_chapter_idx, 1);
}

#[test]
fn cp02_b04_anchorless_paragraph_renders_readonly_and_blocks_compose_or_save() {
    let (backend, vol1, _, _) = sample_backend();
    backend
        .volumes
        .lock()
        .unwrap()
        .get_mut(vol1.as_str())
        .unwrap()
        .chapters[0]
        .units
        .push(make_anchorless_unit("Đoạn 3", "範囲外の一文。"));

    let mut session = EditorShellSession::new(backend.clone());
    session.open_volume(PathBuf::from("/tmp/ws"), vol1, Some(0));
    wait_for_poll(&mut session);
    session.send_key(KeyCode::Down, KeyModifiers::NONE);
    session.send_key(KeyCode::Down, KeyModifiers::NONE);
    let rendered = session.render(120, 40);
    assert!(rendered.contains("範囲外の一文。"));
    assert!(rendered.contains("Chỉ đọc"));

    session.send_key(KeyCode::Char('e'), KeyModifiers::NONE);
    assert!(!session.snapshot().composing);
    session.send_key(KeyCode::Char('s'), KeyModifiers::CONTROL);
    assert!(backend.save_calls.lock().unwrap().is_empty());
}

#[test]
fn cp02_b05_competing_save_opens_3way_conflict_and_resolves_keep_or_overwrite() {
    let (backend, vol1, _, u0) = sample_backend();
    let u0_id = u0.unit_id.unwrap();
    let latest_gen = GenerationId::parse("a0000000000000000000000000000077").unwrap();
    let latest_rev = RevisionId::parse("c0000000000000000000000000000077").unwrap();

    *backend.competing_save_reply.lock().unwrap() = Some(EditorSaveError::CompetingUpdate {
        latest_generation_id: latest_gen.clone(),
        latest_revision_id: Some(latest_rev.clone()),
        base_text: Some("Bản gốc".to_owned()),
        current_text: "Bản DB mới từ người khác".to_owned(),
        detail: "Cạnh tranh generation".to_owned(),
    });

    let mut session = EditorShellSession::new(backend.clone());
    session.open_volume(PathBuf::from("/tmp/ws"), vol1, Some(0));
    wait_for_poll(&mut session);
    session.send_key(KeyCode::Char('e'), KeyModifiers::NONE);
    for ch in ['N', 'h', 'á', 'p'] {
        session.send_key(KeyCode::Char(ch), KeyModifiers::NONE);
    }
    session.send_key(KeyCode::Char('s'), KeyModifiers::CONTROL);
    wait_for_poll(&mut session);

    assert!(session.snapshot().save_conflict_open);
    let conflict_ui = session.render(120, 40);
    assert!(conflict_ui.contains("Bản gốc"));
    assert!(conflict_ui.contains("Nháp"));
    assert!(conflict_ui.contains("Bản DB mới từ người khác"));

    // Select overwrite (Right -> Enter) to retry with latest generation + parent revision!
    session.send_key(KeyCode::Right, KeyModifiers::NONE);
    session.send_key(KeyCode::Enter, KeyModifiers::NONE);
    wait_for_poll(&mut session);
    assert!(!session.snapshot().save_conflict_open);
    let saves = backend.save_calls.lock().unwrap();
    assert_eq!(saves.len(), 1);
    assert_eq!(saves[0].unit_id, u0_id);
    assert_eq!(saves[0].expected_parent_generation, latest_gen);
    assert_eq!(saves[0].parent_revision_id, Some(latest_rev));
    assert_eq!(saves[0].new_vi_text, "Nháp");
}

#[test]
fn cp02_b05_sync_modal_offers_unsaved_editor_draft_and_discard_duplicate() {
    let (backend, vol1, _, u0) = sample_backend();
    let u0_id = u0.unit_id.unwrap();
    let u1_id = backend.volumes.lock().unwrap()[vol1.as_str()].chapters[0].units[1]
        .unit_id
        .unwrap();

    *backend.preview_reply.lock().unwrap() = Some(SyncMarkdownPreviewOutcome {
        projection_id: ProjectionId::from_bytes([9; 32]),
        chapter_anchor: "ch-0001".to_owned(),
        relative_path: "drafts/vol1/ch-0001.md".to_owned(),
        disk_sha256: [7; 32],
        generation_id: GenerationId::parse("d0000000000000000000000000000001").unwrap(),
        unit_plans: vec![SyncUnitPlan {
            unit_id: u0_id,
            kind: TranslationUnitKind::Body,
            base_revision_id: RevisionId::parse("b0000000000000000000000000000001").unwrap(),
            current_revision_id: RevisionId::parse("b0000000000000000000000000000002").unwrap(),
            base_text: "Gốc".to_owned(),
            user_text: "Đĩa".to_owned(),
            current_text: "DB".to_owned(),
            resolution: SyncUnitResolution::Conflict,
        }],
        relink_segments: vec![RelinkSegment {
            segment_key: "dup:0".to_owned(),
            start_line: 18,
            end_line: 20,
            hint_unit_id: Some(u1_id),
            reason: RelinkSegmentReason::DuplicateUnitMarker,
            text: "Đoạn bị nhân bản".to_owned(),
            candidates: vec![RelinkCandidate {
                unit_id: u1_id,
                kind: TranslationUnitKind::Body,
                current_revision_id: RevisionId::parse("b0000000000000000000000000000003").unwrap(),
                base_text: "b".to_owned(),
                current_text: "Ứng viên trùng".to_owned(),
                is_missing_from_file: false,
            }],
        }],
        marker_issues: Vec::new(),
    });

    let mut session = EditorShellSession::new(backend.clone());
    session.open_volume(PathBuf::from("/tmp/ws"), vol1, Some(0));
    wait_for_poll(&mut session);

    // Dirty draft on u0 before opening sync modal.
    session.send_key(KeyCode::Char('e'), KeyModifiers::NONE);
    for ch in ['N', 'h', 'á', 'p', 'U', 'I'] {
        session.send_key(KeyCode::Char(ch), KeyModifiers::NONE);
    }
    session.send_key(KeyCode::Esc, KeyModifiers::NONE);

    session.send_key(KeyCode::Char('y'), KeyModifiers::NONE);
    wait_for_poll(&mut session);
    let rendered = session.render(120, 40);
    assert!(rendered.contains("Dùng nháp Editor"));
    assert!(rendered.contains("Bỏ bản trùng này (d)"));

    // Cycle 3x on conflict: UseUserDisk -> KeepCurrent -> UseCustomText("NhápUI")
    session.send_key(KeyCode::Char(' '), KeyModifiers::NONE);
    session.send_key(KeyCode::Char(' '), KeyModifiers::NONE);
    session.send_key(KeyCode::Char(' '), KeyModifiers::NONE);
    // Select duplicate segment and press 'd' -> DiscardDuplicate.
    session.send_key(KeyCode::Down, KeyModifiers::NONE);
    session.send_key(KeyCode::Char('d'), KeyModifiers::NONE);
    session.send_key(KeyCode::Enter, KeyModifiers::NONE);
    wait_for_poll(&mut session);

    let confirms = backend.confirm_calls.lock().unwrap();
    assert_eq!(
        confirms[0].conflict_decisions[0].choice,
        SyncConflictChoice::UseCustomText("NhápUI".to_owned())
    );
    assert_eq!(
        confirms[0].relink_assignments[0].choice,
        RelinkChoice::DiscardDuplicate
    );
}

#[test]
fn cp02_b06_scroll_cjk_cell_width_and_ascii_symbol_mode() {
    let (backend, vol1, _, _) = sample_backend();
    let series =
        nt_application::revision::SeriesId::parse("00000000000000000000000000000001").unwrap();
    let scope1 = SourceScopeAnchor {
        series_id: series,
        volume_id: vol1.clone(),
        epub_sha256: [1; 32],
        parser_version: "p1".to_owned(),
        mapping_version: [2; 32],
    };
    let units: Vec<EditorUnitView> = (1..=30)
        .map(|i| {
            make_unit(
                scope1.clone(),
                i as u8,
                &format!("Đoạn {i}"),
                &format!("段落{i}：魔法の言葉が世界を変える。"),
                Some(&format!("Bản dịch {i}")),
                Some(i as u128),
                Vec::new(),
            )
        })
        .collect();
    {
        let mut vols = backend.volumes.lock().unwrap();
        let vol = vols.get_mut(vol1.as_str()).unwrap();
        vol.chapters[0].chapter_title = "日本語長いタイトル表現の確認用章題目".to_owned();
        vol.chapters[0].units = units;
    }

    let mut session = EditorShellSession::new(backend);
    session.open_volume(PathBuf::from("/tmp/ws"), vol1, Some(0));
    wait_for_poll(&mut session);
    for _ in 0..25 {
        session.send_key(KeyCode::Down, KeyModifiers::NONE);
    }
    let small = session.render(80, 24);
    assert!(small.contains("Đoạn 26"), "SMALL SCROLL:\n{small}");
    assert!(!small.contains("Đoạn 1 "));

    session.set_ascii_mode(true);
    let ascii = session.render(100, 30);
    for forbidden in ['•', '✓', '·', '—', '←', '…'] {
        assert!(
            !ascii.contains(forbidden),
            "unexpected non-ASCII '{forbidden}' in:\n{ascii}"
        );
    }
    for (idx, no_color) in [(0, false), (1, false), (2, false), (0, true)] {
        session.set_theme_variant(idx, no_color);
        for (w, h) in [(72, 20), (80, 24), (100, 30), (120, 40), (160, 45)] {
            let view = session.render(w, h);
            assert!(!view.is_empty());
        }
    }
}

#[test]
fn cp02_n01_sync_confirm_clears_committed_dirty_draft_and_unsaved_status() {
    let (backend, vol1, _, u0) = sample_backend();
    let u0_id = u0.unit_id.unwrap();
    *backend.confirm_created_units.lock().unwrap() = vec![u0_id];
    *backend.preview_reply.lock().unwrap() = Some(SyncMarkdownPreviewOutcome {
        projection_id: ProjectionId::from_bytes([9; 32]),
        chapter_anchor: "ch-0001".to_owned(),
        relative_path: "drafts/vol1/ch-0001.md".to_owned(),
        disk_sha256: [7; 32],
        generation_id: GenerationId::parse("d0000000000000000000000000000001").unwrap(),
        unit_plans: vec![SyncUnitPlan {
            unit_id: u0_id,
            kind: TranslationUnitKind::Body,
            base_revision_id: RevisionId::parse("b0000000000000000000000000000001").unwrap(),
            current_revision_id: RevisionId::parse("b0000000000000000000000000000002").unwrap(),
            base_text: "Gốc".to_owned(),
            user_text: "Bản trên đĩa".to_owned(),
            current_text: "DB".to_owned(),
            resolution: SyncUnitResolution::Conflict,
        }],
        relink_segments: Vec::new(),
        marker_issues: Vec::new(),
    });

    let mut session = EditorShellSession::new(backend);
    session.open_volume(PathBuf::from("/tmp/ws"), vol1, Some(0));
    wait_for_poll(&mut session);

    session.send_key(KeyCode::Char('e'), KeyModifiers::NONE);
    session.send_key(KeyCode::Char('X'), KeyModifiers::NONE);
    session.send_key(KeyCode::Esc, KeyModifiers::NONE);
    let dirty_frame = session.render(120, 40);
    assert!(
        dirty_frame.contains("Unsaved"),
        "expected Unsaved indicator before sync:\n{dirty_frame}"
    );

    session.send_key(KeyCode::Char('y'), KeyModifiers::NONE);
    wait_for_poll(&mut session);
    session.send_key(KeyCode::Char(' '), KeyModifiers::NONE);
    session.send_key(KeyCode::Enter, KeyModifiers::NONE);
    wait_for_poll(&mut session);

    let synced_frame = session.render(120, 40);
    assert!(
        !synced_frame.contains("Unsaved"),
        "CP02-N01: Unsaved indicator must clear after sync commits the unit:\n{synced_frame}"
    );
    assert!(
        synced_frame.contains("Đồng bộ thành công"),
        "expected sync success status:\n{synced_frame}"
    );
}
