//! Pure 3-way unit merge and tolerant Markdown inspection for P03-T03 sync & relink.

use std::collections::BTreeMap;

use crate::draft_template::{
    DraftTemplateError, ParsedDraftHeader, ParsedDraftUnit, UNIT_CLOSE_PREFIX, UNIT_OPEN_PREFIX,
    detect_opening_fence, has_matching_closing_fence, is_closing_fence_for, normalize_line_endings,
    parse_draft_headers, parse_marker_line, unescape_unit_body_markers,
};
use crate::revision::TranslationUnitId;
use crate::sha256::sha256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OrphanReason {
    ContentOutsideMarkers,
    UnclosedMarker,
    MismatchedClosingMarker,
    PreFirstMarkerWithEmptyPreamble,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OrphanDraftSegment {
    pub segment_index: usize,
    pub start_line: usize,
    pub end_line: usize,
    pub hint_unit_id: Option<TranslationUnitId>,
    pub reason: OrphanReason,
    pub text: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DuplicateDraftUnit {
    pub unit_id: TranslationUnitId,
    pub occurrences: Vec<(usize, String)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SyncMarkerIssue {
    UnexpectedClosingMarker {
        line_number: usize,
    },
    InvalidUnitMarker {
        line_number: usize,
        raw_line: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DraftSyncInspection {
    pub header: ParsedDraftHeader,
    pub readonly_preamble: Option<String>,
    pub readonly_preamble_sha256: [u8; 32],
    pub clean_units: Vec<ParsedDraftUnit>,
    pub duplicate_units: Vec<DuplicateDraftUnit>,
    pub orphan_segments: Vec<OrphanDraftSegment>,
    pub marker_issues: Vec<SyncMarkerIssue>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ThreeWayUnitMerge {
    Unchanged,
    TakeUser(String),
    KeepCurrent(String),
    Converged(String),
    Conflict {
        base: String,
        user: String,
        current: String,
    },
}

/// Computes a conservative unit-level 3-way merge after normalizing line endings.
pub fn three_way_merge_unit(base: &str, user: &str, current: &str) -> ThreeWayUnitMerge {
    let base_norm = normalize_line_endings(base);
    let user_norm = normalize_line_endings(user);
    let current_norm = normalize_line_endings(current);

    let user_changed = user_norm != base_norm;
    let current_changed = current_norm != base_norm;

    match (user_changed, current_changed) {
        (false, false) => ThreeWayUnitMerge::Unchanged,
        (true, false) => ThreeWayUnitMerge::TakeUser(user_norm),
        (false, true) => ThreeWayUnitMerge::KeepCurrent(current_norm),
        (true, true) if user_norm == current_norm => ThreeWayUnitMerge::Converged(user_norm),
        (true, true) => ThreeWayUnitMerge::Conflict {
            base: base_norm,
            user: user_norm,
            current: current_norm,
        },
    }
}

/// Inspects an externally edited Markdown draft without losing orphan text, missing closures,
/// or duplicated `unit-id` markers so `T03`/`T12` can offer deterministic relinking.
pub fn inspect_draft_markdown_for_sync(
    markdown: &str,
    expected_preamble_empty: bool,
) -> Result<DraftSyncInspection, DraftTemplateError> {
    let without_bom = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    let normalized = normalize_line_endings(without_bom);
    let mut lines = normalized.lines().enumerate().peekable();
    let header = parse_draft_headers(&mut lines)?;

    let body_lines: Vec<(usize, &str)> = lines.collect();
    let mut preamble_lines: Vec<(usize, &str)> = Vec::new();
    let mut active_unit: Option<(TranslationUnitId, usize, Vec<String>)> = None;
    let mut orphan_buf: Option<(usize, usize, Vec<String>)> = None;
    let mut orphan_segments: Vec<OrphanDraftSegment> = Vec::new();
    let mut marker_issues: Vec<SyncMarkerIssue> = Vec::new();
    let mut parsed_by_id: BTreeMap<TranslationUnitId, Vec<(usize, String)>> = BTreeMap::new();
    let mut seen_first_marker = false;
    let mut fence_state: Option<(u8, usize)> = None;

    let flush_orphan = |buf: &mut Option<(usize, usize, Vec<String>)>,
                        orphans: &mut Vec<OrphanDraftSegment>,
                        reason: OrphanReason| {
        if let Some((start_line, end_line, raw_lines)) = buf.take() {
            let trimmed_empty = raw_lines.iter().all(|line| line.trim().is_empty());
            if !trimmed_empty {
                let text = unescape_unit_body_markers(&raw_lines.join("\n"));
                orphans.push(OrphanDraftSegment {
                    segment_index: orphans.len(),
                    start_line,
                    end_line,
                    hint_unit_id: None,
                    reason,
                    text,
                });
            }
        }
    };

    for (pos, &(zero_idx, line)) in body_lines.iter().enumerate() {
        let line_number = zero_idx + 1;
        if let Some((open_char, open_len)) = fence_state {
            if is_closing_fence_for(line, open_char, open_len) {
                fence_state = None;
            }
            push_body_line(
                line,
                line_number,
                seen_first_marker,
                &mut active_unit,
                &mut preamble_lines,
                &mut orphan_buf,
            );
            continue;
        }

        if let Some((open_char, open_len)) = detect_opening_fence(line)
            && has_matching_closing_fence(
                &body_lines[pos + 1..],
                open_char,
                open_len,
                active_unit.as_ref().map(|(id, _, _)| id),
            )
        {
            fence_state = Some((open_char, open_len));
            push_body_line(
                line,
                line_number,
                seen_first_marker,
                &mut active_unit,
                &mut preamble_lines,
                &mut orphan_buf,
            );
            continue;
        }

        match parse_marker_line(line, UNIT_OPEN_PREFIX, line_number) {
            Ok(Some(open_id)) => {
                seen_first_marker = true;
                flush_orphan(
                    &mut orphan_buf,
                    &mut orphan_segments,
                    OrphanReason::ContentOutsideMarkers,
                );
                if let Some((prev_id, prev_open_line, prev_body)) = active_unit.take() {
                    let text = unescape_unit_body_markers(&prev_body.join("\n"));
                    orphan_segments.push(OrphanDraftSegment {
                        segment_index: orphan_segments.len(),
                        start_line: prev_open_line,
                        end_line: line_number.saturating_sub(1),
                        hint_unit_id: Some(prev_id),
                        reason: OrphanReason::UnclosedMarker,
                        text,
                    });
                }
                fence_state = None;
                active_unit = Some((open_id, line_number, Vec::new()));
                continue;
            }
            Ok(None) => {}
            Err(_) => {
                seen_first_marker = true;
                flush_orphan(
                    &mut orphan_buf,
                    &mut orphan_segments,
                    OrphanReason::ContentOutsideMarkers,
                );
                if let Some((prev_id, prev_open_line, prev_body)) = active_unit.take() {
                    let text = unescape_unit_body_markers(&prev_body.join("\n"));
                    orphan_segments.push(OrphanDraftSegment {
                        segment_index: orphan_segments.len(),
                        start_line: prev_open_line,
                        end_line: line_number.saturating_sub(1),
                        hint_unit_id: Some(prev_id),
                        reason: OrphanReason::UnclosedMarker,
                        text,
                    });
                    fence_state = None;
                }
                marker_issues.push(SyncMarkerIssue::InvalidUnitMarker {
                    line_number,
                    raw_line: line.to_owned(),
                });
                continue;
            }
        }

        match parse_marker_line(line, UNIT_CLOSE_PREFIX, line_number) {
            Ok(Some(close_id)) => {
                seen_first_marker = true;
                if let Some((open_id, open_line, body)) = active_unit.take() {
                    fence_state = None;
                    let text = unescape_unit_body_markers(&body.join("\n"));
                    if open_id == close_id {
                        parsed_by_id
                            .entry(open_id)
                            .or_default()
                            .push((open_line, text));
                    } else {
                        orphan_segments.push(OrphanDraftSegment {
                            segment_index: orphan_segments.len(),
                            start_line: open_line,
                            end_line: line_number,
                            hint_unit_id: Some(open_id),
                            reason: OrphanReason::MismatchedClosingMarker,
                            text,
                        });
                    }
                } else {
                    flush_orphan(
                        &mut orphan_buf,
                        &mut orphan_segments,
                        OrphanReason::ContentOutsideMarkers,
                    );
                    marker_issues.push(SyncMarkerIssue::UnexpectedClosingMarker { line_number });
                }
                continue;
            }
            Ok(None) => {}
            Err(_) => {
                seen_first_marker = true;
                flush_orphan(
                    &mut orphan_buf,
                    &mut orphan_segments,
                    OrphanReason::ContentOutsideMarkers,
                );
                if let Some((prev_id, prev_open_line, prev_body)) = active_unit.take() {
                    let text = unescape_unit_body_markers(&prev_body.join("\n"));
                    orphan_segments.push(OrphanDraftSegment {
                        segment_index: orphan_segments.len(),
                        start_line: prev_open_line,
                        end_line: line_number.saturating_sub(1),
                        hint_unit_id: Some(prev_id),
                        reason: OrphanReason::UnclosedMarker,
                        text,
                    });
                    fence_state = None;
                }
                marker_issues.push(SyncMarkerIssue::InvalidUnitMarker {
                    line_number,
                    raw_line: line.to_owned(),
                });
                continue;
            }
        }

        push_body_line(
            line,
            line_number,
            seen_first_marker,
            &mut active_unit,
            &mut preamble_lines,
            &mut orphan_buf,
        );
    }

    if let Some((open_id, open_line, body)) = active_unit.take() {
        let last_line = body_lines
            .last()
            .map(|(idx, _)| idx + 1)
            .unwrap_or(open_line);
        let text = unescape_unit_body_markers(&body.join("\n"));
        orphan_segments.push(OrphanDraftSegment {
            segment_index: orphan_segments.len(),
            start_line: open_line,
            end_line: last_line,
            hint_unit_id: Some(open_id),
            reason: OrphanReason::UnclosedMarker,
            text,
        });
    }
    flush_orphan(
        &mut orphan_buf,
        &mut orphan_segments,
        OrphanReason::ContentOutsideMarkers,
    );

    while preamble_lines
        .last()
        .is_some_and(|(_, line)| line.trim().is_empty())
    {
        preamble_lines.pop();
    }

    let readonly_preamble = if expected_preamble_empty && !preamble_lines.is_empty() {
        let first_line = preamble_lines.first().map(|(ln, _)| *ln).unwrap_or(1);
        let last_line = preamble_lines
            .last()
            .map(|(ln, _)| *ln)
            .unwrap_or(first_line);
        let text = preamble_lines
            .iter()
            .map(|(_, line)| *line)
            .collect::<Vec<_>>()
            .join("\n");
        let cleaned = unescape_unit_body_markers(&text);
        if !cleaned.trim().is_empty() {
            orphan_segments.insert(
                0,
                OrphanDraftSegment {
                    segment_index: 0,
                    start_line: first_line,
                    end_line: last_line,
                    hint_unit_id: None,
                    reason: OrphanReason::PreFirstMarkerWithEmptyPreamble,
                    text: cleaned,
                },
            );
            for (idx, seg) in orphan_segments.iter_mut().enumerate() {
                seg.segment_index = idx;
            }
        }
        None
    } else if preamble_lines.is_empty() {
        None
    } else {
        Some(
            preamble_lines
                .iter()
                .map(|(_, line)| *line)
                .collect::<Vec<_>>()
                .join("\n"),
        )
    };
    let readonly_preamble_sha256 = sha256(readonly_preamble.as_deref().unwrap_or("").as_bytes());

    let mut clean_units = Vec::new();
    let mut duplicate_units = Vec::new();
    for (unit_id, mut occurrences) in parsed_by_id {
        if occurrences.len() == 1 {
            let (_, text) = occurrences.remove(0);
            let rendered_unit_sha256 = sha256(text.as_bytes());
            clean_units.push(ParsedDraftUnit {
                unit_id,
                text,
                rendered_unit_sha256,
            });
        } else {
            duplicate_units.push(DuplicateDraftUnit {
                unit_id,
                occurrences,
            });
        }
    }

    Ok(DraftSyncInspection {
        header,
        readonly_preamble,
        readonly_preamble_sha256,
        clean_units,
        duplicate_units,
        orphan_segments,
        marker_issues,
    })
}

fn push_body_line<'a>(
    line: &'a str,
    line_number: usize,
    seen_first_marker: bool,
    active_unit: &mut Option<(TranslationUnitId, usize, Vec<String>)>,
    preamble_lines: &mut Vec<(usize, &'a str)>,
    orphan_buf: &mut Option<(usize, usize, Vec<String>)>,
) {
    match active_unit {
        Some((_, _, body)) => body.push(line.to_owned()),
        None if !seen_first_marker => {
            if !line.trim().is_empty() || !preamble_lines.is_empty() {
                preamble_lines.push((line_number, line));
            }
        }
        None => match orphan_buf {
            Some((_, end_line, lines)) => {
                *end_line = line_number;
                lines.push(line.to_owned());
            }
            None if !line.trim().is_empty() => {
                *orphan_buf = Some((line_number, line_number, vec![line.to_owned()]));
            }
            None => {}
        },
    }
}
