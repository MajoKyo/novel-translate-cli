//! Pure domain character identity, alias resolution, two-axis timelines, and
//! directed addressing rules with scene exceptions (P03-T06 / P03-D05 / Q16).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::dependency::{DependencyNode, ScopeIdentifier};
use crate::skills::{LocalSkillEntry, LocalSkillPayload, LocalSkillScope};
use crate::workspace::SeriesId;

/// Reading position in the published book (determines what the reader knows so far).
/// Kept distinct from [`StoryPosition`] so flashback story time can never be mixed up
/// with reader reveal progress.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NarrativePosition {
    pub volume: u32,
    pub chapter: u32,
    pub scene: u32,
    pub block_order: u32,
}

impl NarrativePosition {
    pub const fn new(volume: u32, chapter: u32, scene: u32, block_order: u32) -> Self {
        Self {
            volume,
            chapter,
            scene,
            block_order,
        }
    }

    pub const fn at_scene(volume: u32, chapter: u32, scene: u32) -> Self {
        Self::new(volume, chapter, scene, 0)
    }

    pub const fn as_story_position(self) -> StoryPosition {
        StoryPosition {
            volume: self.volume,
            chapter: self.chapter,
            scene: self.scene,
            block_order: self.block_order,
        }
    }
}

impl fmt::Display for NarrativePosition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "Tập {} / Chương {} / Cảnh {} / Đoạn {}",
            self.volume, self.chapter, self.scene, self.block_order
        )
    }
}

/// In-universe chronological event position (used to match relationship state inside flashbacks).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct StoryPosition {
    pub volume: u32,
    pub chapter: u32,
    pub scene: u32,
    pub block_order: u32,
}

impl StoryPosition {
    pub const fn new(volume: u32, chapter: u32, scene: u32, block_order: u32) -> Self {
        Self {
            volume,
            chapter,
            scene,
            block_order,
        }
    }

    pub const fn at_scene(volume: u32, chapter: u32, scene: u32) -> Self {
        Self::new(volume, chapter, scene, 0)
    }

    pub const fn at_start() -> Self {
        Self::new(0, 0, 0, 0)
    }
}

impl fmt::Display for StoryPosition {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "Mốc truyện Tập {} / Chương {} / Cảnh {} / Đoạn {}",
            self.volume, self.chapter, self.scene, self.block_order
        )
    }
}

/// Half-bounded or closed story-time interval. `end_inclusive: None` means ongoing forward
/// from `start` (never retroactive before `start`).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct StoryInterval {
    pub start: StoryPosition,
    pub end_inclusive: Option<StoryPosition>,
}

impl StoryInterval {
    pub const fn from(start: StoryPosition) -> Self {
        Self {
            start,
            end_inclusive: None,
        }
    }

    pub const fn closed(start: StoryPosition, end_inclusive: StoryPosition) -> Self {
        Self {
            start,
            end_inclusive: Some(end_inclusive),
        }
    }

    pub const fn single_scene(volume: u32, chapter: u32, scene: u32) -> Self {
        Self {
            start: StoryPosition::new(volume, chapter, scene, 0),
            end_inclusive: Some(StoryPosition::new(volume, chapter, scene, u32::MAX)),
        }
    }

    pub const fn single_chapter(volume: u32, chapter: u32) -> Self {
        Self {
            start: StoryPosition::new(volume, chapter, 0, 0),
            end_inclusive: Some(StoryPosition::new(volume, chapter, u32::MAX, u32::MAX)),
        }
    }

    pub const fn single_volume(volume: u32) -> Self {
        Self {
            start: StoryPosition::new(volume, 0, 0, 0),
            end_inclusive: Some(StoryPosition::new(volume, u32::MAX, u32::MAX, u32::MAX)),
        }
    }

    pub const fn whole_series() -> Self {
        Self {
            start: StoryPosition::at_start(),
            end_inclusive: None,
        }
    }

    pub fn contains(&self, point: StoryPosition) -> bool {
        point >= self.start && self.end_inclusive.is_none_or(|end| point <= end)
    }

    pub fn is_valid(&self) -> bool {
        self.end_inclusive.is_none_or(|end| end >= self.start)
    }
}

/// Parse Vietnamese/structured position labels such as:
/// - `"Tập 1, chương 1, cảnh 2"`
/// - `"Tập 1 Chương 1"`
/// - `"Tập 1 / Chương 3 / Cảnh 1"`
/// - `"Tập 02 / Chương 04 / đoạn 046"`
/// - `"Tập 1, chương 2"`
/// - `"Tập 1"`
pub fn parse_position_label(label: &str) -> Option<(u32, u32, u32, u32)> {
    let parsed = parse_position_components(label)?;
    Some((
        parsed.volume,
        parsed.chapter.unwrap_or(0),
        parsed.scene.unwrap_or(0),
        parsed.block.unwrap_or(0),
    ))
}

/// Parse a scene/chapter/volume/block scope label into a bounded [`StoryInterval`].
/// Free-text milestones return `None` so callers must bind them explicitly.
pub fn parse_story_interval_label(label: &str) -> Option<StoryInterval> {
    let lower = label.trim().to_lowercase();
    if lower == "toàn bộ bộ truyện" || lower == "whole series" || lower == "toàn series" {
        return Some(StoryInterval::whole_series());
    }
    let parsed = parse_position_components(label)?;
    let v = parsed.volume;
    Some(match (parsed.chapter, parsed.scene, parsed.block) {
        (Some(c), Some(s), Some(b)) => StoryInterval::closed(
            StoryPosition::new(v, c, s, b),
            StoryPosition::new(v, c, s, b),
        ),
        (Some(c), None, Some(b)) => StoryInterval::closed(
            StoryPosition::new(v, c, 0, b),
            StoryPosition::new(v, c, 0, b),
        ),
        (Some(c), Some(s), None) => StoryInterval::single_scene(v, c, s),
        (Some(c), None, None) => StoryInterval::single_chapter(v, c),
        (None, None, None) => StoryInterval::single_volume(v),
        _ => return None,
    })
}

struct ParsedPositionComponents {
    volume: u32,
    chapter: Option<u32>,
    scene: Option<u32>,
    block: Option<u32>,
}

fn parse_position_components(label: &str) -> Option<ParsedPositionComponents> {
    let lower = label.trim().to_lowercase();
    if lower.is_empty() {
        return None;
    }
    let mut volume: Option<u32> = None;
    let mut chapter: Option<u32> = None;
    let mut scene: Option<u32> = None;
    let mut block: Option<u32> = None;

    for raw_part in lower.split([',', '/', ';']) {
        let part = raw_part.trim();
        if part.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = part.split_whitespace().collect();
        let mut idx = 0;
        while idx < tokens.len() {
            let tok = tokens[idx];
            if let Some(num) =
                parse_inline_or_next(&tokens, &mut idx, tok, &["tập", "tap", "vol", "volume"])
            {
                volume = Some(num);
            } else if let Some(num) = parse_inline_or_next(
                &tokens,
                &mut idx,
                tok,
                &["chương", "chuong", "ch", "chapter"],
            ) {
                chapter = Some(num);
            } else if let Some(num) =
                parse_inline_or_next(&tokens, &mut idx, tok, &["cảnh", "canh", "scene", "sc"])
            {
                scene = Some(num);
            } else {
                let num = parse_inline_or_next(
                    &tokens,
                    &mut idx,
                    tok,
                    &["đoạn", "doan", "block", "line", "đ"],
                )?;
                block = Some(num);
            }
        }
    }

    Some(ParsedPositionComponents {
        volume: volume?,
        chapter,
        scene,
        block,
    })
}

fn parse_inline_or_next(
    tokens: &[&str],
    idx: &mut usize,
    tok: &str,
    prefixes: &[&str],
) -> Option<u32> {
    if let Some(num) = extract_prefixed_u32(tok, prefixes) {
        *idx += 1;
        return Some(num);
    }
    let clean = tok.trim_end_matches(['.', ':', '-', '_']);
    if prefixes.contains(&clean)
        && let Some(next_tok) = tokens.get(*idx + 1)
    {
        let digits = next_tok.trim_matches(['.', ':', '-', '_']);
        if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
            let val = digits.parse::<u32>().ok()?;
            *idx += 2;
            return Some(val);
        }
    }
    None
}

fn extract_prefixed_u32(part: &str, prefixes: &[&str]) -> Option<u32> {
    for prefix in prefixes {
        if let Some(rest) = part.strip_prefix(prefix) {
            let trimmed = rest
                .trim_start_matches([' ', '.', ':', '-', '_'])
                .trim_end();
            if !trimmed.is_empty() && trimmed.chars().all(|c| c.is_ascii_digit()) {
                return trimmed.parse::<u32>().ok();
            }
        }
    }
    None
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleProvenance {
    pub source_label: String,
    pub source_line: usize,
    pub source_sha256: Option<[u8; 32]>,
    pub evidence_note: Option<String>,
}

impl RuleProvenance {
    pub fn local(entry_id: &ScopeIdentifier, source_line: usize, note: Option<String>) -> Self {
        Self {
            source_label: format!("local:{}", entry_id.as_str()),
            source_line,
            source_sha256: None,
            evidence_note: note,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AliasRecord {
    pub alias: String,
    pub confirmed: bool,
    pub reader_reveal_from: Option<NarrativePosition>,
    pub valid_story_interval: Option<StoryInterval>,
    pub evidence_ref: Option<String>,
}

impl AliasRecord {
    pub fn confirmed(alias: impl Into<String>) -> Self {
        Self {
            alias: alias.into(),
            confirmed: true,
            reader_reveal_from: None,
            valid_story_interval: None,
            evidence_ref: None,
        }
    }

    pub fn with_reveal(mut self, reveal_from: NarrativePosition) -> Self {
        self.reader_reveal_from = Some(reveal_from);
        self
    }

    pub fn with_story_interval(mut self, interval: StoryInterval) -> Self {
        self.valid_story_interval = Some(interval);
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CharacterEntity {
    pub id: ScopeIdentifier,
    pub source_name: String,
    pub translated_name: String,
    pub aliases: Vec<AliasRecord>,
    pub version: u64,
    pub reader_reveal_from: Option<NarrativePosition>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AddressingModelError {
    DuplicateCharacterId(ScopeIdentifier),
    InvalidStoryInterval {
        rule_id: ScopeIdentifier,
    },
    CrossSeriesRule {
        expected: SeriesId,
        found: SeriesId,
        rule_id: ScopeIdentifier,
    },
}

impl fmt::Display for AddressingModelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateCharacterId(id) => {
                write!(formatter, "trùng ID nhân vật `{}`", id.as_str())
            }
            Self::InvalidStoryInterval { rule_id } => write!(
                formatter,
                "khoảng hiệu lực truyện không hợp lệ ở quy tắc `{}`",
                rule_id.as_str()
            ),
            Self::CrossSeriesRule {
                expected,
                found,
                rule_id,
            } => write!(
                formatter,
                "quy tắc `{}` thuộc bộ `{}` không khớp bộ `{}`",
                rule_id.as_str(),
                found.as_str(),
                expected.as_str()
            ),
        }
    }
}

impl std::error::Error for AddressingModelError {}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum EntityMatchKind {
    Id,
    SourceName,
    TranslatedName,
    ConfirmedAlias,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum AliasUnresolvedReason {
    UnknownEntity,
    RevealNotReached,
    UnconfirmedAlias,
    OutsideStoryTime,
    HintMismatch,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AliasResolution {
    Resolved {
        entity_id: ScopeIdentifier,
        matched_via: EntityMatchKind,
        reveal_from: Option<NarrativePosition>,
    },
    Ambiguous {
        surface: String,
        candidate_ids: Vec<ScopeIdentifier>,
        reason: String,
    },
    Undetermined {
        surface: String,
        reason: AliasUnresolvedReason,
        detail: String,
    },
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CharacterDirectory {
    entities: BTreeMap<ScopeIdentifier, CharacterEntity>,
}

impl CharacterDirectory {
    pub fn new(entities: Vec<CharacterEntity>) -> Result<Self, AddressingModelError> {
        let mut map = BTreeMap::new();
        for entity in entities {
            if map.contains_key(&entity.id) {
                return Err(AddressingModelError::DuplicateCharacterId(entity.id));
            }
            map.insert(entity.id.clone(), entity);
        }
        Ok(Self { entities: map })
    }

    pub fn get(&self, id: &ScopeIdentifier) -> Option<&CharacterEntity> {
        self.entities.get(id)
    }

    pub fn entities(&self) -> impl Iterator<Item = &CharacterEntity> {
        self.entities.values()
    }

    /// Resolve a surface name, ID, or alias at `(reading_pos, story_time)` without leaking
    /// identities whose `reader_reveal_from` has not yet been reached.
    pub fn resolve_entity(
        &self,
        surface: &str,
        reading_pos: NarrativePosition,
        story_time: StoryPosition,
        disambiguating_hint: Option<&ScopeIdentifier>,
    ) -> AliasResolution {
        let needle = surface.trim();
        if needle.is_empty() {
            return AliasResolution::Undetermined {
                surface: surface.to_owned(),
                reason: AliasUnresolvedReason::UnknownEntity,
                detail: "tên hoặc ID nhân vật trống".to_owned(),
            };
        }
        let needle_lower = needle.to_lowercase();

        let mut revealed_active: BTreeMap<
            ScopeIdentifier,
            (EntityMatchKind, Option<NarrativePosition>),
        > = BTreeMap::new();
        let mut hidden_future: BTreeSet<ScopeIdentifier> = BTreeSet::new();
        let mut unconfirmed: BTreeSet<ScopeIdentifier> = BTreeSet::new();
        let mut out_of_time: BTreeSet<ScopeIdentifier> = BTreeSet::new();

        for entity in self.entities.values() {
            let entity_revealed = entity
                .reader_reveal_from
                .is_none_or(|rev| reading_pos >= rev);

            let direct_kind = if entity.id.as_str() == needle {
                Some(EntityMatchKind::Id)
            } else if entity.source_name.trim() == needle {
                Some(EntityMatchKind::SourceName)
            } else if entity.translated_name.trim().to_lowercase() == needle_lower {
                Some(EntityMatchKind::TranslatedName)
            } else {
                None
            };

            if let Some(kind) = direct_kind {
                if entity_revealed {
                    revealed_active
                        .entry(entity.id.clone())
                        .or_insert((kind, entity.reader_reveal_from));
                } else {
                    hidden_future.insert(entity.id.clone());
                }
                continue;
            }

            for alias in &entity.aliases {
                if alias.alias.trim().to_lowercase() != needle_lower {
                    continue;
                }
                if !alias.confirmed {
                    unconfirmed.insert(entity.id.clone());
                    continue;
                }
                let effective_reveal = match (entity.reader_reveal_from, alias.reader_reveal_from) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                };
                if effective_reveal.is_some_and(|rev| reading_pos < rev) {
                    hidden_future.insert(entity.id.clone());
                    continue;
                }
                if alias
                    .valid_story_interval
                    .is_some_and(|interval| !interval.contains(story_time))
                {
                    out_of_time.insert(entity.id.clone());
                    continue;
                }
                revealed_active
                    .entry(entity.id.clone())
                    .or_insert((EntityMatchKind::ConfirmedAlias, effective_reveal));
            }
        }

        if revealed_active.len() == 1 {
            let (entity_id, (matched_via, reveal_from)) =
                revealed_active.into_iter().next().expect("len == 1");
            if let Some(hint) = disambiguating_hint
                && hint != &entity_id
            {
                return AliasResolution::Undetermined {
                    surface: needle.to_owned(),
                    reason: AliasUnresolvedReason::HintMismatch,
                    detail: format!(
                        "gợi ý danh tính `{}` mâu thuẫn với nhân vật duy nhất khớp `{needle}` (`{}`)",
                        hint.as_str(),
                        entity_id.as_str()
                    ),
                };
            }
            return AliasResolution::Resolved {
                entity_id,
                matched_via,
                reveal_from,
            };
        }

        if revealed_active.len() > 1 {
            if let Some(hint) = disambiguating_hint
                && let Some((matched_via, reveal_from)) = revealed_active.get(hint).copied()
            {
                return AliasResolution::Resolved {
                    entity_id: hint.clone(),
                    matched_via,
                    reveal_from,
                };
            }
            let candidate_ids: Vec<ScopeIdentifier> = revealed_active.into_keys().collect();
            return AliasResolution::Ambiguous {
                surface: needle.to_owned(),
                reason: format!(
                    "bí danh `{needle}` khớp nhiều nhân vật ({}); cần làm rõ danh tính",
                    candidate_ids
                        .iter()
                        .map(ScopeIdentifier::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                candidate_ids,
            };
        }

        if !hidden_future.is_empty() {
            return AliasResolution::Undetermined {
                surface: needle.to_owned(),
                reason: AliasUnresolvedReason::RevealNotReached,
                detail: format!(
                    "danh tính của `{needle}` chưa được tiết lộ tại vị trí đọc {reading_pos}"
                ),
            };
        }
        if !unconfirmed.is_empty() {
            return AliasResolution::Undetermined {
                surface: needle.to_owned(),
                reason: AliasUnresolvedReason::UnconfirmedAlias,
                detail: format!("bí danh `{needle}` chưa được người dùng xác nhận"),
            };
        }
        if !out_of_time.is_empty() {
            return AliasResolution::Undetermined {
                surface: needle.to_owned(),
                reason: AliasUnresolvedReason::OutsideStoryTime,
                detail: format!(
                    "bí danh `{needle}` không có hiệu lực tại thời điểm truyện {story_time}"
                ),
            };
        }

        AliasResolution::Undetermined {
            surface: needle.to_owned(),
            reason: AliasUnresolvedReason::UnknownEntity,
            detail: format!("không tìm thấy nhân vật hoặc bí danh `{needle}`"),
        }
    }

    /// Resolve a static speaker/listener reference from a Skill definition to its canonical
    /// `CharacterEntity::id` (matches ID, source name, translated name, or confirmed alias).
    pub fn resolve_definition_ref(&self, surface: &str) -> AliasResolution {
        let needle = surface.trim();
        if needle.is_empty() {
            return AliasResolution::Undetermined {
                surface: surface.to_owned(),
                reason: AliasUnresolvedReason::UnknownEntity,
                detail: "tên hoặc ID nhân vật trống".to_owned(),
            };
        }
        let needle_lower = needle.to_lowercase();
        let mut matches: BTreeMap<ScopeIdentifier, EntityMatchKind> = BTreeMap::new();
        for entity in self.entities.values() {
            if entity.id.as_str() == needle {
                matches
                    .entry(entity.id.clone())
                    .or_insert(EntityMatchKind::Id);
            } else if entity.source_name.trim() == needle {
                matches
                    .entry(entity.id.clone())
                    .or_insert(EntityMatchKind::SourceName);
            } else if entity.translated_name.trim().to_lowercase() == needle_lower {
                matches
                    .entry(entity.id.clone())
                    .or_insert(EntityMatchKind::TranslatedName);
            } else if entity
                .aliases
                .iter()
                .any(|a| a.confirmed && a.alias.trim().to_lowercase() == needle_lower)
            {
                matches
                    .entry(entity.id.clone())
                    .or_insert(EntityMatchKind::ConfirmedAlias);
            }
        }
        if matches.len() == 1 {
            let (entity_id, matched_via) = matches.into_iter().next().expect("len == 1");
            return AliasResolution::Resolved {
                entity_id,
                matched_via,
                reveal_from: None,
            };
        }
        if matches.len() > 1 {
            let candidate_ids: Vec<ScopeIdentifier> = matches.into_keys().collect();
            return AliasResolution::Ambiguous {
                surface: needle.to_owned(),
                reason: format!(
                    "tên `{needle}` khớp nhiều nhân vật ({}); cần dùng mã ID rõ ràng",
                    candidate_ids
                        .iter()
                        .map(ScopeIdentifier::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                candidate_ids,
            };
        }
        AliasResolution::Undetermined {
            surface: needle.to_owned(),
            reason: AliasUnresolvedReason::UnknownEntity,
            detail: format!("không tìm thấy nhân vật `{needle}` trong danh mục"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum SpeechKind {
    Dialogue,
    Narration,
    Quote,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DirectedAddressingRule {
    pub rule_id: ScopeIdentifier,
    pub rule_version: u64,
    pub series_id: SeriesId,
    pub speaker_id: ScopeIdentifier,
    pub listener_id: ScopeIdentifier,
    pub self_term: String,
    pub call_term: String,
    pub context_note: Option<String>,
    pub story_interval: StoryInterval,
    pub reader_reveal_from: Option<NarrativePosition>,
    pub approved: bool,
    pub active_synced: bool,
    pub provenance: RuleProvenance,
}

impl DirectedAddressingRule {
    pub fn dependency_node(&self) -> DependencyNode {
        DependencyNode::AddressingPair {
            rule_id: self.rule_id.clone(),
            speaker_id: self.speaker_id.clone(),
            listener_id: self.listener_id.clone(),
            rule_version: self.rule_version,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AddressingException {
    pub exception_id: ScopeIdentifier,
    pub exception_version: u64,
    pub series_id: SeriesId,
    pub related_rule_id: ScopeIdentifier,
    pub speaker_id: Option<ScopeIdentifier>,
    pub listener_id: Option<ScopeIdentifier>,
    pub override_self_term: Option<String>,
    pub override_call_term: Option<String>,
    /// Bounded scene/chapter/block scope so the exception automatically expires afterwards.
    pub scene_scope: StoryInterval,
    pub reader_reveal_from: Option<NarrativePosition>,
    pub approved: bool,
    pub active_synced: bool,
    pub provenance: RuleProvenance,
}

impl AddressingException {
    pub fn dependency_node(&self) -> DependencyNode {
        DependencyNode::RuleEntry {
            rule_id: self.exception_id.clone(),
            rule_version: self.exception_version,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AddressingQuery {
    pub series_id: SeriesId,
    pub speech_kind: SpeechKind,
    pub speaker_ref: Option<String>,
    pub listener_ref: Option<String>,
    pub speaker_hint_id: Option<ScopeIdentifier>,
    pub listener_hint_id: Option<ScopeIdentifier>,
    pub reading_position: NarrativePosition,
    pub story_time: StoryPosition,
    pub is_flashback: bool,
    pub has_unambiguous_speaker_listener_evidence: bool,
}

impl AddressingQuery {
    pub fn dialogue(
        series_id: SeriesId,
        speaker_ref: impl Into<String>,
        listener_ref: impl Into<String>,
        position: NarrativePosition,
    ) -> Self {
        Self {
            series_id,
            speech_kind: SpeechKind::Dialogue,
            speaker_ref: Some(speaker_ref.into()),
            listener_ref: Some(listener_ref.into()),
            speaker_hint_id: None,
            listener_hint_id: None,
            reading_position: position,
            story_time: position.as_story_position(),
            is_flashback: false,
            has_unambiguous_speaker_listener_evidence: true,
        }
    }

    pub fn flashback_dialogue(
        series_id: SeriesId,
        speaker_ref: impl Into<String>,
        listener_ref: impl Into<String>,
        reading_position: NarrativePosition,
        flashback_story_time: StoryPosition,
    ) -> Self {
        Self {
            series_id,
            speech_kind: SpeechKind::Dialogue,
            speaker_ref: Some(speaker_ref.into()),
            listener_ref: Some(listener_ref.into()),
            speaker_hint_id: None,
            listener_hint_id: None,
            reading_position,
            story_time: flashback_story_time,
            is_flashback: true,
            has_unambiguous_speaker_listener_evidence: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum AddressingUndeterminedReason {
    MissingSpeaker,
    MissingListener,
    InsufficientEvidence,
    SpeakerAliasUnresolved,
    ListenerAliasUnresolved,
    NoMatchingRule,
    RuleRevealNotReached,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExcludedAddressingRule {
    pub rule_id: ScopeIdentifier,
    pub rule_version: u64,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AddressingConflictSource {
    pub rule_id: ScopeIdentifier,
    pub rule_version: u64,
    pub self_term: String,
    pub call_term: String,
    pub provenance: RuleProvenance,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AddressingResolution {
    Resolved {
        speaker_id: ScopeIdentifier,
        listener_id: ScopeIdentifier,
        base_rule_id: ScopeIdentifier,
        base_rule_version: u64,
        applied_exception_id: Option<ScopeIdentifier>,
        applied_exception_version: Option<u64>,
        self_term: String,
        call_term: String,
        is_flashback: bool,
        reading_position: NarrativePosition,
        story_time: StoryPosition,
        dependencies: Vec<DependencyNode>,
        excluded_rules: Vec<ExcludedAddressingRule>,
    },
    NotApplicable {
        speech_kind: SpeechKind,
        reason: String,
    },
    Undetermined {
        reason: AddressingUndeterminedReason,
        detail: String,
        candidate_ids: Vec<ScopeIdentifier>,
        excluded_rules: Vec<ExcludedAddressingRule>,
    },
    Conflict {
        speaker_id: ScopeIdentifier,
        listener_id: ScopeIdentifier,
        conflicting_rule_ids: Vec<ScopeIdentifier>,
        conflicting_sources: Vec<AddressingConflictSource>,
        detail: String,
    },
}

/// Resolve directed addressing (`speaker -> listener`) with strict separation between
/// `reading_position` (reader reveal filter) and `story_time` (flashback timeline filter).
/// Never infers reverse direction (`B -> A` from `A -> B`) and never applies dialogue rules
/// to narration.
pub fn resolve_addressing(
    directory: &CharacterDirectory,
    rules: &[DirectedAddressingRule],
    exceptions: &[AddressingException],
    query: &AddressingQuery,
) -> AddressingResolution {
    if query.speech_kind == SpeechKind::Narration {
        return AddressingResolution::NotApplicable {
            speech_kind: SpeechKind::Narration,
            reason: "Lời kể không áp dụng quy ước xưng hô đối thoại A→B".to_owned(),
        };
    }

    let Some(speaker_ref) = query
        .speaker_ref
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    else {
        return AddressingResolution::Undetermined {
            reason: AddressingUndeterminedReason::MissingSpeaker,
            detail: "Chưa rõ người nói trong lời thoại/trích dẫn".to_owned(),
            candidate_ids: Vec::new(),
            excluded_rules: Vec::new(),
        };
    };

    let Some(listener_ref) = query
        .listener_ref
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    else {
        return AddressingResolution::Undetermined {
            reason: AddressingUndeterminedReason::MissingListener,
            detail: "Chưa rõ người nghe; giữ chưa xác định và không lấy xưng hô của cặp khác"
                .to_owned(),
            candidate_ids: Vec::new(),
            excluded_rules: Vec::new(),
        };
    };

    if !query.has_unambiguous_speaker_listener_evidence {
        return AddressingResolution::Undetermined {
            reason: AddressingUndeterminedReason::InsufficientEvidence,
            detail: "Thiếu căn cứ xác định rõ người nói/người nghe tại vị trí này".to_owned(),
            candidate_ids: Vec::new(),
            excluded_rules: Vec::new(),
        };
    }

    let speaker_id = match directory.resolve_entity(
        speaker_ref,
        query.reading_position,
        query.story_time,
        query.speaker_hint_id.as_ref(),
    ) {
        AliasResolution::Resolved { entity_id, .. } => entity_id,
        AliasResolution::Ambiguous {
            candidate_ids,
            reason,
            ..
        } => {
            return AddressingResolution::Undetermined {
                reason: AddressingUndeterminedReason::SpeakerAliasUnresolved,
                detail: reason,
                candidate_ids,
                excluded_rules: Vec::new(),
            };
        }
        AliasResolution::Undetermined { detail, .. } => {
            return AddressingResolution::Undetermined {
                reason: AddressingUndeterminedReason::SpeakerAliasUnresolved,
                detail,
                candidate_ids: Vec::new(),
                excluded_rules: Vec::new(),
            };
        }
    };

    let listener_id = match directory.resolve_entity(
        listener_ref,
        query.reading_position,
        query.story_time,
        query.listener_hint_id.as_ref(),
    ) {
        AliasResolution::Resolved { entity_id, .. } => entity_id,
        AliasResolution::Ambiguous {
            candidate_ids,
            reason,
            ..
        } => {
            return AddressingResolution::Undetermined {
                reason: AddressingUndeterminedReason::ListenerAliasUnresolved,
                detail: reason,
                candidate_ids,
                excluded_rules: Vec::new(),
            };
        }
        AliasResolution::Undetermined { detail, .. } => {
            return AddressingResolution::Undetermined {
                reason: AddressingUndeterminedReason::ListenerAliasUnresolved,
                detail,
                candidate_ids: Vec::new(),
                excluded_rules: Vec::new(),
            };
        }
    };

    // Sort rules deterministically so input order never affects resolution or conflicts.
    let mut sorted_rules: Vec<&DirectedAddressingRule> = rules.iter().collect();
    sorted_rules.sort_by(|a, b| {
        a.rule_id
            .cmp(&b.rule_id)
            .then(a.rule_version.cmp(&b.rule_version))
    });

    let mut excluded_rules = Vec::new();
    let mut matching_rules: Vec<&DirectedAddressingRule> = Vec::new();
    let mut reveal_blocked_count = 0_usize;

    for rule in sorted_rules {
        if rule.series_id != query.series_id {
            continue;
        }
        // Strict directed pair check: NEVER infer reverse direction B->A or sibling pair A->C.
        if rule.speaker_id != speaker_id || rule.listener_id != listener_id {
            continue;
        }
        if !rule.approved {
            excluded_rules.push(ExcludedAddressingRule {
                rule_id: rule.rule_id.clone(),
                rule_version: rule.rule_version,
                reason: "quy tắc xưng hô chưa được người dùng duyệt".to_owned(),
            });
            continue;
        }
        if !rule.active_synced {
            excluded_rules.push(ExcludedAddressingRule {
                rule_id: rule.rule_id.clone(),
                rule_version: rule.rule_version,
                reason: "quy tắc đang chờ đồng bộ Skill".to_owned(),
            });
            continue;
        }
        if rule
            .reader_reveal_from
            .is_some_and(|rev| query.reading_position < rev)
        {
            reveal_blocked_count += 1;
            excluded_rules.push(ExcludedAddressingRule {
                rule_id: rule.rule_id.clone(),
                rule_version: rule.rule_version,
                reason: format!(
                    "dữ kiện chưa được tiết lộ tại vị trí đọc {}",
                    query.reading_position
                ),
            });
            continue;
        }
        if !rule.story_interval.contains(query.story_time) {
            excluded_rules.push(ExcludedAddressingRule {
                rule_id: rule.rule_id.clone(),
                rule_version: rule.rule_version,
                reason: format!("ngoài khoảng hiệu lực truyện tại {}", query.story_time),
            });
            continue;
        }
        matching_rules.push(rule);
    }

    if matching_rules.is_empty() {
        let reason = if reveal_blocked_count > 0 {
            AddressingUndeterminedReason::RuleRevealNotReached
        } else {
            AddressingUndeterminedReason::NoMatchingRule
        };
        let detail = if reveal_blocked_count > 0 {
            format!(
                "có quy tắc cho {}→{} nhưng chưa tới mốc độc giả được biết tại {}",
                speaker_id, listener_id, query.reading_position
            )
        } else {
            format!(
                "không có quy tắc xưng hô đã duyệt cho chiều {}→{} tại {}",
                speaker_id, listener_id, query.story_time
            )
        };
        return AddressingResolution::Undetermined {
            reason,
            detail,
            candidate_ids: vec![speaker_id, listener_id],
            excluded_rules,
        };
    }

    // Select winning base rule(s):
    // - Bounded rules are more specific than open-ended rules.
    // - Among open-ended rules, a strictly later `start` supersedes an earlier open-ended rule
    //   (progressive relationship evolution, e.g. tôi–cậu -> anh–em).
    // - Two active rules with the same precedence and different `(self_term, call_term)` produce
    //   a deterministic Conflict rather than picking by input order.
    let winners = select_winning_base_rules(&matching_rules);
    if winners.len() > 1 {
        let distinct_terms: BTreeSet<(&str, &str)> = winners
            .iter()
            .map(|r| (r.self_term.as_str(), r.call_term.as_str()))
            .collect();
        if distinct_terms.len() > 1 {
            let conflicting_rule_ids: Vec<ScopeIdentifier> =
                winners.iter().map(|r| r.rule_id.clone()).collect();
            let conflicting_sources: Vec<AddressingConflictSource> = winners
                .iter()
                .map(|r| AddressingConflictSource {
                    rule_id: r.rule_id.clone(),
                    rule_version: r.rule_version,
                    self_term: r.self_term.clone(),
                    call_term: r.call_term.clone(),
                    provenance: r.provenance.clone(),
                })
                .collect();
            return AddressingResolution::Conflict {
                speaker_id,
                listener_id,
                conflicting_rule_ids,
                conflicting_sources,
                detail: "nhiều quy tắc xưng hô cùng hiệu lực mâu thuẫn nhau".to_owned(),
            };
        }
    }
    let base_rule = winners[0];

    // Check scene-scoped exceptions bound to this exact base rule & direction.
    let mut sorted_exceptions: Vec<&AddressingException> = exceptions.iter().collect();
    sorted_exceptions.sort_by(|a, b| {
        a.exception_id
            .cmp(&b.exception_id)
            .then(a.exception_version.cmp(&b.exception_version))
    });

    let mut matching_exceptions = Vec::new();
    for ex in sorted_exceptions {
        if ex.series_id != query.series_id || ex.related_rule_id != base_rule.rule_id {
            continue;
        }
        if ex.speaker_id.as_ref().is_some_and(|s| s != &speaker_id)
            || ex.listener_id.as_ref().is_some_and(|l| l != &listener_id)
        {
            continue;
        }
        if !ex.approved {
            excluded_rules.push(ExcludedAddressingRule {
                rule_id: ex.exception_id.clone(),
                rule_version: ex.exception_version,
                reason: "ngoại lệ xưng hô chưa được duyệt".to_owned(),
            });
            continue;
        }
        if !ex.active_synced {
            excluded_rules.push(ExcludedAddressingRule {
                rule_id: ex.exception_id.clone(),
                rule_version: ex.exception_version,
                reason: "ngoại lệ đang chờ đồng bộ Skill".to_owned(),
            });
            continue;
        }
        if ex
            .reader_reveal_from
            .is_some_and(|rev| query.reading_position < rev)
        {
            excluded_rules.push(ExcludedAddressingRule {
                rule_id: ex.exception_id.clone(),
                rule_version: ex.exception_version,
                reason: "ngoại lệ chưa được tiết lộ tại vị trí đọc".to_owned(),
            });
            continue;
        }
        if !ex.scene_scope.is_valid() || ex.scene_scope.end_inclusive.is_none() {
            excluded_rules.push(ExcludedAddressingRule {
                rule_id: ex.exception_id.clone(),
                rule_version: ex.exception_version,
                reason: "ngoại lệ xưng hô bắt buộc phải có phạm vi kết thúc rõ ràng".to_owned(),
            });
            continue;
        }
        if !ex.scene_scope.contains(query.story_time) {
            excluded_rules.push(ExcludedAddressingRule {
                rule_id: ex.exception_id.clone(),
                rule_version: ex.exception_version,
                reason: format!("ngoại lệ ngoài phạm vi cảnh tại {}", query.story_time),
            });
            continue;
        }
        matching_exceptions.push(ex);
    }

    if matching_exceptions.len() > 1 {
        let distinct_overrides: BTreeSet<(Option<&str>, Option<&str>)> = matching_exceptions
            .iter()
            .map(|e| {
                (
                    e.override_self_term.as_deref(),
                    e.override_call_term.as_deref(),
                )
            })
            .collect();
        if distinct_overrides.len() > 1 {
            return AddressingResolution::Conflict {
                speaker_id,
                listener_id,
                conflicting_rule_ids: matching_exceptions
                    .iter()
                    .map(|e| e.exception_id.clone())
                    .collect(),
                conflicting_sources: matching_exceptions
                    .iter()
                    .map(|e| AddressingConflictSource {
                        rule_id: e.exception_id.clone(),
                        rule_version: e.exception_version,
                        self_term: e
                            .override_self_term
                            .clone()
                            .unwrap_or_else(|| base_rule.self_term.clone()),
                        call_term: e
                            .override_call_term
                            .clone()
                            .unwrap_or_else(|| base_rule.call_term.clone()),
                        provenance: e.provenance.clone(),
                    })
                    .collect(),
                detail: "nhiều ngoại lệ xưng hô trong cùng cảnh mâu thuẫn nhau".to_owned(),
            };
        }
    }

    let mut self_term = base_rule.self_term.clone();
    let mut call_term = base_rule.call_term.clone();
    let mut dependencies = vec![base_rule.dependency_node()];
    let mut applied_exception_id = None;
    let mut applied_exception_version = None;

    if let Some(ex) = matching_exceptions.first().copied() {
        if let Some(override_self) = &ex.override_self_term {
            self_term = override_self.clone();
        }
        if let Some(override_call) = &ex.override_call_term {
            call_term = override_call.clone();
        }
        applied_exception_id = Some(ex.exception_id.clone());
        applied_exception_version = Some(ex.exception_version);
        dependencies.push(ex.dependency_node());
    }

    AddressingResolution::Resolved {
        speaker_id,
        listener_id,
        base_rule_id: base_rule.rule_id.clone(),
        base_rule_version: base_rule.rule_version,
        applied_exception_id,
        applied_exception_version,
        self_term,
        call_term,
        is_flashback: query.is_flashback,
        reading_position: query.reading_position,
        story_time: query.story_time,
        dependencies,
        excluded_rules,
    }
}

fn select_winning_base_rules<'a>(
    matching: &[&'a DirectedAddressingRule],
) -> Vec<&'a DirectedAddressingRule> {
    let max_open_start = matching
        .iter()
        .filter(|r| r.story_interval.end_inclusive.is_none())
        .map(|r| r.story_interval.start)
        .max();
    let bounded: Vec<&'a DirectedAddressingRule> = matching
        .iter()
        .copied()
        .filter(|r| r.story_interval.end_inclusive.is_some())
        .collect();
    if !bounded.is_empty() {
        let Some(open_start) = max_open_start else {
            return bounded;
        };
        let mut winners: Vec<&'a DirectedAddressingRule> = bounded;
        let has_older_bounded = winners.iter().any(|r| r.story_interval.start < open_start);
        if has_older_bounded {
            winners.extend(matching.iter().copied().filter(|r| {
                r.story_interval.end_inclusive.is_none() && r.story_interval.start == open_start
            }));
        }
        return winners;
    }
    let Some(open_start) = max_open_start else {
        return Vec::new();
    };
    matching
        .iter()
        .copied()
        .filter(|r| r.story_interval.start == open_start)
        .collect()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalAddressingUnresolvedEntry {
    pub entry_id: ScopeIdentifier,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BuiltAddressingModel {
    pub directory: CharacterDirectory,
    pub rules: Vec<DirectedAddressingRule>,
    pub exceptions: Vec<AddressingException>,
    pub unresolved_entries: Vec<LocalAddressingUnresolvedEntry>,
}

/// Converts P03-T05 [`LocalSkillEntry`] items (such as `#p03-skill-example`) into a typed
/// addressing model. Free-text milestones (e.g. `"Lần đầu gặp nhau tại Ga Mây"`) must be
/// supplied via `milestone_bindings` and are never guessed from prose.
pub fn build_addressing_model_from_local_entries(
    series_id: &SeriesId,
    entries: &[(LocalSkillEntry, bool, bool)],
    milestone_bindings: &BTreeMap<String, StoryPosition>,
) -> Result<BuiltAddressingModel, AddressingModelError> {
    // Pass 1: build the CharacterDirectory so Pass 2 can resolve Vietnamese names, Japanese
    // names, confirmed aliases, and canonical IDs uniformly.
    let mut characters = Vec::new();
    for (entry, _, _) in entries {
        if let LocalSkillPayload::Character {
            source_name,
            translated_name,
            aliases,
            ..
        } = &entry.payload
        {
            characters.push(CharacterEntity {
                id: entry.id.clone(),
                source_name: source_name.clone(),
                translated_name: translated_name.clone(),
                aliases: aliases
                    .iter()
                    .map(|a| AliasRecord::confirmed(a.clone()))
                    .collect(),
                version: entry.version,
                reader_reveal_from: None,
            });
        }
    }
    let directory = CharacterDirectory::new(characters)?;

    // Pass 2: convert Addressing and Exception entries against `directory`.
    let mut rules = Vec::new();
    let mut exceptions = Vec::new();
    let mut unresolved_entries = Vec::new();

    for (entry, approved, active_synced) in entries {
        match &entry.payload {
            LocalSkillPayload::Addressing {
                speaker,
                listener,
                self_term,
                call_term,
                effective_from,
                reader_reveal,
            } => {
                let speaker_id = match directory.resolve_definition_ref(speaker) {
                    AliasResolution::Resolved { entity_id, .. } => entity_id,
                    AliasResolution::Ambiguous { reason, .. }
                    | AliasResolution::Undetermined { detail: reason, .. } => {
                        unresolved_entries.push(LocalAddressingUnresolvedEntry {
                            entry_id: entry.id.clone(),
                            reason: format!("người nói `{speaker}` chưa xác định: {reason}"),
                        });
                        continue;
                    }
                };
                let listener_id = match directory.resolve_definition_ref(listener) {
                    AliasResolution::Resolved { entity_id, .. } => entity_id,
                    AliasResolution::Ambiguous { reason, .. }
                    | AliasResolution::Undetermined { detail: reason, .. } => {
                        unresolved_entries.push(LocalAddressingUnresolvedEntry {
                            entry_id: entry.id.clone(),
                            reason: format!("người nghe `{listener}` chưa xác định: {reason}"),
                        });
                        continue;
                    }
                };

                let start_pos = milestone_bindings
                    .get(effective_from.trim())
                    .copied()
                    .or_else(|| {
                        parse_position_label(effective_from)
                            .map(|(v, c, s, b)| StoryPosition::new(v, c, s, b))
                    });
                let Some(start) = start_pos else {
                    unresolved_entries.push(LocalAddressingUnresolvedEntry {
                        entry_id: entry.id.clone(),
                        reason: format!(
                            "chưa có mốc neo truyện cho `{effective_from}`; cần gắn vị trí cụ thể"
                        ),
                    });
                    continue;
                };

                let reader_reveal_from = match reader_reveal.as_deref() {
                    None => None,
                    Some(raw) => {
                        let parsed = parse_position_label(raw)
                            .map(|(v, c, s, b)| NarrativePosition::new(v, c, s, b));
                        if parsed.is_none() {
                            unresolved_entries.push(LocalAddressingUnresolvedEntry {
                                entry_id: entry.id.clone(),
                                reason: format!("chưa phân tích được mốc độc giả biết `{raw}`"),
                            });
                            continue;
                        }
                        parsed
                    }
                };

                let story_interval = match &entry.scope {
                    LocalSkillScope::WholeSeries => StoryInterval::from(start),
                    LocalSkillScope::Explicit(label) => match parse_story_interval_label(label) {
                        Some(mut bounded) => {
                            if start > bounded.start {
                                bounded.start = start;
                            }
                            if !bounded.is_valid() {
                                unresolved_entries.push(LocalAddressingUnresolvedEntry {
                                        entry_id: entry.id.clone(),
                                        reason: format!(
                                            "phạm vi `{label}` kết thúc trước mốc bắt đầu `{effective_from}`"
                                        ),
                                    });
                                continue;
                            }
                            bounded
                        }
                        None => {
                            unresolved_entries.push(LocalAddressingUnresolvedEntry {
                                entry_id: entry.id.clone(),
                                reason: format!(
                                    "chưa phân tích được phạm vi `{label}` cho quy tắc xưng hô"
                                ),
                            });
                            continue;
                        }
                    },
                };

                rules.push(DirectedAddressingRule {
                    rule_id: entry.id.clone(),
                    rule_version: entry.version,
                    series_id: series_id.clone(),
                    speaker_id,
                    listener_id,
                    self_term: self_term.clone(),
                    call_term: call_term.clone(),
                    context_note: entry.notes.clone(),
                    story_interval,
                    reader_reveal_from,
                    approved: *approved,
                    active_synced: *active_synced,
                    provenance: RuleProvenance::local(
                        &entry.id,
                        entry.source_line,
                        entry.notes.clone(),
                    ),
                });
            }
            LocalSkillPayload::Exception {
                related_rule_id,
                rule_detail,
            } => {
                let Some(rel_raw) = related_rule_id.as_deref() else {
                    continue;
                };
                let Ok(rel_id) = ScopeIdentifier::parse(rel_raw.trim()) else {
                    unresolved_entries.push(LocalAddressingUnresolvedEntry {
                        entry_id: entry.id.clone(),
                        reason: format!("mã quy tắc liên quan `{rel_raw}` không hợp lệ"),
                    });
                    continue;
                };
                let scene_scope = match &entry.scope {
                    LocalSkillScope::Explicit(label) => match parse_story_interval_label(label) {
                        Some(scope) => {
                            if !scope.is_valid() || scope.end_inclusive.is_none() {
                                unresolved_entries.push(LocalAddressingUnresolvedEntry {
                                    entry_id: entry.id.clone(),
                                    reason: format!(
                                        "ngoại lệ xưng hô `{label}` bắt buộc phải có phạm vi kết thúc rõ ràng"
                                    ),
                                });
                                continue;
                            }
                            scope
                        }
                        None => {
                            unresolved_entries.push(LocalAddressingUnresolvedEntry {
                                entry_id: entry.id.clone(),
                                reason: format!("chưa phân tích được phạm vi ngoại lệ `{label}`"),
                            });
                            continue;
                        }
                    },
                    LocalSkillScope::WholeSeries => {
                        unresolved_entries.push(LocalAddressingUnresolvedEntry {
                            entry_id: entry.id.clone(),
                            reason: "ngoại lệ xưng hô cần phạm vi cảnh/chương cụ thể để tự hết hạn"
                                .to_owned(),
                        });
                        continue;
                    }
                };
                exceptions.push(AddressingException {
                    exception_id: entry.id.clone(),
                    exception_version: entry.version,
                    series_id: series_id.clone(),
                    related_rule_id: rel_id,
                    speaker_id: None,
                    listener_id: None,
                    override_self_term: None,
                    override_call_term: Some(rule_detail.clone()),
                    scene_scope,
                    reader_reveal_from: None,
                    approved: *approved,
                    active_synced: *active_synced,
                    provenance: RuleProvenance::local(
                        &entry.id,
                        entry.source_line,
                        entry.notes.clone(),
                    ),
                });
            }
            _ => {}
        }
    }

    Ok(BuiltAddressingModel {
        directory,
        rules,
        exceptions,
        unresolved_entries,
    })
}
