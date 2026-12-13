//! Deterministic Markdown projection renderer and fence-aware parser (#p03-draft-template, P03-D02).

use std::collections::BTreeSet;
use std::fmt;

use crate::object::ObjectHash;
use crate::revision::{
    OutboxJobId, OutboxProjectedUnit, OutboxProjectionPlan, ProjectionId, RevisionId,
    RevisionValidationError, SourceScopeAnchor, TranslationUnitId, TranslationUnitKind,
    validate_chapter_anchor, validate_relative_workspace_path,
};
use crate::sha256::sha256;
use crate::workspace::VolumeId;

pub const DRAFT_FORMAT_VERSION: u32 = 1;

pub(crate) const UNIT_OPEN_PREFIX: &str = "<!-- unit-id: ";
pub(crate) const UNIT_CLOSE_PREFIX: &str = "<!-- /unit-id: ";
const COMMENT_SUFFIX: &str = " -->";

const RESERVED_HEADER_PREFIXES: &[&str] = &[
    "<!-- translation-format:",
    "<!-- projection-id:",
    "<!-- volume-id:",
    "<!-- epub-sha256:",
    "<!-- mapping-version:",
    "<!-- chapter-anchor:",
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DraftProjectedUnit {
    pub unit_id: TranslationUnitId,
    pub kind: TranslationUnitKind,
    pub revision_id: RevisionId,
    pub text: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DraftProjectionSpec {
    pub scope: SourceScopeAnchor,
    pub chapter_anchor: String,
    pub readonly_preamble: Option<String>,
    pub units: Vec<DraftProjectedUnit>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RenderedDraft {
    pub projection_id: ProjectionId,
    pub markdown: String,
    pub content_sha256: [u8; 32],
    pub readonly_preamble_sha256: [u8; 32],
    pub unit_hashes: Vec<OutboxProjectedUnit>,
}

impl RenderedDraft {
    pub fn into_outbox_plan(
        self,
        job_id: OutboxJobId,
        chapter_anchor: String,
        target_relative_path: String,
        expected_previous_file_sha256: Option<[u8; 32]>,
    ) -> Result<OutboxProjectionPlan, RevisionValidationError> {
        validate_chapter_anchor(&chapter_anchor)?;
        validate_relative_workspace_path(&target_relative_path)?;
        Ok(OutboxProjectionPlan {
            job_id,
            projection_id: self.projection_id,
            chapter_anchor,
            target_relative_path,
            readonly_preamble_sha256: self.readonly_preamble_sha256,
            target_content_sha256: self.content_sha256,
            expected_previous_file_sha256,
            units: self.unit_hashes,
            rendered_markdown: self.markdown,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedDraftHeader {
    pub format_version: u32,
    pub projection_id: ProjectionId,
    pub volume_id: VolumeId,
    pub epub_sha256: [u8; 32],
    pub mapping_version: [u8; 32],
    pub chapter_anchor: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedDraftUnit {
    pub unit_id: TranslationUnitId,
    pub text: String,
    pub rendered_unit_sha256: [u8; 32],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParsedDraftMarkdown {
    pub header: ParsedDraftHeader,
    pub readonly_preamble: Option<String>,
    pub readonly_preamble_sha256: [u8; 32],
    pub units: Vec<ParsedDraftUnit>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DraftTemplateError {
    Validation(RevisionValidationError),
    EmptyUnits,
    DuplicateUnitId(TranslationUnitId),
    ReservedMarkerInReadonlyPreamble,
    MissingHeader(&'static str),
    UnsupportedFormatVersion(u32),
    InvalidHeaderValue {
        key: &'static str,
        value: String,
    },
    ContentOutsideUnitMarkers {
        line_number: usize,
    },
    InvalidUnitMarker {
        line_number: usize,
    },
    NestedUnitMarker {
        line_number: usize,
        unit_id: TranslationUnitId,
    },
    MismatchedClosingMarker {
        line_number: usize,
        expected: TranslationUnitId,
        found: TranslationUnitId,
    },
    UnclosedUnitMarker {
        unit_id: TranslationUnitId,
    },
    UnexpectedClosingMarker {
        line_number: usize,
    },
    ProjectionScopeMismatch,
}

impl From<RevisionValidationError> for DraftTemplateError {
    fn from(value: RevisionValidationError) -> Self {
        Self::Validation(value)
    }
}

impl fmt::Display for DraftTemplateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Validation(err) => err.fmt(formatter),
            Self::EmptyUnits => {
                formatter.write_str("draft projection must contain at least one unit")
            }
            Self::DuplicateUnitId(id) => write!(formatter, "duplicate unit-id marker: {id}"),
            Self::ReservedMarkerInReadonlyPreamble => {
                formatter.write_str("read-only preamble cannot contain structural draft markers")
            }
            Self::MissingHeader(key) => write!(formatter, "missing draft header comment: {key}"),
            Self::UnsupportedFormatVersion(version) => {
                write!(formatter, "unsupported draft format version: {version}")
            }
            Self::InvalidHeaderValue { key, value } => {
                write!(formatter, "invalid value for header '{key}': '{value}'")
            }
            Self::ContentOutsideUnitMarkers { line_number } => write!(
                formatter,
                "unexpected editable content outside unit markers at line {line_number}"
            ),
            Self::InvalidUnitMarker { line_number } => {
                write!(formatter, "malformed unit marker at line {line_number}")
            }
            Self::NestedUnitMarker {
                line_number,
                unit_id,
            } => {
                write!(
                    formatter,
                    "nested opening unit-id {unit_id} at line {line_number}"
                )
            }
            Self::MismatchedClosingMarker {
                line_number,
                expected,
                found,
            } => write!(
                formatter,
                "closing unit marker at line {line_number} closed {found}, expected {expected}"
            ),
            Self::UnclosedUnitMarker { unit_id } => {
                write!(formatter, "missing closing marker for unit-id {unit_id}")
            }
            Self::UnexpectedClosingMarker { line_number } => {
                write!(
                    formatter,
                    "unexpected closing unit marker at line {line_number}"
                )
            }
            Self::ProjectionScopeMismatch => formatter
                .write_str("draft header projection-id does not match declared scope/anchor"),
        }
    }
}

impl std::error::Error for DraftTemplateError {}

pub fn render_draft_markdown(
    spec: &DraftProjectionSpec,
) -> Result<RenderedDraft, DraftTemplateError> {
    if spec.units.is_empty() {
        return Err(DraftTemplateError::EmptyUnits);
    }
    let projection_id = ProjectionId::derive(&spec.scope, &spec.chapter_anchor)?;

    let mut seen_units = BTreeSet::new();
    for unit in &spec.units {
        if !seen_units.insert(unit.unit_id) {
            return Err(DraftTemplateError::DuplicateUnitId(unit.unit_id));
        }
    }

    let normalized_preamble = spec
        .readonly_preamble
        .as_deref()
        .map(normalize_line_endings)
        .filter(|text| !text.is_empty());
    if let Some(preamble) = normalized_preamble.as_deref()
        && contains_structural_marker_outside_fence(preamble)
    {
        return Err(DraftTemplateError::ReservedMarkerInReadonlyPreamble);
    }
    let readonly_preamble_sha256 = sha256(normalized_preamble.as_deref().unwrap_or("").as_bytes());

    let mut output = String::new();
    output.push_str(&format!(
        "<!-- translation-format: {DRAFT_FORMAT_VERSION} -->\n"
    ));
    output.push_str(&format!("<!-- projection-id: {projection_id} -->\n"));
    output.push_str(&format!("<!-- volume-id: {} -->\n", spec.scope.volume_id));
    output.push_str(&format!(
        "<!-- epub-sha256: {} -->\n",
        ObjectHash::from_bytes(spec.scope.epub_sha256)
    ));
    output.push_str(&format!(
        "<!-- mapping-version: {} -->\n",
        ObjectHash::from_bytes(spec.scope.mapping_version)
    ));
    output.push_str(&format!(
        "<!-- chapter-anchor: {} -->\n",
        spec.chapter_anchor
    ));

    if let Some(preamble) = normalized_preamble {
        output.push('\n');
        output.push_str(preamble.trim_end_matches('\n'));
        output.push('\n');
    }

    let mut unit_hashes = Vec::with_capacity(spec.units.len());
    for unit in &spec.units {
        let normalized = normalize_line_endings(&unit.text);
        let escaped = escape_unit_body_markers(&normalized);
        let trimmed = escaped.trim_end_matches('\n');
        output.push('\n');
        output.push_str(&format!(
            "{UNIT_OPEN_PREFIX}{}{COMMENT_SUFFIX}\n",
            unit.unit_id
        ));
        if !trimmed.is_empty() {
            output.push_str(trimmed);
            output.push('\n');
        }
        output.push_str(&format!(
            "{UNIT_CLOSE_PREFIX}{}{COMMENT_SUFFIX}\n",
            unit.unit_id
        ));

        let unescaped = unescape_unit_body_markers(trimmed);
        unit_hashes.push(OutboxProjectedUnit {
            unit_id: unit.unit_id,
            base_revision_id: unit.revision_id.clone(),
            rendered_unit_sha256: sha256(unescaped.as_bytes()),
        });
    }

    let content_sha256 = sha256(output.as_bytes());
    Ok(RenderedDraft {
        projection_id,
        markdown: output,
        content_sha256,
        readonly_preamble_sha256,
        unit_hashes,
    })
}

pub fn parse_draft_markdown(markdown: &str) -> Result<ParsedDraftMarkdown, DraftTemplateError> {
    let without_bom = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    let normalized = normalize_line_endings(without_bom);
    let mut lines = normalized.lines().enumerate().peekable();

    let header = parse_draft_headers(&mut lines)?;

    let body_lines: Vec<(usize, &str)> = lines.collect();
    let mut preamble_lines: Vec<&str> = Vec::new();
    let mut units = Vec::new();
    let mut seen_units = BTreeSet::new();
    let mut active_unit: Option<(TranslationUnitId, Vec<String>)> = None;
    let mut seen_first_unit = false;
    let mut fence_state: Option<(u8, usize)> = None;

    for (pos, &(zero_idx, line)) in body_lines.iter().enumerate() {
        let line_number = zero_idx + 1;
        if let Some((open_char, open_len)) = fence_state {
            if is_closing_fence_for(line, open_char, open_len) {
                fence_state = None;
            }
            match &mut active_unit {
                Some((_, body)) => body.push(line.to_owned()),
                None if !seen_first_unit => preamble_lines.push(line),
                None => return Err(DraftTemplateError::ContentOutsideUnitMarkers { line_number }),
            }
            continue;
        }

        if let Some((open_char, open_len)) = detect_opening_fence(line)
            && has_matching_closing_fence(
                &body_lines[pos + 1..],
                open_char,
                open_len,
                active_unit.as_ref().map(|(id, _)| id),
            )
        {
            fence_state = Some((open_char, open_len));
            match &mut active_unit {
                Some((_, body)) => body.push(line.to_owned()),
                None if !seen_first_unit => preamble_lines.push(line),
                None => return Err(DraftTemplateError::ContentOutsideUnitMarkers { line_number }),
            }
            continue;
        }

        if let Some(open_id) = parse_marker_line(line, UNIT_OPEN_PREFIX, line_number)? {
            seen_first_unit = true;
            if let Some((current, _)) = &active_unit {
                return Err(DraftTemplateError::NestedUnitMarker {
                    line_number,
                    unit_id: *current,
                });
            }
            if !seen_units.insert(open_id) {
                return Err(DraftTemplateError::DuplicateUnitId(open_id));
            }
            active_unit = Some((open_id, Vec::new()));
            continue;
        }
        if let Some(close_id) = parse_marker_line(line, UNIT_CLOSE_PREFIX, line_number)? {
            let Some((open_id, body)) = active_unit.take() else {
                return Err(DraftTemplateError::UnexpectedClosingMarker { line_number });
            };
            if open_id != close_id {
                return Err(DraftTemplateError::MismatchedClosingMarker {
                    line_number,
                    expected: open_id,
                    found: close_id,
                });
            }
            fence_state = None;
            let joined = body.join("\n");
            let text = unescape_unit_body_markers(&joined);
            let rendered_unit_sha256 = sha256(text.as_bytes());
            units.push(ParsedDraftUnit {
                unit_id: open_id,
                text,
                rendered_unit_sha256,
            });
            continue;
        }

        match &mut active_unit {
            Some((_, body)) => body.push(line.to_owned()),
            None if !seen_first_unit => {
                if !line.trim().is_empty() || !preamble_lines.is_empty() {
                    preamble_lines.push(line);
                }
            }
            None => {
                if !line.trim().is_empty() {
                    return Err(DraftTemplateError::ContentOutsideUnitMarkers { line_number });
                }
            }
        }
    }

    if let Some((open_id, _)) = active_unit {
        return Err(DraftTemplateError::UnclosedUnitMarker { unit_id: open_id });
    }
    if units.is_empty() {
        return Err(DraftTemplateError::EmptyUnits);
    }

    while preamble_lines
        .last()
        .is_some_and(|line| line.trim().is_empty())
    {
        preamble_lines.pop();
    }
    let readonly_preamble = if preamble_lines.is_empty() {
        None
    } else {
        Some(preamble_lines.join("\n"))
    };
    let readonly_preamble_sha256 = sha256(readonly_preamble.as_deref().unwrap_or("").as_bytes());

    Ok(ParsedDraftMarkdown {
        header,
        readonly_preamble,
        readonly_preamble_sha256,
        units,
    })
}

pub fn verify_parsed_matches_scope(
    parsed: &ParsedDraftMarkdown,
    scope: &SourceScopeAnchor,
) -> Result<ProjectionId, DraftTemplateError> {
    if parsed.header.volume_id != scope.volume_id
        || parsed.header.epub_sha256 != scope.epub_sha256
        || parsed.header.mapping_version != scope.mapping_version
    {
        return Err(DraftTemplateError::ProjectionScopeMismatch);
    }
    let derived = ProjectionId::derive(scope, &parsed.header.chapter_anchor)?;
    if derived != parsed.header.projection_id {
        return Err(DraftTemplateError::ProjectionScopeMismatch);
    }
    Ok(derived)
}

pub(crate) fn parse_draft_headers<'a, I>(
    lines: &mut std::iter::Peekable<I>,
) -> Result<ParsedDraftHeader, DraftTemplateError>
where
    I: Iterator<Item = (usize, &'a str)>,
{
    let format_version = parse_u32_header(lines, "translation-format")?;
    if format_version != DRAFT_FORMAT_VERSION {
        return Err(DraftTemplateError::UnsupportedFormatVersion(format_version));
    }
    let projection_id = ProjectionId::parse(&parse_string_header(lines, "projection-id")?)
        .map_err(|_| DraftTemplateError::InvalidHeaderValue {
            key: "projection-id",
            value: String::from("<invalid>"),
        })?;
    let volume_raw = parse_string_header(lines, "volume-id")?;
    let volume_id = VolumeId::parse(volume_raw.clone()).map_err(|_| {
        DraftTemplateError::InvalidHeaderValue {
            key: "volume-id",
            value: volume_raw,
        }
    })?;
    let epub_sha256 = parse_hash_header(lines, "epub-sha256")?;
    let mapping_version = parse_hash_header(lines, "mapping-version")?;
    let chapter_anchor = parse_string_header(lines, "chapter-anchor")?;
    validate_chapter_anchor(&chapter_anchor)?;
    Ok(ParsedDraftHeader {
        format_version,
        projection_id,
        volume_id,
        epub_sha256,
        mapping_version,
        chapter_anchor,
    })
}

pub(crate) fn normalize_line_endings(input: &str) -> String {
    input.replace("\r\n", "\n")
}

fn contains_structural_marker_outside_fence(input: &str) -> bool {
    let mut fence_state: Option<(u8, usize)> = None;
    for line in input.lines() {
        if update_fence_state(&mut fence_state, line) {
            continue;
        }
        if fence_state.is_none() && is_structural_marker_line(line) {
            return true;
        }
    }
    false
}

fn is_structural_marker_line(line: &str) -> bool {
    line.starts_with(UNIT_OPEN_PREFIX)
        || line.starts_with(UNIT_CLOSE_PREFIX)
        || RESERVED_HEADER_PREFIXES
            .iter()
            .any(|prefix| line.starts_with(prefix))
}

fn is_already_escaped_marker_line(mut line: &str) -> bool {
    while let Some(rest) = line.strip_prefix("&#38;") {
        line = rest;
    }
    let Some(rest) = line.strip_prefix("&#60;") else {
        return false;
    };
    let candidate = format!("<{rest}");
    is_structural_marker_line(&candidate)
}

fn escape_unit_body_markers(input: &str) -> String {
    let lines: Vec<(usize, &str)> = input.split('\n').enumerate().collect();
    let mut fence_state: Option<(u8, usize)> = None;
    let mut out = Vec::with_capacity(lines.len());
    for (pos, &(_, line)) in lines.iter().enumerate() {
        if let Some((open_char, open_len)) = fence_state {
            if is_closing_fence_for(line, open_char, open_len) {
                fence_state = None;
            }
            out.push(line.to_owned());
            continue;
        }
        if let Some((open_char, open_len)) = detect_opening_fence(line)
            && has_matching_closing_fence(&lines[pos + 1..], open_char, open_len, None)
        {
            fence_state = Some((open_char, open_len));
            out.push(line.to_owned());
            continue;
        }
        if is_structural_marker_line(line) {
            out.push(format!("&#60;{}", &line[1..]));
        } else if is_already_escaped_marker_line(line) {
            out.push(format!("&#38;{line}"));
        } else {
            out.push(line.to_owned());
        }
    }
    out.join("\n")
}

pub(crate) fn unescape_unit_body_markers(input: &str) -> String {
    let lines: Vec<(usize, &str)> = input.split('\n').enumerate().collect();
    let mut fence_state: Option<(u8, usize)> = None;
    let mut out = Vec::with_capacity(lines.len());
    for (pos, &(_, line)) in lines.iter().enumerate() {
        if let Some((open_char, open_len)) = fence_state {
            if is_closing_fence_for(line, open_char, open_len) {
                fence_state = None;
            }
            out.push(line.to_owned());
            continue;
        }
        if let Some((open_char, open_len)) = detect_opening_fence(line)
            && has_matching_closing_fence(&lines[pos + 1..], open_char, open_len, None)
        {
            fence_state = Some((open_char, open_len));
            out.push(line.to_owned());
            continue;
        }
        if let Some(after_amp) = line.strip_prefix("&#38;")
            && is_already_escaped_marker_line(after_amp)
        {
            out.push(after_amp.to_owned());
        } else if let Some(rest) = line.strip_prefix("&#60;") {
            let candidate = format!("<{rest}");
            if is_structural_marker_line(&candidate) {
                out.push(candidate);
            } else {
                out.push(line.to_owned());
            }
        } else {
            out.push(line.to_owned());
        }
    }
    out.join("\n")
}

pub(crate) fn detect_opening_fence(line: &str) -> Option<(u8, usize)> {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let first = trimmed.as_bytes().first().copied()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let count = trimmed.bytes().take_while(|&b| b == first).count();
    if count < 3 {
        return None;
    }
    let info = &trimmed[count..];
    if first == b'`' && info.contains('`') {
        return None;
    }
    Some((first, count))
}

pub(crate) fn is_closing_fence_for(line: &str, open_char: u8, open_len: usize) -> bool {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return false;
    }
    let count = trimmed.bytes().take_while(|&b| b == open_char).count();
    count >= open_len && trimmed[count..].trim().is_empty()
}

pub(crate) fn has_matching_closing_fence(
    remaining: &[(usize, &str)],
    open_char: u8,
    open_len: usize,
    active_unit: Option<&TranslationUnitId>,
) -> bool {
    let expected_close = active_unit.map(|id| format!("{UNIT_CLOSE_PREFIX}{id}{COMMENT_SUFFIX}"));
    let mut close_idx = None;
    let mut saw_unit_close_before_fence_close = false;
    for (idx, &(_, line)) in remaining.iter().enumerate() {
        if is_closing_fence_for(line, open_char, open_len) {
            close_idx = Some(idx);
            break;
        }
        if let Some(expected) = expected_close.as_deref()
            && line == expected
        {
            saw_unit_close_before_fence_close = true;
        }
    }
    let Some(close_idx) = close_idx else {
        return false;
    };
    if !saw_unit_close_before_fence_close {
        return true;
    }
    if let Some(expected) = expected_close.as_deref() {
        return remaining[close_idx + 1..]
            .iter()
            .any(|&(_, line)| line == expected);
    }
    false
}

/// Returns true when `line` opens or closes a CommonMark fenced code block.
fn update_fence_state(fence: &mut Option<(u8, usize)>, line: &str) -> bool {
    match *fence {
        None => {
            if let Some(opened) = detect_opening_fence(line) {
                *fence = Some(opened);
                return true;
            }
            false
        }
        Some((open_char, open_len)) => {
            if is_closing_fence_for(line, open_char, open_len) {
                *fence = None;
                return true;
            }
            false
        }
    }
}

pub(crate) fn parse_marker_line(
    line: &str,
    prefix: &str,
    line_number: usize,
) -> Result<Option<TranslationUnitId>, DraftTemplateError> {
    let Some(rest) = line.strip_prefix(prefix) else {
        return Ok(None);
    };
    let Some(raw_id) = rest.strip_suffix(COMMENT_SUFFIX) else {
        return Err(DraftTemplateError::InvalidUnitMarker { line_number });
    };
    let id = TranslationUnitId::parse(raw_id.trim())
        .map_err(|_| DraftTemplateError::InvalidUnitMarker { line_number })?;
    Ok(Some(id))
}

fn parse_string_header<'a, I>(
    lines: &mut std::iter::Peekable<I>,
    key: &'static str,
) -> Result<String, DraftTemplateError>
where
    I: Iterator<Item = (usize, &'a str)>,
{
    let Some((_, line)) = lines.next() else {
        return Err(DraftTemplateError::MissingHeader(key));
    };
    let prefix = format!("<!-- {key}: ");
    let Some(rest) = line.strip_prefix(&prefix) else {
        return Err(DraftTemplateError::MissingHeader(key));
    };
    let Some(value) = rest.strip_suffix(COMMENT_SUFFIX) else {
        return Err(DraftTemplateError::InvalidHeaderValue {
            key,
            value: line.to_owned(),
        });
    };
    Ok(value.trim().to_owned())
}

fn parse_u32_header<'a, I>(
    lines: &mut std::iter::Peekable<I>,
    key: &'static str,
) -> Result<u32, DraftTemplateError>
where
    I: Iterator<Item = (usize, &'a str)>,
{
    let raw = parse_string_header(lines, key)?;
    raw.parse::<u32>()
        .map_err(|_| DraftTemplateError::InvalidHeaderValue { key, value: raw })
}

fn parse_hash_header<'a, I>(
    lines: &mut std::iter::Peekable<I>,
    key: &'static str,
) -> Result<[u8; 32], DraftTemplateError>
where
    I: Iterator<Item = (usize, &'a str)>,
{
    let raw = parse_string_header(lines, key)?;
    let parsed = ObjectHash::parse(&raw)
        .map_err(|_| DraftTemplateError::InvalidHeaderValue { key, value: raw })?;
    Ok(*parsed.as_bytes())
}
