//! Quiet Library v0.4 rendering and exact hit-testing for UI-04 Editor.

use nt_application::revision::{
    ExecutionState, QualityState, RelinkSegmentReason, SyncConflictChoice, SyncUnitResolution,
    TranslationUnitId, ValidityState,
};
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget, Wrap};
use unicode_segmentation::UnicodeSegmentation;

use super::state::{
    EditorController, EditorMode, RelinkUiSelection, SaveConflictState, SyncModalState,
};
use crate::state::AppState;
use crate::theme::{SymbolSet, ThemeTokens};

#[derive(Clone, Debug, Default)]
struct EditorGeometry {
    btn_retry: Option<Rect>,
    btn_edit: Option<Rect>,
    btn_save: Option<Rect>,
    btn_history: Option<Rect>,
    btn_sync: Option<Rect>,
    unit_rows: Vec<(usize, Rect)>,
    compose_area: Option<Rect>,
    sync_preview_btn: Option<Rect>,
    sync_confirm_btn: Option<Rect>,
    sync_close_btn: Option<Rect>,
    conflict_keep_btns: Vec<(TranslationUnitId, Rect)>,
    conflict_disk_btns: Vec<(TranslationUnitId, Rect)>,
    conflict_draft_btns: Vec<(TranslationUnitId, Rect)>,
    relink_candidate_btns: Vec<(String, usize, Rect)>,
    relink_discard_btns: Vec<(String, Rect)>,
    save_conflict_keep_btn: Option<Rect>,
    save_conflict_overwrite_btn: Option<Rect>,
    save_conflict_close_btn: Option<Rect>,
}

pub(crate) fn render_editor_main(
    buffer: &mut Buffer,
    main_area: Rect,
    state: &AppState,
    editor: &EditorController,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    let padded = padded_area(main_area);
    if padded.width < 12 || padded.height < 6 {
        return;
    }
    let bg = tokens.color(tokens.bg, no_color);
    buffer.set_style(main_area, Style::default().bg(bg));

    let Some(vol) = editor.active_volume_data() else {
        render_empty_editor(
            buffer,
            padded,
            editor
                .failed_load_message()
                .or_else(|| editor.status_line()),
            editor.failed_load_message().is_some(),
            tokens,
            symbols,
            no_color,
        );
        return;
    };
    let Some(chapter) = editor.active_chapter() else {
        render_empty_editor(
            buffer,
            padded,
            Some("Tập này chưa có chương nào để soạn thảo."),
            false,
            tokens,
            symbols,
            no_color,
        );
        return;
    };

    let geom = compute_geometry(padded, editor);
    render_header(
        buffer,
        padded,
        vol.volume_title.as_str(),
        chapter,
        editor,
        &geom,
        tokens,
        symbols,
        no_color,
    );

    let div_y = padded.y.saturating_add(1);
    if div_y < padded.bottom() {
        let dash = if symbols.ascii { "-" } else { "─" };
        Paragraph::new(dash.repeat(usize::from(padded.width)))
            .style(Style::default().fg(tokens.color(tokens.divider, no_color)))
            .render(Rect::new(padded.x, div_y, padded.width, 1), buffer);
    }

    let body = Rect::new(
        padded.x,
        padded.y.saturating_add(2),
        padded.width,
        padded.height.saturating_sub(3),
    );
    if body.is_empty() {
        return;
    }

    match editor.mode() {
        EditorMode::History => {
            render_history_view(buffer, body, editor, tokens, symbols, no_color);
        }
        EditorMode::SyncModal => {
            if let Some(modal) = editor.sync_modal() {
                render_sync_modal(buffer, body, modal, &geom, tokens, symbols, no_color);
            }
        }
        EditorMode::SaveConflict => {
            if let Some(conflict) = editor.save_conflict() {
                render_save_conflict(buffer, body, conflict, &geom, tokens, symbols, no_color);
            }
        }
        EditorMode::Normal | EditorMode::Compose => {
            render_unit_list_and_workspace(
                buffer, body, state, editor, &geom, tokens, symbols, no_color,
            );
        }
    }

    if padded.height >= 4 {
        let footer = Rect::new(padded.x, padded.bottom().saturating_sub(1), padded.width, 1);
        let note = editor
            .status_line()
            .unwrap_or(if editor.mode() == EditorMode::Compose {
                "Đang soạn (Unicode/IME, 1-4, /, Enter xuống dòng, Ctrl+S lưu, Esc xong)"
            } else {
                "↑/↓ chọn đoạn · e/Enter soạn · h lịch sử · y đồng bộ Markdown · [/] đổi chương"
            });
        let footer_text = sanitize_symbols(note, symbols.ascii);
        Paragraph::new(truncate_display_width(
            &footer_text,
            usize::from(footer.width),
            symbols.ascii,
        ))
        .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
        .render(footer, buffer);
    }
}

pub(crate) fn render_editor_inspector(
    buffer: &mut Buffer,
    inner: Rect,
    editor: &EditorController,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    if inner.is_empty() {
        return;
    }
    let Some(unit) = editor.active_unit() else {
        Paragraph::new("Chưa có đơn vị dịch nào được chọn.")
            .block(Block_title("UI-04 Ngữ cảnh"))
            .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
            .wrap(Wrap { trim: true })
            .render(inner, buffer);
        return;
    };

    let dot = if symbols.ascii { "|" } else { "·" };
    let mut lines = Vec::new();
    lines.push(Line::from(vec![
        Span::styled(
            "Đơn vị: ",
            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
        ),
        Span::styled(
            unit.order_label.clone(),
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .add_modifier(Modifier::BOLD),
        ),
    ]));

    let rev_text =
        unit.current_revision_id
            .as_ref()
            .map_or("Chưa lưu revision".to_owned(), |r| {
                let s = r.as_str();
                s[..s.len().min(12)].to_owned()
            });
    lines.push(Line::from(Span::styled(
        format!("Revision: {rev_text}"),
        Style::default().fg(tokens.color(tokens.text_secondary, no_color)),
    )));

    if let Some(st) = &unit.state {
        lines.push(Line::from(Span::styled(
            format!(
                "3 trục: {} {dot} {} {dot} {}",
                quality_label(&st.quality),
                validity_label(&st.validity),
                execution_label(&st.execution),
            ),
            Style::default().fg(tokens.color(tokens.text_primary, no_color)),
        )));
    } else {
        let dot = if symbols.ascii { "|" } else { "·" };
        let status = if unit.is_editable() {
            format!("3 trục: Chưa dịch {dot} Hợp lệ {dot} Sẵn sàng")
        } else {
            format!("3 trục: Chỉ xem {dot} Thiếu mapping")
        };
        lines.push(Line::from(Span::styled(
            status,
            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
        )));
    }

    if !unit.ruby_spans.is_empty() {
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(
            "Ruby nguyên tác:",
            Style::default()
                .fg(tokens.color(tokens.accent_secondary, no_color))
                .add_modifier(Modifier::BOLD),
        )));
        for span in unit.ruby_spans.iter().take(6) {
            lines.push(Line::from(Span::styled(
                format!("{} [{}]", span.surface, span.reading),
                Style::default().fg(tokens.color(tokens.text_primary, no_color)),
            )));
        }
    }

    if let Some(notice) = &unit.outbox_notice {
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(
            format!("Outbox: {notice}"),
            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
        )));
    }

    Paragraph::new(lines)
        .block(Block_title("UI-04 Revision & Trạng thái"))
        .wrap(Wrap { trim: true })
        .render(inner, buffer);
}

pub(crate) fn handle_editor_click(
    main_area: Rect,
    editor: &mut EditorController,
    x: u16,
    y: u16,
) -> bool {
    let padded = padded_area(main_area);
    if !padded.contains((x, y).into()) {
        return false;
    }
    let geom = compute_geometry(padded, editor);
    if editor.active_volume_data().is_none()
        && editor.failed_load_message().is_some()
        && geom.btn_retry.is_some_and(|r| r.contains((x, y).into()))
    {
        editor.retry_load_volume();
        return true;
    }
    if geom.btn_edit.is_some_and(|r| r.contains((x, y).into())) {
        if editor.mode() == EditorMode::Compose {
            editor.set_mode(EditorMode::Normal);
        } else if editor.active_unit().is_some() {
            editor.set_mode(EditorMode::Compose);
        }
        return true;
    }
    if geom.btn_save.is_some_and(|r| r.contains((x, y).into())) {
        editor.save_active_draft();
        return true;
    }
    if geom.btn_history.is_some_and(|r| r.contains((x, y).into())) {
        if editor.mode() == EditorMode::History {
            editor.set_mode(EditorMode::Normal);
        } else if editor.active_unit().is_some() {
            editor.set_mode(EditorMode::History);
        }
        return true;
    }
    if geom.btn_sync.is_some_and(|r| r.contains((x, y).into())) {
        if editor.mode() == EditorMode::SyncModal {
            editor.close_sync_modal();
        } else {
            editor.open_sync_modal();
        }
        return true;
    }
    for (idx, rect) in &geom.unit_rows {
        if rect.contains((x, y).into()) {
            editor.select_unit(*idx);
            return true;
        }
    }
    if geom.compose_area.is_some_and(|r| r.contains((x, y).into())) {
        if editor.active_unit().is_some() {
            editor.set_mode(EditorMode::Compose);
        }
        return true;
    }
    if editor.mode() == EditorMode::SaveConflict {
        if geom
            .save_conflict_keep_btn
            .is_some_and(|r| r.contains((x, y).into()))
        {
            editor.resolve_save_conflict(true);
            return true;
        }
        if geom
            .save_conflict_overwrite_btn
            .is_some_and(|r| r.contains((x, y).into()))
        {
            editor.resolve_save_conflict(false);
            return true;
        }
        if geom
            .save_conflict_close_btn
            .is_some_and(|r| r.contains((x, y).into()))
        {
            editor.set_mode(EditorMode::Normal);
            return true;
        }
    }
    if editor.mode() == EditorMode::SyncModal {
        if geom
            .sync_preview_btn
            .is_some_and(|r| r.contains((x, y).into()))
        {
            editor.trigger_sync_preview();
            return true;
        }
        if geom
            .sync_confirm_btn
            .is_some_and(|r| r.contains((x, y).into()))
        {
            editor.trigger_sync_confirm();
            return true;
        }
        if geom
            .sync_close_btn
            .is_some_and(|r| r.contains((x, y).into()))
        {
            editor.close_sync_modal();
            return true;
        }
        for (uid, rect) in &geom.conflict_keep_btns {
            if rect.contains((x, y).into()) {
                editor.set_sync_conflict_choice(*uid, SyncConflictChoice::KeepCurrent);
                return true;
            }
        }
        for (uid, rect) in &geom.conflict_disk_btns {
            if rect.contains((x, y).into()) {
                editor.set_sync_conflict_choice(*uid, SyncConflictChoice::UseUserDisk);
                return true;
            }
        }
        for (uid, rect) in &geom.conflict_draft_btns {
            if rect.contains((x, y).into()) {
                if let Some(draft_text) = editor
                    .sync_modal()
                    .and_then(|m| m.unsaved_drafts.get(uid).cloned())
                {
                    editor.set_sync_conflict_choice(
                        *uid,
                        SyncConflictChoice::UseCustomText(draft_text),
                    );
                }
                return true;
            }
        }
        for (seg_key, cand_idx, rect) in &geom.relink_candidate_btns {
            if rect.contains((x, y).into()) {
                editor.set_sync_relink_selection(seg_key, *cand_idx);
                return true;
            }
        }
        for (seg_key, rect) in &geom.relink_discard_btns {
            if rect.contains((x, y).into()) {
                editor.set_sync_relink_discard(seg_key);
                return true;
            }
        }
    }
    false
}

fn padded_area(main_area: Rect) -> Rect {
    Rect::new(
        main_area.x.saturating_add(2),
        main_area.y.saturating_add(1),
        main_area.width.saturating_sub(4),
        main_area.height.saturating_sub(1),
    )
}

fn compute_geometry(padded: Rect, editor: &EditorController) -> EditorGeometry {
    let mut geom = EditorGeometry::default();
    if editor.active_volume_data().is_none() {
        let retry_y = padded.y.saturating_add(4);
        if retry_y < padded.bottom() {
            geom.btn_retry = Some(Rect::new(padded.x, retry_y, 16.min(padded.width), 1));
        }
        return geom;
    }
    let header_y = padded.y;
    let right_end = padded.right();

    // Lay out right-aligned header actions cleanly.
    let labels = [
        ("Sửa (e)", 7_u16),
        ("Lưu (Ctrl+S)", 12),
        ("Lịch sử (h)", 11),
        ("Đồng bộ (y)", 11),
    ];
    let mut cursor = right_end;
    let mut rects = [Rect::default(); 4];
    for i in (0..4).rev() {
        let w = labels[i].1.min(cursor.saturating_sub(padded.x));
        let x = cursor.saturating_sub(w);
        rects[i] = Rect::new(x, header_y, w, 1);
        cursor = x.saturating_sub(2);
    }
    geom.btn_edit = Some(rects[0]);
    geom.btn_save = Some(rects[1]);
    geom.btn_history = Some(rects[2]);
    geom.btn_sync = Some(rects[3]);

    let body = Rect::new(
        padded.x,
        padded.y.saturating_add(2),
        padded.width,
        padded.height.saturating_sub(3),
    );
    if body.is_empty() {
        return geom;
    }

    if editor.mode() == EditorMode::SyncModal {
        if let Some(modal) = editor.sync_modal() {
            layout_sync_modal_geometry(body, modal, &mut geom);
        }
        return geom;
    }

    if editor.mode() == EditorMode::SaveConflict {
        let btn_y = body.y.saturating_add(6);
        if btn_y < body.bottom() {
            geom.save_conflict_keep_btn = Some(Rect::new(body.x, btn_y, 16.min(body.width), 1));
            let ov_x = body.x.saturating_add(18);
            if ov_x < body.right() {
                geom.save_conflict_overwrite_btn = Some(Rect::new(
                    ov_x,
                    btn_y,
                    24.min(body.right().saturating_sub(ov_x)),
                    1,
                ));
            }
            let cl_x = body.x.saturating_add(44);
            if cl_x < body.right() {
                geom.save_conflict_close_btn = Some(Rect::new(
                    cl_x,
                    btn_y,
                    12.min(body.right().saturating_sub(cl_x)),
                    1,
                ));
            }
        }
        return geom;
    }

    let (units_rect, detail_rect) = split_editor_columns(body);
    if let Some(ch) = editor.active_chapter() {
        let doc_ui = editor.current_doc_ui();
        let visible_rows = usize::from(units_rect.height.saturating_sub(1));
        let (start, end) = compute_unit_window(
            ch.units.len(),
            doc_ui.selected_unit,
            doc_ui.unit_list_scroll,
            visible_rows,
        );
        for (vis_idx, idx) in (start..end).enumerate() {
            let row_y = units_rect.y.saturating_add(1 + vis_idx as u16);
            if row_y >= units_rect.bottom() {
                break;
            }
            geom.unit_rows
                .push((idx, Rect::new(units_rect.x, row_y, units_rect.width, 1)));
        }
    }
    let compose_y = detail_rect.y + detail_rect.height / 2 + 1;
    let compose_h = detail_rect.bottom().saturating_sub(compose_y);
    if compose_h > 0 {
        geom.compose_area = Some(Rect::new(
            detail_rect.x,
            compose_y,
            detail_rect.width,
            compose_h,
        ));
    }
    geom
}

fn compute_unit_window(
    total: usize,
    selected: usize,
    scroll: usize,
    visible_rows: usize,
) -> (usize, usize) {
    if total == 0 || visible_rows == 0 {
        return (0, 0);
    }
    if total <= visible_rows {
        return (0, total);
    }
    let clamped_sel = selected.min(total - 1);
    let max_start = total - visible_rows;
    let mut start = scroll.min(max_start);
    if clamped_sel < start {
        start = clamped_sel;
    } else if clamped_sel >= start + visible_rows {
        start = clamped_sel + 1 - visible_rows;
    }
    (start, (start + visible_rows).min(total))
}

fn layout_sync_modal_geometry(body: Rect, modal: &SyncModalState, geom: &mut EditorGeometry) {
    let btn_y = body.y.saturating_add(2);
    if btn_y < body.bottom() {
        geom.sync_preview_btn = Some(Rect::new(body.x, btn_y, 17.min(body.width), 1));
        let confirm_x = body.x.saturating_add(19);
        if confirm_x < body.right() {
            geom.sync_confirm_btn = Some(Rect::new(
                confirm_x,
                btn_y,
                24.min(body.right().saturating_sub(confirm_x)),
                1,
            ));
        }
        let close_x = body.x.saturating_add(45);
        if close_x < body.right() {
            geom.sync_close_btn = Some(Rect::new(
                close_x,
                btn_y,
                10.min(body.right().saturating_sub(close_x)),
                1,
            ));
        }
    }
    let Some(preview) = &modal.preview else {
        return;
    };
    let mut y = body.y.saturating_add(5);
    for plan in preview
        .unit_plans
        .iter()
        .filter(|p| p.resolution == SyncUnitResolution::Conflict)
    {
        if y + 3 >= body.bottom() {
            break;
        }
        let btn_row = y + 3;
        geom.conflict_keep_btns.push((
            plan.unit_id,
            Rect::new(body.x, btn_row, 14.min(body.width), 1),
        ));
        let disk_x = body.x.saturating_add(16);
        if disk_x < body.right() {
            geom.conflict_disk_btns.push((
                plan.unit_id,
                Rect::new(
                    disk_x,
                    btn_row,
                    16.min(body.right().saturating_sub(disk_x)),
                    1,
                ),
            ));
        }
        if modal.unsaved_drafts.contains_key(&plan.unit_id) {
            let draft_x = body.x.saturating_add(34);
            if draft_x < body.right() {
                geom.conflict_draft_btns.push((
                    plan.unit_id,
                    Rect::new(
                        draft_x,
                        btn_row,
                        20.min(body.right().saturating_sub(draft_x)),
                        1,
                    ),
                ));
            }
        }
        y += 5;
    }
    for seg in &preview.relink_segments {
        if y + 1 >= body.bottom() {
            break;
        }
        y += 2;
        for (cidx, _) in seg.candidates.iter().enumerate() {
            if y >= body.bottom() {
                break;
            }
            geom.relink_candidate_btns.push((
                seg.segment_key.clone(),
                cidx,
                Rect::new(body.x.saturating_add(2), y, body.width.saturating_sub(2), 1),
            ));
            y += 1;
        }
        if seg.reason == RelinkSegmentReason::DuplicateUnitMarker && y < body.bottom() {
            geom.relink_discard_btns.push((
                seg.segment_key.clone(),
                Rect::new(body.x.saturating_add(2), y, body.width.saturating_sub(2), 1),
            ));
            y += 1;
        }
    }
}

fn split_editor_columns(body: Rect) -> (Rect, Rect) {
    if body.width >= 68 {
        let left_w = (body.width / 4).clamp(18, 26);
        let left = Rect::new(body.x, body.y, left_w, body.height);
        let right = Rect::new(
            body.x.saturating_add(left_w + 2),
            body.y,
            body.width.saturating_sub(left_w + 2),
            body.height,
        );
        (left, right)
    } else {
        let top_h = (body.height / 3).max(4).min(body.height.saturating_sub(4));
        let top = Rect::new(body.x, body.y, body.width, top_h);
        let bottom = Rect::new(
            body.x,
            body.y.saturating_add(top_h + 1),
            body.width,
            body.height.saturating_sub(top_h + 1),
        );
        (top, bottom)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_header(
    buffer: &mut Buffer,
    padded: Rect,
    volume_title: &str,
    chapter: &super::commands::EditorChapterSeed,
    editor: &EditorController,
    geom: &EditorGeometry,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    let dot = if symbols.ascii { "|" } else { "·" };
    let title = sanitize_symbols(
        &format!("{volume_title} {dot} {}", chapter.chapter_title),
        symbols.ascii,
    );
    let max_title_w = geom.btn_edit.map_or(padded.width, |r| {
        r.x.saturating_sub(padded.x).saturating_sub(2)
    });
    Paragraph::new(Span::styled(
        truncate_display_width(&title, usize::from(max_title_w), symbols.ascii),
        Style::default()
            .fg(tokens.color(tokens.text_primary, no_color))
            .add_modifier(Modifier::BOLD),
    ))
    .render(Rect::new(padded.x, padded.y, max_title_w, 1), buffer);

    let items = [
        (
            geom.btn_edit,
            "Sửa (e)",
            editor.mode() == EditorMode::Compose,
        ),
        (geom.btn_save, "Lưu (Ctrl+S)", editor.is_saving()),
        (
            geom.btn_history,
            "Lịch sử (h)",
            editor.mode() == EditorMode::History,
        ),
        (
            geom.btn_sync,
            "Đồng bộ (y)",
            editor.mode() == EditorMode::SyncModal,
        ),
    ];
    for (rect_opt, label, active) in items {
        let Some(rect) = rect_opt else {
            continue;
        };
        if rect.is_empty() {
            continue;
        }
        let style = if active {
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .bg(tokens.color(tokens.surface, no_color))
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(tokens.color(tokens.text_secondary, no_color))
        };
        Paragraph::new(Span::styled(label, style)).render(rect, buffer);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_unit_list_and_workspace(
    buffer: &mut Buffer,
    body: Rect,
    _state: &AppState,
    editor: &EditorController,
    geom: &EditorGeometry,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    let (units_rect, detail_rect) = split_editor_columns(body);
    let ch = editor.active_chapter().expect("checked in caller");
    let doc_ui = editor.current_doc_ui();

    Paragraph::new(Span::styled(
        format!("Đơn vị ({})", ch.units.len()),
        Style::default()
            .fg(tokens.color(tokens.text_muted, no_color))
            .add_modifier(Modifier::BOLD),
    ))
    .render(
        Rect::new(units_rect.x, units_rect.y, units_rect.width, 1),
        buffer,
    );

    for (idx, rect) in &geom.unit_rows {
        let Some(unit) = ch.units.get(*idx) else {
            continue;
        };
        let selected = *idx == doc_ui.selected_unit.min(ch.units.len().saturating_sub(1));
        let marker = if selected {
            symbols.active
        } else {
            symbols.inactive
        };
        let status_mark = if !unit.is_editable() {
            if symbols.ascii { "RO" } else { "⊘" }
        } else {
            match &unit.state {
                Some(st) if matches!(st.quality, QualityState::Approved(_)) => symbols.check,
                Some(_) => symbols.active,
                None => {
                    if symbols.ascii {
                        "-"
                    } else {
                        "·"
                    }
                }
            }
        };
        let label = format!("{marker} {} {status_mark}", unit.order_label);
        let style = if selected {
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .bg(tokens.color(tokens.surface, no_color))
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(tokens.color(tokens.text_secondary, no_color))
        };
        buffer.set_style(*rect, style);
        Paragraph::new(Span::styled(
            truncate_display_width(&label, usize::from(rect.width), symbols.ascii),
            style,
        ))
        .render(*rect, buffer);
    }

    if body.width >= 68 {
        let div_x = units_rect.right().saturating_add(1);
        for y in body.y..body.bottom() {
            buffer[(div_x, y)].set_symbol(if symbols.ascii { "|" } else { "│" });
            buffer[(div_x, y)]
                .set_style(Style::default().fg(tokens.color(tokens.divider, no_color)));
        }
    }

    let Some(unit) = editor.active_unit() else {
        return;
    };

    let source_h = detail_rect.height / 2;
    let source_rect = Rect::new(detail_rect.x, detail_rect.y, detail_rect.width, source_h);
    let mut source_lines = Vec::new();
    source_lines.push(Line::from(vec![
        Span::styled(
            "Nguyên tác Nhật ",
            Style::default()
                .fg(tokens.color(tokens.accent_secondary, no_color))
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("({})", unit.order_label),
            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
        ),
    ]));
    source_lines.push(Line::from(Span::styled(
        unit.source_jp.clone(),
        Style::default().fg(tokens.color(tokens.text_primary, no_color)),
    )));
    if !unit.ruby_spans.is_empty() {
        let ruby_line = unit
            .ruby_spans
            .iter()
            .map(|r| format!("{}[{}]", r.surface, r.reading))
            .collect::<Vec<_>>()
            .join("  ");
        source_lines.push(Line::from(Span::styled(
            format!("Ruby: {ruby_line}"),
            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
        )));
    }
    Paragraph::new(source_lines)
        .wrap(Wrap { trim: false })
        .scroll((doc_ui.source_scroll as u16, 0))
        .render(source_rect, buffer);

    let mid_div_y = detail_rect.y + source_h;
    if mid_div_y < detail_rect.bottom() {
        let dash = if symbols.ascii { "-" } else { "─" };
        Paragraph::new(dash.repeat(usize::from(detail_rect.width)))
            .style(Style::default().fg(tokens.color(tokens.divider, no_color)))
            .render(
                Rect::new(detail_rect.x, mid_div_y, detail_rect.width, 1),
                buffer,
            );
    }

    if let Some(compose_rect) = geom.compose_area {
        let draft = editor.active_draft();
        let dirty = draft.as_ref().is_some_and(|d| d.dirty);
        let composing = editor.mode() == EditorMode::Compose;
        let editable = unit.is_editable();
        let raw_heading = if !editable {
            "Bản dịch Tiếng Việt [Chỉ đọc — thiếu phạm vi mapping]"
        } else {
            match (composing, dirty) {
                (true, true) => "Bản dịch Tiếng Việt [Đang soạn · chưa lưu]",
                (true, false) => "Bản dịch Tiếng Việt [Đang soạn]",
                (false, true) => "Bản dịch Tiếng Việt [Có sửa đổi chưa lưu]",
                (false, false) => "Bản dịch Tiếng Việt",
            }
        };
        let heading = sanitize_symbols(raw_heading, symbols.ascii);
        let header_style = if composing {
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .add_modifier(Modifier::BOLD)
        } else if !editable {
            Style::default().fg(tokens.color(tokens.warning, no_color))
        } else {
            Style::default().fg(tokens.color(tokens.text_secondary, no_color))
        };
        Paragraph::new(Span::styled(heading, header_style)).render(
            Rect::new(compose_rect.x, compose_rect.y, compose_rect.width, 1),
            buffer,
        );

        let edit_body = Rect::new(
            compose_rect.x,
            compose_rect.y.saturating_add(1),
            compose_rect.width,
            compose_rect.height.saturating_sub(1),
        );
        if !edit_body.is_empty() {
            let box_bg = if composing {
                tokens.color(tokens.surface, no_color)
            } else {
                tokens.color(tokens.bg, no_color)
            };
            buffer.set_style(edit_body, Style::default().bg(box_bg));
            let text_val = if !editable {
                unit.edit_blocked_reason.as_deref().unwrap_or(
                    "Đoạn nguyên tác thiếu phạm vi block/range trong mapping nên chỉ xem.",
                )
            } else {
                draft
                    .as_ref()
                    .map(|d| d.text.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("(Chưa có bản dịch — nhấn e để bắt đầu soạn)")
            };
            let fg = if editable && draft.as_ref().is_some_and(|d| !d.text.is_empty()) {
                tokens.color(tokens.text_primary, no_color)
            } else {
                tokens.color(tokens.text_muted, no_color)
            };
            Paragraph::new(sanitize_symbols(text_val, symbols.ascii))
                .style(Style::default().fg(fg).bg(box_bg))
                .wrap(Wrap { trim: false })
                .render(edit_body, buffer);
        }
    }
}

fn render_history_view(
    buffer: &mut Buffer,
    body: Rect,
    editor: &EditorController,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    let history = editor.active_history();
    let doc_ui = editor.current_doc_ui();
    let dot = if symbols.ascii { "|" } else { "·" };
    let bullet = if symbols.ascii { "*" } else { "•" };
    let arrow = if symbols.ascii { "<-" } else { "←" };
    let mut lines = Vec::new();
    lines.push(Line::from(Span::styled(
        format!("Lịch sử Revision (Chỉ đọc {dot} Esc hoặc h để đóng)"),
        Style::default()
            .fg(tokens.color(tokens.accent_primary, no_color))
            .add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::default());

    if history.is_empty() {
        lines.push(Line::from(Span::styled(
            "Chưa có revision nào được lưu cho đơn vị này.",
            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
        )));
    } else {
        for entry in history {
            let parent = entry
                .parent_revision_id
                .as_ref()
                .map_or("gốc", |p| &p.as_str()[..8.min(p.as_str().len())]);
            let rev = &entry.revision_id.as_str()[..8.min(entry.revision_id.as_str().len())];
            lines.push(Line::from(vec![
                Span::styled(
                    format!("{bullet} rev:{rev} {arrow} {parent} "),
                    Style::default()
                        .fg(tokens.color(tokens.accent_secondary, no_color))
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(
                        "[{} {dot} {} {dot} {}]",
                        entry.author.label,
                        entry.reason,
                        quality_label(&entry.quality_state)
                    ),
                    Style::default().fg(tokens.color(tokens.text_muted, no_color)),
                ),
            ]));
            lines.push(Line::from(Span::styled(
                format!("  {}", entry.body_utf8),
                Style::default().fg(tokens.color(tokens.text_primary, no_color)),
            )));
        }
    }

    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((doc_ui.history_scroll as u16, 0))
        .render(body, buffer);
}

#[allow(clippy::too_many_arguments)]
fn render_save_conflict(
    buffer: &mut Buffer,
    body: Rect,
    conflict: &SaveConflictState,
    geom: &EditorGeometry,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    let dot = if symbols.ascii { "|" } else { "·" };
    Paragraph::new(Span::styled(
        format!(
            "Xung đột lưu revision (DB thay đổi trước khi lưu) {dot} Esc quay lại giữ bản nháp"
        ),
        Style::default()
            .fg(tokens.color(tokens.warning, no_color))
            .add_modifier(Modifier::BOLD),
    ))
    .render(Rect::new(body.x, body.y, body.width, 1), buffer);

    if body.height > 2 {
        Paragraph::new(Span::styled(
            truncate_display_width(
                &format!("Gốc (Base): {}", conflict.base_text),
                usize::from(body.width),
                symbols.ascii,
            ),
            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
        ))
        .render(Rect::new(body.x, body.y + 2, body.width, 1), buffer);
    }
    if body.height > 3 {
        Paragraph::new(Span::styled(
            truncate_display_width(
                &format!("Bản nháp Editor: {}", conflict.draft_text),
                usize::from(body.width),
                symbols.ascii,
            ),
            Style::default().fg(tokens.color(tokens.accent_primary, no_color)),
        ))
        .render(Rect::new(body.x, body.y + 3, body.width, 1), buffer);
    }
    if body.height > 4 {
        Paragraph::new(Span::styled(
            truncate_display_width(
                &format!("Bản hiện hành DB: {}", conflict.current_text),
                usize::from(body.width),
                symbols.ascii,
            ),
            Style::default().fg(tokens.color(tokens.text_primary, no_color)),
        ))
        .render(Rect::new(body.x, body.y + 4, body.width, 1), buffer);
    }

    if let Some(r) = geom.save_conflict_keep_btn {
        render_choice_btn(
            buffer,
            r,
            "Giữ bản DB (Enter)",
            conflict.selected_choice == 0,
            tokens,
            symbols.ascii,
            no_color,
        );
    }
    if let Some(r) = geom.save_conflict_overwrite_btn {
        render_choice_btn(
            buffer,
            r,
            "Ghi đè bằng bản nháp",
            conflict.selected_choice == 1,
            tokens,
            symbols.ascii,
            no_color,
        );
    }
    if let Some(r) = geom.save_conflict_close_btn {
        render_choice_btn(
            buffer,
            r,
            "Đóng (Esc)",
            false,
            tokens,
            symbols.ascii,
            no_color,
        );
    }
}

fn render_sync_modal(
    buffer: &mut Buffer,
    body: Rect,
    modal: &SyncModalState,
    geom: &EditorGeometry,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    let arrow = if symbols.ascii { "<->" } else { "⇄" };
    Paragraph::new(Span::styled(
        format!("Đồng bộ Markdown 3 phía {arrow} Gắn lại Marker (UI-04)"),
        Style::default()
            .fg(tokens.color(tokens.accent_primary, no_color))
            .add_modifier(Modifier::BOLD),
    ))
    .render(Rect::new(body.x, body.y, body.width, 1), buffer);

    if body.height > 1 {
        let path_style = if modal.path_focused {
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .bg(tokens.color(tokens.surface, no_color))
        } else {
            Style::default().fg(tokens.color(tokens.text_primary, no_color))
        };
        Paragraph::new(Span::styled(
            format!("Tệp: {}", modal.path_input),
            path_style,
        ))
        .render(Rect::new(body.x, body.y + 1, body.width, 1), buffer);
    }

    if let Some(r) = geom.sync_preview_btn {
        Paragraph::new(Span::styled(
            "Xem trước (Enter)",
            Style::default()
                .fg(tokens.color(tokens.accent_secondary, no_color))
                .bg(tokens.color(tokens.surface, no_color)),
        ))
        .render(r, buffer);
    }
    if let Some(r) = geom.sync_confirm_btn {
        Paragraph::new(Span::styled(
            "Xác nhận lưu (Ctrl+S)",
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .bg(tokens.color(tokens.surface, no_color))
                .add_modifier(Modifier::BOLD),
        ))
        .render(r, buffer);
    }
    if let Some(r) = geom.sync_close_btn {
        Paragraph::new(Span::styled(
            "Đóng (Esc)",
            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
        ))
        .render(r, buffer);
    }

    if body.height > 3 {
        let msg = modal.status.as_deref().unwrap_or("");
        Paragraph::new(Span::styled(
            truncate_display_width(
                &sanitize_symbols(msg, symbols.ascii),
                usize::from(body.width),
                symbols.ascii,
            ),
            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
        ))
        .render(Rect::new(body.x, body.y + 3, body.width, 1), buffer);
    }

    let Some(preview) = &modal.preview else {
        return;
    };
    let mut y = body.y.saturating_add(5);
    for plan in preview
        .unit_plans
        .iter()
        .filter(|p| p.resolution == SyncUnitResolution::Conflict)
    {
        if y + 3 >= body.bottom() {
            break;
        }
        Paragraph::new(Span::styled(
            format!("Xung đột đơn vị {}", &plan.unit_id.to_hex()[..8]),
            Style::default()
                .fg(tokens.color(tokens.warning, no_color))
                .add_modifier(Modifier::BOLD),
        ))
        .render(Rect::new(body.x, y, body.width, 1), buffer);
        Paragraph::new(truncate_display_width(
            &format!("  Gốc: {} | Đĩa: {}", plan.base_text, plan.user_text),
            usize::from(body.width),
            symbols.ascii,
        ))
        .style(Style::default().fg(tokens.color(tokens.text_primary, no_color)))
        .render(Rect::new(body.x, y + 1, body.width, 1), buffer);
        let draft_suffix = modal
            .unsaved_drafts
            .get(&plan.unit_id)
            .map(|d| format!(" | Nháp Editor: {d}"))
            .unwrap_or_default();
        Paragraph::new(truncate_display_width(
            &format!("  DB:  {}{draft_suffix}", plan.current_text),
            usize::from(body.width),
            symbols.ascii,
        ))
        .style(Style::default().fg(tokens.color(tokens.text_secondary, no_color)))
        .render(Rect::new(body.x, y + 2, body.width, 1), buffer);

        let chosen = modal.conflict_choices.get(&plan.unit_id);
        for (uid, rect) in &geom.conflict_keep_btns {
            if *uid == plan.unit_id {
                let active = matches!(chosen, Some(SyncConflictChoice::KeepCurrent));
                render_choice_btn(
                    buffer,
                    *rect,
                    "Giữ bản DB",
                    active,
                    tokens,
                    symbols.ascii,
                    no_color,
                );
            }
        }
        for (uid, rect) in &geom.conflict_disk_btns {
            if *uid == plan.unit_id {
                let active = matches!(chosen, Some(SyncConflictChoice::UseUserDisk));
                render_choice_btn(
                    buffer,
                    *rect,
                    "Dùng bản Đĩa",
                    active,
                    tokens,
                    symbols.ascii,
                    no_color,
                );
            }
        }
        for (uid, rect) in &geom.conflict_draft_btns {
            if *uid == plan.unit_id {
                let active = matches!(chosen, Some(SyncConflictChoice::UseCustomText(_)));
                render_choice_btn(
                    buffer,
                    *rect,
                    "Dùng nháp Editor",
                    active,
                    tokens,
                    symbols.ascii,
                    no_color,
                );
            }
        }
        y += 5;
    }

    for seg in &preview.relink_segments {
        if y + 1 >= body.bottom() {
            break;
        }
        Paragraph::new(Span::styled(
            format!(
                "Thiếu/trùng marker dòng {}-{}: {}",
                seg.start_line,
                seg.end_line,
                truncate_display_width(&seg.text, 40, symbols.ascii)
            ),
            Style::default()
                .fg(tokens.color(tokens.warning, no_color))
                .add_modifier(Modifier::BOLD),
        ))
        .render(Rect::new(body.x, y, body.width, 1), buffer);
        y += 1;
        Paragraph::new(format!(
            "  Chọn 1 trong {} ứng viên đích{}:",
            seg.candidates.len(),
            if seg.reason == RelinkSegmentReason::DuplicateUnitMarker {
                " (hoặc Bỏ bản trùng với phím d)"
            } else {
                ""
            }
        ))
        .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
        .render(Rect::new(body.x, y, body.width, 1), buffer);
        y += 1;

        let selected_choice = modal.relink_selections.get(&seg.segment_key).copied();
        for (cidx, cand) in seg.candidates.iter().enumerate() {
            if y >= body.bottom() {
                break;
            }
            let active = selected_choice == Some(RelinkUiSelection::Candidate(cidx));
            let label = format!(
                "{} [{}] {} {}",
                cidx + 1,
                &cand.unit_id.to_hex()[..8],
                if cand.is_missing_from_file {
                    "(thiếu marker)"
                } else {
                    ""
                },
                truncate_display_width(&cand.current_text, 28, symbols.ascii)
            );
            render_choice_btn(
                buffer,
                Rect::new(body.x.saturating_add(2), y, body.width.saturating_sub(2), 1),
                &label,
                active,
                tokens,
                symbols.ascii,
                no_color,
            );
            y += 1;
        }
        if seg.reason == RelinkSegmentReason::DuplicateUnitMarker && y < body.bottom() {
            let active = selected_choice == Some(RelinkUiSelection::Discard);
            render_choice_btn(
                buffer,
                Rect::new(body.x.saturating_add(2), y, body.width.saturating_sub(2), 1),
                "Bỏ bản trùng này (d)",
                active,
                tokens,
                symbols.ascii,
                no_color,
            );
            y += 1;
        }
    }
}

fn render_choice_btn(
    buffer: &mut Buffer,
    rect: Rect,
    label: &str,
    active: bool,
    tokens: ThemeTokens,
    ascii: bool,
    no_color: bool,
) {
    let style = if active {
        Style::default()
            .fg(tokens.color(tokens.accent_primary, no_color))
            .bg(tokens.color(tokens.surface, no_color))
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(tokens.color(tokens.text_secondary, no_color))
    };
    Paragraph::new(Span::styled(
        truncate_display_width(label, usize::from(rect.width), ascii),
        style,
    ))
    .render(rect, buffer);
}

fn render_empty_editor(
    buffer: &mut Buffer,
    padded: Rect,
    status: Option<&str>,
    can_retry: bool,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    let dot = if symbols.ascii { "|" } else { "·" };
    let dash = if symbols.ascii { "-" } else { "–" };
    let msg = status.unwrap_or(
        "Mở tập đã nhập ở Thư viện để đọc nguyên tác Nhật, lịch sử revision hoặc soạn bản dịch Tiếng Việt.",
    );
    let mut lines = vec![
        Line::from(Span::styled(
            format!("Editor Nhật{dash}Việt {dot} Sẵn sàng"),
            Style::default()
                .fg(tokens.color(tokens.text_primary, no_color))
                .add_modifier(Modifier::BOLD),
        )),
        Line::default(),
        Line::from(Span::styled(
            sanitize_symbols(msg, symbols.ascii),
            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
        )),
    ];
    if can_retry {
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(
            "Thử tải lại (r)",
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .bg(tokens.color(tokens.surface, no_color))
                .add_modifier(Modifier::BOLD),
        )));
    }
    Paragraph::new(lines)
        .wrap(Wrap { trim: true })
        .render(padded, buffer);
}

fn sanitize_symbols(text: &str, ascii: bool) -> String {
    if !ascii {
        return text.to_owned();
    }
    text.replace('·', "|")
        .replace(['—', '–'], "-")
        .replace("↑/↓", "Up/Down")
        .replace('←', "<-")
        .replace('…', "...")
        .replace('•', "*")
        .replace('✓', "OK")
}

fn truncate_display_width(text: &str, max_width: usize, ascii: bool) -> String {
    if max_width == 0 {
        return String::new();
    }
    let total_w = usize::from(text.cell_width());
    if total_w <= max_width {
        return text.to_owned();
    }
    let ellipsis = if ascii { "..." } else { "…" };
    let ellipsis_w = if ascii { 3 } else { 1 };
    if max_width <= ellipsis_w {
        return ".".repeat(max_width);
    }
    let limit = max_width - ellipsis_w;
    let mut out = String::new();
    let mut used = 0usize;
    for g in text.graphemes(true) {
        let gw = usize::from(g.cell_width());
        if used + gw > limit {
            break;
        }
        out.push_str(g);
        used += gw;
    }
    out.push_str(ellipsis);
    out
}

fn quality_label(quality: &QualityState) -> &'static str {
    match quality {
        QualityState::PendingReview => "Chờ kiểm duyệt",
        QualityState::Approved(_) => "Đã duyệt",
        QualityState::Rejected { .. } => "Từ chối",
        QualityState::Superseded { .. } => "Đã thay thế",
    }
}

fn validity_label(validity: &ValidityState) -> &'static str {
    match validity {
        ValidityState::Valid => "Hợp lệ",
        ValidityState::NeedsRevalidation { .. } => "Cần kiểm lại",
    }
}

fn execution_label(execution: &ExecutionState) -> &'static str {
    match execution {
        ExecutionState::Idle => "Rảnh",
        ExecutionState::Queued { .. } => "Đang chờ",
        ExecutionState::Running { .. } => "Đang chạy",
        ExecutionState::Paused { .. } => "Tạm dừng",
        ExecutionState::Failed { .. } => "Lỗi",
    }
}

#[allow(non_snake_case)]
fn Block_title(title: &str) -> ratatui::widgets::Block<'_> {
    ratatui::widgets::Block::new().title(title)
}
