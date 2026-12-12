//! Resolve a browser source pointer for the existing preview/confirm UI.
use super::*;
use nt_tui::BookPosition;

impl BookReader {
    pub fn edit_position(
        &self,
        context: &BookReadContext,
        entry: BookEntryId,
        source: Option<&BookSourceLocation>,
    ) -> Result<BookPosition, BookError> {
        let book = self.for_context(context)?;
        let span = book.spans.get(entry.0).ok_or(BookError::InvalidEdit)?;
        let record = book.record.as_ref().ok_or(BookError::InvalidSource)?;
        let mut offset = 0_u64;
        for (index, range) in ranges(record, span.row)?.iter().enumerate() {
            let count = u64::from(range.end - range.start);
            let unit = match source {
                Some(source)
                    if source.path == range.canonical_path
                        && source
                            .block
                            .is_some_and(|id| *id.as_bytes() == range.block_id.0)
                        && source
                            .start
                            .is_some_and(|at| at >= range.start && at < range.end) =>
                {
                    source.start.ok_or(BookError::InvalidEdit)?
                }
                None if span.start >= offset && span.start < offset + count => {
                    range.start
                        + u32::try_from(span.start - offset).map_err(|_| BookError::InvalidEdit)?
                }
                _ => {
                    offset += count;
                    continue;
                }
            };
            let relative = offset + u64::from(unit - range.start);
            if relative < span.start || relative >= span.end {
                return Err(BookError::InvalidEdit);
            }
            return Ok(BookPosition {
                row: span.row,
                range: index,
                unit,
            });
        }
        Err(BookError::InvalidEdit)
    }
}
