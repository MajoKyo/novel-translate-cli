use super::*;
use crate::import_codec::{StoredProtectedUnit, StoredUnitRun};

pub(super) fn page(
    book: &CachedBook,
    context: &BookReadContext,
    entry: BookEntryId,
    start: u64,
    limit: usize,
) -> Result<BookReadPage, BookError> {
    let span = *book.spans.get(entry.0).ok_or(BookError::InvalidEdit)?;
    if start > span.end - span.start {
        return Err(BookError::InvalidEdit);
    }
    let record = book.record.as_ref().ok_or(BookError::InvalidSource)?;
    let requested_start = span.start + start;
    let requested_end = span
        .end
        .min(requested_start.saturating_add(limit.clamp(1, MAX_PAGE_UNITS) as u64));
    let mut items: Vec<BookReadItem> = Vec::new();
    let mut used_bytes = 0usize;
    let mut processed = 0_u64;
    let mut row_offset = 0_u64;
    'ranges: for range in ranges(record, span.row)? {
        let range_end = row_offset + u64::from(range.end - range.start);
        if range_end <= requested_start {
            row_offset = range_end;
            continue;
        }
        if row_offset >= requested_end {
            break;
        }
        let left = range.start
            + u32::try_from(requested_start.saturating_sub(row_offset))
                .map_err(|_| BookError::InvalidEdit)?;
        let right = range.start
            + u32::try_from((requested_end - row_offset).min(u64::from(range.end - range.start)))
                .map_err(|_| BookError::InvalidEdit)?;
        let &(document, block) = book
            .blocks
            .get(&range.block_id.0)
            .ok_or(BookError::InvalidSource)?;
        let block = &record.source_index.documents[document].blocks[block];
        let heading = matches!(
            block.element_name.as_str(),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
        );
        let mut offset = 0_u32;
        for run in &block.unit_runs {
            if offset >= right {
                break;
            }
            match run {
                StoredUnitRun::Text(text) => {
                    let valid = text.validate().map_err(|_| BookError::InvalidSource)?;
                    let end = offset + valid.unit_count();
                    if left < end {
                        for (ordinal, unit) in valid
                            .units()
                            .skip(left.saturating_sub(offset) as usize)
                            .take((right.min(end) - left.max(offset)) as usize)
                            .enumerate()
                        {
                            if used_bytes.saturating_add(unit.text.len()) > MAX_PAGE_BYTES {
                                if processed == 0 {
                                    return Err(BookError::ReadLimit);
                                }
                                break 'ranges;
                            }
                            let at = left.max(offset)
                                + u32::try_from(ordinal).map_err(|_| BookError::ReadLimit)?;
                            push_text(&mut items, range, at, clean(unit.text), heading);
                            used_bytes += unit.text.len();
                            processed += 1;
                        }
                    }
                    offset = end;
                }
                StoredUnitRun::Protected(run) => {
                    if offset >= left {
                        let bytes = match &run.unit {
                            StoredProtectedUnit::Ruby {
                                base, annotation, ..
                            } => base.len().saturating_add(annotation.len()),
                            StoredProtectedUnit::MarkerPair { kind, .. } => kind.len(),
                            _ => 0,
                        };
                        if used_bytes.saturating_add(bytes) > MAX_PAGE_BYTES {
                            if processed == 0 {
                                return Err(BookError::ReadLimit);
                            }
                            break 'ranges;
                        }
                        let content = match &run.unit {
                            StoredProtectedUnit::Image { .. } => BookReadContent::Image {
                                occurrence: *book
                                    .occurrences
                                    .get(&(block.id.0, offset))
                                    .ok_or(BookError::InvalidSource)?,
                            },
                            StoredProtectedUnit::Ruby {
                                base, annotation, ..
                            } => BookReadContent::Ruby {
                                base: clean(base),
                                annotation: clean(annotation),
                            },
                            StoredProtectedUnit::LineBreak { .. } => BookReadContent::LineBreak,
                            StoredProtectedUnit::SceneBreak { .. } => BookReadContent::SceneBreak,
                            StoredProtectedUnit::MarkerPair { kind, .. } => {
                                BookReadContent::Marker { label: clean(kind) }
                            }
                        };
                        let mut source = location(range);
                        source.start = Some(offset);
                        source.end = Some(offset + 1);
                        items.push(BookReadItem {
                            source,
                            content,
                            paragraph_end: false,
                        });
                        used_bytes += bytes;
                        processed += 1;
                    }
                    offset += 1;
                }
            }
        }
        if right == range.end
            && let Some(last) = items.last_mut()
        {
            last.paragraph_end = true;
        }
        row_offset = range_end;
    }
    let next = start + processed;
    Ok(BookReadPage {
        context: context.clone(),
        entry,
        start,
        next: (next < span.end - span.start).then_some(next),
        items,
    })
}

fn push_text(
    items: &mut Vec<BookReadItem>,
    range: &StoredBlockRange,
    offset: u32,
    text: String,
    heading: bool,
) {
    if let Some(last) = items.last_mut()
        && last
            .source
            .block
            .is_some_and(|id| *id.as_bytes() == range.block_id.0)
        && last.source.end == Some(offset)
        && let BookReadContent::Text {
            text: previous,
            heading: previous_heading,
        } = &mut last.content
        && *previous_heading == heading
    {
        previous.push_str(&text);
        last.source.end = Some(offset + 1);
        last.paragraph_end = false;
        return;
    }
    let mut source = location(range);
    source.start = Some(offset);
    source.end = Some(offset + 1);
    items.push(BookReadItem {
        source,
        content: BookReadContent::Text { text, heading },
        paragraph_end: false,
    });
}
