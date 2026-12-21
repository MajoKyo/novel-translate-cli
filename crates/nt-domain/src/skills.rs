//! Pure domain Skills contracts: shared free-form Markdown, bounded YAML frontmatter,
//! lookup indexing, and series-local v1 six-section Skill template (P03-D04).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::dependency::ScopeIdentifier;
use crate::sha256::Sha256Hasher;

pub const SKILL_FORMAT_VERSION: u32 = 1;
pub const MAX_SHARED_FILE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_SHARED_INDEX_SECTIONS: usize = 16_384;
pub const MAX_LOCAL_SKILL_BYTES: usize = 1024 * 1024;

pub fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256Hasher::new();
    hasher.update(bytes);
    hasher.finalize()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    crate::object::ObjectHash::from_bytes(sha256_bytes(bytes)).to_hex()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct D04ParsingLimits {
    pub max_file_bytes: usize,
    pub max_sections: usize,
}

impl Default for D04ParsingLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: MAX_SHARED_FILE_BYTES,
            max_sections: MAX_SHARED_INDEX_SECTIONS,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum WorkspaceArtifactKind {
    ChapterDraftMarkdown,
    SeriesLocalSkill,
}

/// Detects app-managed workspace Markdown files so shared library scanning/registration
/// excludes them from the global shared index (#p03-draft-template, TC05k).
pub fn detect_workspace_artifact(raw_bytes: &[u8]) -> Option<WorkspaceArtifactKind> {
    let prefix_len = raw_bytes.len().min(2048);
    let text = std::str::from_utf8(&raw_bytes[..prefix_len])
        .or_else(|_| std::str::from_utf8(raw_bytes).map(|s| &s[..s.len().min(2048)]))
        .ok()?;
    let trimmed = text.strip_prefix('\u{feff}').unwrap_or(text);
    for line in trimmed.lines().take(24) {
        let t = line.trim();
        if t.starts_with("<!-- translation-format:") {
            return Some(WorkspaceArtifactKind::ChapterDraftMarkdown);
        }
        if t.starts_with("<!-- skill-format:") {
            return Some(WorkspaceArtifactKind::SeriesLocalSkill);
        }
    }
    None
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum SharedContentRole {
    Guideline,
    Lookup,
    Example,
    Critique,
    Style,
    Formatting,
    Reference,
}

impl SharedContentRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Guideline => "guideline",
            Self::Lookup => "lookup",
            Self::Example => "example",
            Self::Critique => "critique",
            Self::Style => "style",
            Self::Formatting => "formatting",
            Self::Reference => "reference",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "guideline" | "huong-dan" | "hướng dẫn" | "hướng dẫn bắt buộc" => {
                Some(Self::Guideline)
            }
            "lookup" | "tra-cuu" | "tra cứu" => Some(Self::Lookup),
            "example" | "vi-du" | "ví dụ" => Some(Self::Example),
            "critique" | "guardrail" | "phe-binh" | "phê bình" => Some(Self::Critique),
            "style" | "van-phong" | "văn phong" => Some(Self::Style),
            "formatting" | "dinh-dang" | "định dạng" => Some(Self::Formatting),
            "reference" | "tham-khao" | "tham khảo" => Some(Self::Reference),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum SkillStage {
    Translation,
    Review,
}

impl SkillStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Translation => "translation",
            Self::Review => "review",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "translation" | "translate" | "dich" | "dịch" => Some(Self::Translation),
            "review" | "kiem-duyet" => Some(Self::Review),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum SkillActivationMode {
    Always,
    Contextual,
}

impl SkillActivationMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::Contextual => "contextual",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "always" => Some(Self::Always),
            "contextual" => Some(Self::Contextual),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SharedFrontmatter {
    pub name: Option<String>,
    /// Advisory version string authored in YAML. Never replaces content SHA-256!
    pub declared_version: Option<String>,
    pub suggested_role: Option<SharedContentRole>,
    pub languages: Vec<String>,
    pub stages: Vec<SkillStage>,
    pub activation: Option<SkillActivationMode>,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TableData {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GuardrailPair {
    pub bad_label: String,
    pub bad_text: String,
    pub good_label: String,
    pub good_text: String,
    pub explanation: Option<String>,
    pub language: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GoldExampleGroup {
    pub source_jp: Option<String>,
    pub english: Option<String>,
    pub vietnamese: Option<String>,
    pub explanation: Option<String>,
}

impl GoldExampleGroup {
    pub fn matches_target_language(&self, lang: &str) -> bool {
        match lang.trim().to_ascii_lowercase().as_str() {
            "vi" | "ja-vi" => self.vietnamese.is_some(),
            "en" | "ja-en" => self.english.is_some(),
            _ => true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharedMarkdownSection {
    pub index: usize,
    pub heading: String,
    pub heading_path: Vec<String>,
    pub level: u8,
    pub start_line: usize,
    pub end_line: usize,
    pub suggested_role: SharedContentRole,
    pub is_mandatory_rule: bool,
    pub languages: Vec<String>,
    pub lead_in: Option<String>,
    pub body: String,
    pub tables: Vec<TableData>,
    pub guardrails: Vec<GuardrailPair>,
    pub gold_examples: Vec<GoldExampleGroup>,
    pub code_blocks: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharedMarkdownDocument {
    pub source_sha256: [u8; 32],
    pub byte_len: usize,
    pub frontmatter: Option<SharedFrontmatter>,
    pub frontmatter_warnings: Vec<String>,
    pub sections: Vec<SharedMarkdownSection>,
    /// Case-folded & exact lookup keys mapping headings/entries to section indices.
    pub lookup_index: BTreeMap<String, Vec<usize>>,
}

/// Matches language tags symmetrically on hyphen boundaries (e.g. `"ja-vi"` matches `"vi"`
/// and `"vi"` matches `"ja-vi"`, while `"en"` or `"svi"` does not match `"vi"`).
pub fn language_tag_matches(candidate: &str, target: &str) -> bool {
    let c = candidate.trim().to_ascii_lowercase();
    let t = target.trim().to_ascii_lowercase();
    c == t || c.ends_with(&format!("-{t}")) || t.ends_with(&format!("-{c}"))
}

impl SharedMarkdownDocument {
    /// Retrieve matching sections for a lookup key (Kanji / heading / term) without loading
    /// the entire library into downstream prompt context (TC05g).
    pub fn lookup(&self, key: &str, target_language: Option<&str>) -> Vec<&SharedMarkdownSection> {
        let mut indices = BTreeSet::new();
        if let Some(exact) = self.lookup_index.get(key.trim()) {
            indices.extend(exact.iter().copied());
        }
        let folded = key.trim().to_lowercase();
        if let Some(lower_hits) = self.lookup_index.get(&folded) {
            indices.extend(lower_hits.iter().copied());
        }
        indices
            .into_iter()
            .filter_map(|idx| self.sections.get(idx))
            .filter(|section| match target_language {
                None => true,
                Some(lang) => {
                    section.languages.is_empty()
                        || section
                            .languages
                            .iter()
                            .any(|l| language_tag_matches(l, lang))
                        || section
                            .gold_examples
                            .iter()
                            .any(|ex| ex.matches_target_language(lang))
                }
            })
            .collect()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SkillParseError {
    SizeLimitExceeded { limit: usize, found: usize },
    SectionLimitExceeded { limit: usize, found: usize },
    InvalidUtf8,
    UnsupportedSkillFormat { found: u32, supported: u32 },
    ForbiddenWorkspaceArtifact(WorkspaceArtifactKind),
}

impl fmt::Display for SkillParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SizeLimitExceeded { limit, found } => {
                write!(
                    formatter,
                    "tệp Skill vượt giới hạn D04 ({found} > {limit} bytes)"
                )
            }
            Self::SectionLimitExceeded { limit, found } => write!(
                formatter,
                "số mục chỉ mục vượt giới hạn D04 ({found} > {limit} mục)"
            ),
            Self::InvalidUtf8 => write!(formatter, "nội dung tệp không phải UTF-8 hợp lệ"),
            Self::UnsupportedSkillFormat { found, supported } => write!(
                formatter,
                "phiên bản skill-format={found} chưa hỗ trợ (chỉ hỗ trợ v{supported})"
            ),
            Self::ForbiddenWorkspaceArtifact(kind) => write!(
                formatter,
                "loại trừ tệp workspace ({kind:?}) khỏi thư viện chung"
            ),
        }
    }
}

impl std::error::Error for SkillParseError {}

pub fn parse_shared_markdown(raw_bytes: &[u8]) -> Result<SharedMarkdownDocument, SkillParseError> {
    parse_shared_markdown_with_limits(raw_bytes, D04ParsingLimits::default())
}

pub fn parse_shared_markdown_with_limits(
    raw_bytes: &[u8],
    limits: D04ParsingLimits,
) -> Result<SharedMarkdownDocument, SkillParseError> {
    if raw_bytes.len() > limits.max_file_bytes {
        return Err(SkillParseError::SizeLimitExceeded {
            limit: limits.max_file_bytes,
            found: raw_bytes.len(),
        });
    }
    let source_sha256 = sha256_bytes(raw_bytes);
    if let Some(artifact) = detect_workspace_artifact(raw_bytes) {
        return Err(SkillParseError::ForbiddenWorkspaceArtifact(artifact));
    }
    let text = std::str::from_utf8(raw_bytes).map_err(|_| SkillParseError::InvalidUtf8)?;
    let without_bom = text.strip_prefix('\u{feff}').unwrap_or(text);
    let normalized = without_bom.replace("\r\n", "\n");

    let (frontmatter, frontmatter_warnings, body_start_line, rest_text) =
        parse_optional_frontmatter(&normalized);
    let default_role = frontmatter
        .as_ref()
        .and_then(|fm| fm.suggested_role)
        .unwrap_or(SharedContentRole::Reference);
    let default_languages = frontmatter
        .as_ref()
        .map(|fm| fm.languages.clone())
        .unwrap_or_default();

    let sections = parse_markdown_sections(
        rest_text,
        body_start_line,
        default_role,
        &default_languages,
        limits.max_sections,
    )?;

    let mut lookup_index: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for section in &sections {
        let keys = extract_lookup_keys(section);
        for key in keys {
            let entry = lookup_index.entry(key).or_default();
            if !entry.contains(&section.index) {
                entry.push(section.index);
            }
        }
    }

    Ok(SharedMarkdownDocument {
        source_sha256,
        byte_len: raw_bytes.len(),
        frontmatter,
        frontmatter_warnings,
        sections,
        lookup_index,
    })
}

fn parse_optional_frontmatter(
    normalized: &str,
) -> (Option<SharedFrontmatter>, Vec<String>, usize, &str) {
    let mut warnings = Vec::new();
    if !normalized.starts_with("---\n") {
        return (None, warnings, 1, normalized);
    }
    let after_open = &normalized["---\n".len()..];
    let (yaml_block, rest) = if after_open == "---" {
        ("", "")
    } else if let Some(after_dash) = after_open.strip_prefix("---\n") {
        ("", after_dash)
    } else if let Some(close_pos) = after_open.find("\n---") {
        let block = &after_open[..close_pos];
        let after_close = &after_open[close_pos..];
        let skip_close = if after_close.starts_with("\n---\n") {
            "\n---\n".len()
        } else if after_close == "\n---" {
            "\n---".len()
        } else {
            warnings.push("YAML frontmatter kết thúc không chuẩn; bỏ qua khai báo".to_owned());
            return (None, warnings, 1, normalized);
        };
        (block, &after_close[skip_close..])
    } else {
        warnings.push(
            "YAML frontmatter mở bằng `---` nhưng không đóng; giữ nguyên như văn bản".to_owned(),
        );
        return (None, warnings, 1, normalized);
    };
    let consumed_lines = normalized[..normalized.len() - rest.len()].lines().count();

    let mut fm = SharedFrontmatter::default();
    for raw_line in yaml_block.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key_raw, val_raw)) = line.split_once(':') else {
            warnings.push(format!("Dòng frontmatter không hợp lệ bị bỏ qua: `{line}`"));
            continue;
        };
        let key = key_raw.trim();
        let val = val_raw.trim().trim_matches('"').trim_matches('\'');
        match key {
            "name" => {
                if !val.is_empty() {
                    fm.name = Some(val.to_owned());
                }
            }
            "version" => {
                if !val.is_empty() {
                    fm.declared_version = Some(val.to_owned());
                }
            }
            "type" | "role" => match SharedContentRole::parse(val) {
                Some(role) => fm.suggested_role = Some(role),
                None => warnings.push(format!("Vai trò YAML lạ `{val}` không tự nâng quyền")),
            },
            "languages" => {
                fm.languages = parse_yaml_list(val_raw);
                if fm.languages.is_empty() {
                    warnings.push("Trường YAML `languages` trống hoặc sai cú pháp".to_owned());
                }
            }
            "stages" => {
                for item in parse_yaml_list(val_raw) {
                    if let Some(st) = SkillStage::parse(&item) {
                        fm.stages.push(st);
                    } else {
                        warnings.push(format!("Bước YAML lạ `{item}` bị bỏ qua"));
                    }
                }
            }
            "activation" => match SkillActivationMode::parse(val) {
                Some(mode) => fm.activation = Some(mode),
                None => warnings.push(format!("Chế độ activation YAML lạ `{val}` bị bỏ qua")),
            },
            "tags" => {
                fm.tags = parse_yaml_list(val_raw);
            }
            "priority" | "approved" | "auto_enable" | "status" | "trust" | "authority" => {
                warnings.push(format!(
                    "Nhãn tự khai báo `{key}: {val}` bị từ chối: nội dung trong file không tự cấp quyền hay ưu tiên"
                ));
            }
            unknown => {
                warnings.push(format!(
                    "Trường frontmatter `{unknown}` không nằm trong chuẩn D04 (chỉ hiển thị thông tin)"
                ));
            }
        }
    }

    (Some(fm), warnings, consumed_lines + 1, rest)
}

fn parse_yaml_list(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    let inner = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(trimmed);
    inner
        .split(',')
        .map(|part| part.trim().trim_matches('"').trim_matches('\'').to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

struct PendingSection<'a> {
    heading: String,
    heading_path: Vec<String>,
    level: u8,
    start_line: usize,
    lines: Vec<&'a str>,
}

fn parse_markdown_sections(
    text: &str,
    first_line_no: usize,
    default_role: SharedContentRole,
    default_languages: &[String],
    max_sections: usize,
) -> Result<Vec<SharedMarkdownSection>, SkillParseError> {
    let mut stack: Vec<(u8, String)> = Vec::new();
    let mut pending: Vec<PendingSection<'_>> = Vec::new();
    let mut current: Option<PendingSection<'_>> = None;
    let mut active_fence: Option<char> = None;

    for (offset, line) in text.lines().enumerate() {
        let line_no = first_line_no + offset;
        let trimmed = line.trim_start();
        if let Some(fence_ch) = active_fence {
            if trimmed.starts_with(fence_ch)
                && trimmed.chars().take_while(|&c| c == fence_ch).count() >= 3
            {
                active_fence = None;
            }
            if let Some(cur) = current.as_mut() {
                cur.lines.push(line);
            }
            continue;
        }
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            let fence_ch = trimmed.chars().next().expect("fence char");
            active_fence = Some(fence_ch);
            if current.is_none() {
                current = Some(PendingSection {
                    heading: String::new(),
                    heading_path: Vec::new(),
                    level: 0,
                    start_line: line_no,
                    lines: Vec::new(),
                });
            }
            if let Some(cur) = current.as_mut() {
                cur.lines.push(line);
            }
            continue;
        }

        if let Some((level, title)) = parse_atx_heading(trimmed) {
            if let Some(finished) = current.take()
                && !(finished.heading.is_empty()
                    && finished.lines.iter().all(|l| l.trim().is_empty()))
            {
                pending.push(finished);
                if pending.len() > max_sections {
                    return Err(SkillParseError::SectionLimitExceeded {
                        limit: max_sections,
                        found: pending.len(),
                    });
                }
            }
            while stack.last().is_some_and(|(lvl, _)| *lvl >= level) {
                stack.pop();
            }
            stack.push((level, title.to_owned()));
            let heading_path = stack.iter().map(|(_, h)| h.clone()).collect();
            current = Some(PendingSection {
                heading: title.to_owned(),
                heading_path,
                level,
                start_line: line_no,
                lines: Vec::new(),
            });
        } else {
            if current.is_none() {
                current = Some(PendingSection {
                    heading: String::new(),
                    heading_path: Vec::new(),
                    level: 0,
                    start_line: line_no,
                    lines: Vec::new(),
                });
            }
            if let Some(cur) = current.as_mut() {
                cur.lines.push(line);
            }
        }
    }
    if let Some(finished) = current.take()
        && !(finished.heading.is_empty() && finished.lines.iter().all(|l| l.trim().is_empty()))
    {
        pending.push(finished);
    }
    if pending.len() > max_sections {
        return Err(SkillParseError::SectionLimitExceeded {
            limit: max_sections,
            found: pending.len(),
        });
    }

    let mut out = Vec::with_capacity(pending.len());
    for raw_sec in pending {
        if raw_sec.heading.is_empty() && raw_sec.lines.iter().all(|l| l.trim().is_empty()) {
            continue;
        }
        let end_line = raw_sec.start_line + raw_sec.lines.len();
        let body = raw_sec.lines.join("\n").trim().to_owned();
        let (suggested_role, is_mandatory_rule) =
            infer_section_role(&raw_sec.heading_path, &body, default_role);
        let tables = extract_markdown_tables(&raw_sec.lines);
        let lead_in = extract_lead_in(&raw_sec.lines);
        let guardrails = extract_guardrails(&raw_sec.lines);
        let gold_examples = extract_gold_examples(&raw_sec.lines);
        let code_blocks = extract_code_blocks(&raw_sec.lines);
        let mut languages = default_languages.to_vec();
        for ex in &gold_examples {
            if ex.vietnamese.is_some() && !languages.iter().any(|l| l.eq_ignore_ascii_case("vi")) {
                languages.push("vi".to_owned());
            }
            if ex.english.is_some() && !languages.iter().any(|l| l.eq_ignore_ascii_case("en")) {
                languages.push("en".to_owned());
            }
        }
        out.push(SharedMarkdownSection {
            index: out.len(),
            heading: raw_sec.heading,
            heading_path: raw_sec.heading_path,
            level: raw_sec.level,
            start_line: raw_sec.start_line,
            end_line,
            suggested_role,
            is_mandatory_rule,
            languages,
            lead_in,
            body,
            tables,
            guardrails,
            gold_examples,
            code_blocks,
        });
    }
    if out.len() > max_sections {
        return Err(SkillParseError::SectionLimitExceeded {
            limit: max_sections,
            found: out.len(),
        });
    }
    Ok(out)
}

fn parse_atx_heading(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let after = &trimmed[hashes..];
    if !after.starts_with(' ') && !after.starts_with('\t') {
        return None;
    }
    let title = after.trim().trim_end_matches('#').trim();
    if title.is_empty() {
        None
    } else {
        Some((hashes as u8, title))
    }
}

fn infer_section_role(
    heading_path: &[String],
    body: &str,
    default_role: SharedContentRole,
) -> (SharedContentRole, bool) {
    let joined = heading_path.join(" ").to_ascii_lowercase();
    let joined_vi = heading_path.join(" ").to_lowercase();
    if joined_vi.contains("sai–đúng")
        || joined_vi.contains("sai/đúng")
        || joined_vi.contains("phê bình")
        || joined.contains("critique")
        || joined.contains("guardrail")
        || (body.contains("Sai:") && body.contains("Đúng:"))
    {
        return (SharedContentRole::Critique, false);
    }
    if joined_vi.contains("ví dụ")
        || joined_vi.contains("mẫu vàng")
        || joined.contains("example")
        || joined.contains("gold")
    {
        return (SharedContentRole::Example, false);
    }
    if joined_vi.contains("hướng dẫn bắt buộc")
        || joined_vi.contains("[bắt buộc]")
        || joined.contains("mandatory")
    {
        return (SharedContentRole::Guideline, true);
    }
    if joined_vi.contains("kanji")
        || joined_vi.contains("hán–việt")
        || joined_vi.contains("hán việt")
        || joined_vi.contains("tra cứu")
        || joined.contains("lookup")
    {
        return (SharedContentRole::Lookup, false);
    }
    if joined_vi.contains("tham khảo") || joined.contains("reference") {
        return (SharedContentRole::Reference, false);
    }
    if joined_vi.contains("định dạng") || joined.contains("format") {
        return (SharedContentRole::Formatting, false);
    }
    if joined_vi.contains("văn phong") || joined.contains("style") {
        return (SharedContentRole::Style, false);
    }
    (default_role, default_role == SharedContentRole::Guideline)
}

fn extract_lead_in(lines: &[&str]) -> Option<String> {
    let mut lead = Vec::new();
    for line in lines {
        let t = line.trim();
        if t.is_empty() {
            if !lead.is_empty() {
                break;
            }
            continue;
        }
        if t.starts_with('|') || t.starts_with("```") || t.starts_with("~~~") {
            break;
        }
        lead.push(t);
    }
    (!lead.is_empty()).then(|| lead.join(" "))
}

fn extract_markdown_tables(lines: &[&str]) -> Vec<TableData> {
    let mut tables = Vec::new();
    let mut idx = 0;
    while idx + 1 < lines.len() {
        let header_line = lines[idx].trim();
        let sep_line = lines[idx + 1].trim();
        if header_line.starts_with('|') && sep_line.starts_with('|') && sep_line.contains("---") {
            let headers = split_table_row(header_line);
            idx += 2;
            let mut rows = Vec::new();
            while idx < lines.len() {
                let row_line = lines[idx].trim();
                if !row_line.starts_with('|') {
                    break;
                }
                rows.push(split_table_row(row_line));
                idx += 1;
            }
            if !headers.is_empty() {
                tables.push(TableData { headers, rows });
            }
            continue;
        }
        idx += 1;
    }
    tables
}

fn split_table_row(line: &str) -> Vec<String> {
    let trimmed = line.trim().trim_start_matches('|').trim_end_matches('|');
    trimmed
        .split('|')
        .map(|cell| cell.trim().to_owned())
        .collect()
}

fn extract_guardrails(lines: &[&str]) -> Vec<GuardrailPair> {
    let mut pairs = Vec::new();
    let mut bad: Option<(String, String)> = None;
    let mut good: Option<(String, String)> = None;
    let mut explanation: Option<String> = None;

    for raw in lines {
        let t = raw
            .trim()
            .trim_start_matches('-')
            .trim_start_matches('*')
            .trim();
        if let Some(rest) = t.strip_prefix("Sai:").or_else(|| t.strip_prefix("Bad:")) {
            if let (Some((bl, bt)), Some((gl, gt))) = (bad.take(), good.take()) {
                pairs.push(GuardrailPair {
                    bad_label: bl,
                    bad_text: bt,
                    good_label: gl,
                    good_text: gt,
                    explanation: explanation.take(),
                    language: Some("vi".to_owned()),
                });
            }
            bad = Some(("Sai".to_owned(), rest.trim().to_owned()));
        } else if let Some(rest) = t.strip_prefix("Đúng:").or_else(|| t.strip_prefix("Good:")) {
            good = Some(("Đúng".to_owned(), rest.trim().to_owned()));
        } else if let Some(rest) = t
            .strip_prefix("Giải thích:")
            .or_else(|| t.strip_prefix("Lý do:"))
        {
            explanation = Some(rest.trim().to_owned());
        }
    }
    if let (Some((bl, bt)), Some((gl, gt))) = (bad, good) {
        pairs.push(GuardrailPair {
            bad_label: bl,
            bad_text: bt,
            good_label: gl,
            good_text: gt,
            explanation,
            language: Some("vi".to_owned()),
        });
    }
    pairs
}

fn extract_gold_examples(lines: &[&str]) -> Vec<GoldExampleGroup> {
    let mut examples = Vec::new();
    let mut cur = GoldExampleGroup {
        source_jp: None,
        english: None,
        vietnamese: None,
        explanation: None,
    };
    let flush = |cur: &mut GoldExampleGroup, out: &mut Vec<GoldExampleGroup>| {
        if cur.source_jp.is_some() && (cur.vietnamese.is_some() || cur.english.is_some()) {
            out.push(cur.clone());
        }
        *cur = GoldExampleGroup {
            source_jp: None,
            english: None,
            vietnamese: None,
            explanation: None,
        };
    };

    for raw in lines {
        let t = raw
            .trim()
            .trim_start_matches('-')
            .trim_start_matches('*')
            .trim();
        if t.is_empty() {
            flush(&mut cur, &mut examples);
            continue;
        }
        if let Some(rest) = t
            .strip_prefix("Nguyên tác:")
            .or_else(|| t.strip_prefix("Gốc:"))
            .or_else(|| t.strip_prefix("Source:"))
        {
            if cur.source_jp.is_some() {
                flush(&mut cur, &mut examples);
            }
            cur.source_jp = Some(rest.trim().to_owned());
        } else if let Some(rest) = t
            .strip_prefix("Bản Anh:")
            .or_else(|| t.strip_prefix("Anh:"))
            .or_else(|| t.strip_prefix("English:"))
        {
            cur.english = Some(rest.trim().to_owned());
        } else if let Some(rest) = t
            .strip_prefix("Bản Việt:")
            .or_else(|| t.strip_prefix("Việt:"))
            .or_else(|| t.strip_prefix("Vietnamese:"))
        {
            cur.vietnamese = Some(rest.trim().to_owned());
        } else if let Some(rest) = t
            .strip_prefix("Giải thích:")
            .or_else(|| t.strip_prefix("Ghi chú:"))
        {
            cur.explanation = Some(rest.trim().to_owned());
        }
    }
    flush(&mut cur, &mut examples);
    examples
}

fn extract_code_blocks(lines: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut active: Option<(char, Vec<String>)> = None;
    for raw in lines {
        let trimmed = raw.trim_start();
        if let Some((ch, ref mut buf)) = active {
            if trimmed.starts_with(ch) && trimmed.chars().take_while(|&c| c == ch).count() >= 3 {
                let block = buf.join("\n");
                out.push(block);
                active = None;
            } else {
                buf.push((*raw).to_owned());
            }
        } else if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            let ch = trimmed.chars().next().expect("fence char");
            active = Some((ch, Vec::new()));
        }
    }
    out
}

fn extract_lookup_keys(section: &SharedMarkdownSection) -> Vec<String> {
    let mut keys = Vec::new();
    if !section.heading.is_empty() {
        let h = section.heading.trim().to_owned();
        keys.push(h.to_lowercase());
        keys.push(h);
    }
    for table in &section.tables {
        for row in &table.rows {
            if let Some(first) = row.first().map(|s| s.trim()).filter(|s| !s.is_empty()) {
                keys.push(first.to_lowercase());
                keys.push(first.to_owned());
            }
        }
    }
    keys
}

// =============================================================================
// Series-local v1 six-section Skill format (#p03-skill-empty / #p03-skill-example)
// =============================================================================

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum LocalSkillSectionKind {
    Style,
    CharactersAndAliases,
    TermsAndTitles,
    Places,
    Addressing,
    Exceptions,
}

impl LocalSkillSectionKind {
    pub const ALL: [Self; 6] = [
        Self::Style,
        Self::CharactersAndAliases,
        Self::TermsAndTitles,
        Self::Places,
        Self::Addressing,
        Self::Exceptions,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Style => "style",
            Self::CharactersAndAliases => "characters",
            Self::TermsAndTitles => "terms",
            Self::Places => "places",
            Self::Addressing => "addressing",
            Self::Exceptions => "exceptions",
        }
    }

    pub const fn heading_vi(self) -> &'static str {
        match self {
            Self::Style => "Văn phong",
            Self::CharactersAndAliases => "Nhân vật và bí danh",
            Self::TermsAndTitles => "Thuật ngữ và danh hiệu",
            Self::Places => "Địa danh",
            Self::Addressing => "Xưng hô",
            Self::Exceptions => "Ngoại lệ",
        }
    }

    pub const fn empty_hint_vi(self) -> &'static str {
        match self {
            Self::Style => "<!-- Bạn muốn lời kể và lời thoại đọc như thế nào? -->",
            Self::CharactersAndAliases => {
                "<!-- Tên nào cần giữ nguyên? Nhân vật còn được gọi bằng tên nào? -->"
            }
            Self::TermsAndTitles => "<!-- Từ gốc, cách dịch mong muốn và nghĩa trong truyện. -->",
            Self::Places => "<!-- Tên nơi chốn và cách viết bạn muốn dùng. -->",
            Self::Addressing => "<!-- Ai nói với ai, xưng gì, gọi gì và bắt đầu từ cảnh nào? -->",
            Self::Exceptions => "<!-- Cảnh nào cần dùng cách khác với quy ước chung? -->",
        }
    }

    pub fn from_heading(heading: &str) -> Option<Self> {
        let lower = heading.trim().to_lowercase();
        if lower == "văn phong" || lower == "style" {
            Some(Self::Style)
        } else if lower == "nhân vật và bí danh" || lower == "nhân vật" || lower == "characters"
        {
            Some(Self::CharactersAndAliases)
        } else if lower == "thuật ngữ và danh hiệu" || lower == "thuật ngữ" || lower == "terms"
        {
            Some(Self::TermsAndTitles)
        } else if lower == "địa danh" || lower == "places" {
            Some(Self::Places)
        } else if lower == "xưng hô" || lower == "addressing" {
            Some(Self::Addressing)
        } else if lower == "ngoại lệ" || lower == "exceptions" {
            Some(Self::Exceptions)
        } else {
            None
        }
    }
}

pub fn empty_local_skill_template(series_title: &str) -> String {
    let title = if series_title.trim().is_empty() {
        "Quy ước của bộ truyện"
    } else {
        series_title.trim()
    };
    let mut out = format!("<!-- skill-format: {SKILL_FORMAT_VERSION} -->\n# {title}\n");
    for section in LocalSkillSectionKind::ALL {
        out.push('\n');
        out.push_str("## ");
        out.push_str(section.heading_vi());
        out.push('\n');
        out.push_str(section.empty_hint_vi());
        out.push('\n');
    }
    out
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum LocalSkillScope {
    WholeSeries,
    Explicit(String),
}

impl LocalSkillScope {
    pub fn display_label(&self) -> &str {
        match self {
            Self::WholeSeries => "Toàn bộ bộ truyện",
            Self::Explicit(s) => s.as_str(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LocalSkillPayload {
    Style {
        rule: String,
    },
    Character {
        source_name: String,
        translated_name: String,
        aliases: Vec<String>,
        reading: Option<String>,
    },
    Term {
        source_term: String,
        translation: String,
        meaning: String,
        reading: Option<String>,
    },
    Place {
        source_name: String,
        translated_name: String,
    },
    Addressing {
        speaker: String,
        listener: String,
        self_term: String,
        call_term: String,
        effective_from: String,
        reader_reveal: Option<String>,
    },
    Exception {
        related_rule_id: Option<String>,
        rule_detail: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalSkillEntry {
    pub id: ScopeIdentifier,
    pub version: u64,
    pub section: LocalSkillSectionKind,
    pub title: String,
    pub scope: LocalSkillScope,
    pub payload: LocalSkillPayload,
    pub notes: Option<String>,
    pub source_line: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClarificationItem {
    pub section: LocalSkillSectionKind,
    pub title: String,
    pub source_line: usize,
    pub reason: String,
    pub raw_text: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NoteItem {
    pub section: Option<LocalSkillSectionKind>,
    pub title: String,
    pub source_line: usize,
    pub text: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalSkillPreview {
    pub format_version: u32,
    pub series_title: String,
    pub source_sha256: [u8; 32],
    pub readable: Vec<LocalSkillEntry>,
    pub needs_clarification: Vec<ClarificationItem>,
    pub notes_only: Vec<NoteItem>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfirmedLocalSkillDocument {
    pub format_version: u32,
    pub series_title: String,
    pub entries: Vec<LocalSkillEntry>,
}

pub fn render_local_skill_markdown(doc: &ConfirmedLocalSkillDocument) -> String {
    let title = if doc.series_title.trim().is_empty() {
        "Quy ước của bộ truyện"
    } else {
        doc.series_title.trim()
    };
    let mut out = format!("<!-- skill-format: {} -->\n# {title}\n", doc.format_version);
    for section in LocalSkillSectionKind::ALL {
        out.push('\n');
        out.push_str("## ");
        out.push_str(section.heading_vi());
        out.push('\n');
        let sec_entries: Vec<&LocalSkillEntry> = doc
            .entries
            .iter()
            .filter(|e| e.section == section)
            .collect();
        if sec_entries.is_empty() {
            out.push_str(section.empty_hint_vi());
            out.push('\n');
            continue;
        }
        for entry in sec_entries {
            out.push('\n');
            out.push_str("### ");
            out.push_str(&entry.title);
            out.push('\n');
            out.push_str("- ID: ");
            out.push_str(entry.id.as_str());
            out.push('\n');
            match &entry.payload {
                LocalSkillPayload::Style { rule } => {
                    out.push_str("- Quy ước: ");
                    out.push_str(rule);
                    out.push('\n');
                }
                LocalSkillPayload::Character {
                    source_name,
                    translated_name,
                    aliases,
                    reading,
                } => {
                    out.push_str("- Tên gốc: ");
                    out.push_str(source_name);
                    out.push('\n');
                    out.push_str("- Tên dịch: ");
                    out.push_str(translated_name);
                    out.push('\n');
                    if !aliases.is_empty() {
                        out.push_str("- Bí danh: ");
                        out.push_str(&aliases.join(", "));
                        out.push('\n');
                    }
                    if let Some(r) = reading {
                        out.push_str("- Cách đọc: ");
                        out.push_str(r);
                        out.push('\n');
                    }
                }
                LocalSkillPayload::Term {
                    source_term,
                    translation,
                    meaning,
                    reading,
                } => {
                    out.push_str("- Nguyên ngữ: ");
                    out.push_str(source_term);
                    out.push('\n');
                    out.push_str("- Cách dịch: ");
                    out.push_str(translation);
                    out.push('\n');
                    out.push_str("- Nghĩa/định danh: ");
                    out.push_str(meaning);
                    out.push('\n');
                    if let Some(r) = reading {
                        out.push_str("- Cách đọc: ");
                        out.push_str(r);
                        out.push('\n');
                    }
                }
                LocalSkillPayload::Place {
                    source_name,
                    translated_name,
                } => {
                    out.push_str("- Tên gốc: ");
                    out.push_str(source_name);
                    out.push('\n');
                    out.push_str("- Tên dịch: ");
                    out.push_str(translated_name);
                    out.push('\n');
                }
                LocalSkillPayload::Addressing {
                    speaker,
                    listener,
                    self_term,
                    call_term,
                    effective_from,
                    reader_reveal,
                } => {
                    out.push_str("- Người nói: ");
                    out.push_str(speaker);
                    out.push('\n');
                    out.push_str("- Người nghe: ");
                    out.push_str(listener);
                    out.push('\n');
                    out.push_str("- Tự xưng: ");
                    out.push_str(self_term);
                    out.push('\n');
                    out.push_str("- Cách gọi: ");
                    out.push_str(call_term);
                    out.push('\n');
                    out.push_str("- Hiệu lực từ: ");
                    out.push_str(effective_from);
                    out.push('\n');
                    if let Some(rev) = reader_reveal {
                        out.push_str("- Độc giả biết từ: ");
                        out.push_str(rev);
                        out.push('\n');
                    }
                }
                LocalSkillPayload::Exception {
                    related_rule_id,
                    rule_detail,
                } => {
                    if let Some(rel) = related_rule_id {
                        out.push_str("- Quy tắc liên quan: ");
                        out.push_str(rel);
                        out.push('\n');
                    }
                    out.push_str("- Cách gọi: ");
                    out.push_str(rule_detail);
                    out.push('\n');
                }
            }
            out.push_str("- Phạm vi: ");
            out.push_str(entry.scope.display_label());
            out.push('\n');
            if let Some(notes) = &entry.notes {
                out.push_str("- Ghi chú: ");
                out.push_str(notes);
                out.push('\n');
            }
        }
    }
    out
}

/// Parses either a managed v1 Skill template or a user-authored free-form Markdown file
/// into three explicit preview buckets: Readable, NeedsClarification, and NotesOnly.
pub fn parse_and_preview_local_skill(
    raw_bytes: &[u8],
) -> Result<LocalSkillPreview, SkillParseError> {
    if raw_bytes.len() > MAX_LOCAL_SKILL_BYTES {
        return Err(SkillParseError::SizeLimitExceeded {
            limit: MAX_LOCAL_SKILL_BYTES,
            found: raw_bytes.len(),
        });
    }
    let source_sha256 = sha256_bytes(raw_bytes);
    let text = std::str::from_utf8(raw_bytes).map_err(|_| SkillParseError::InvalidUtf8)?;
    let without_bom = text.strip_prefix('\u{feff}').unwrap_or(text);
    let normalized = without_bom.replace("\r\n", "\n");

    let mut format_version = SKILL_FORMAT_VERSION;
    let mut series_title = String::from("Quy ước của bộ truyện");
    let mut cur_section: Option<LocalSkillSectionKind> = None;
    let mut cur_entry_title: Option<String> = None;
    let mut cur_entry_line: usize = 1;
    let mut cur_entry_lines: Vec<String> = Vec::new();
    let mut section_prose_lines: Vec<(usize, String)> = Vec::new();

    let (reserved_explicit_ids, duplicate_explicit_ids) = scan_explicit_local_ids(&normalized);
    let mut readable = Vec::new();
    let mut needs_clarification = Vec::new();
    let mut notes_only = Vec::new();
    let mut used_ids = reserved_explicit_ids;
    let mut counters: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut active_fence: Option<char> = None;

    let flush_entry = |sec: LocalSkillSectionKind,
                       entry_title: &mut Option<String>,
                       entry_line: usize,
                       entry_lines: &mut Vec<String>,
                       readable: &mut Vec<LocalSkillEntry>,
                       needs_clarification: &mut Vec<ClarificationItem>,
                       notes_only: &mut Vec<NoteItem>,
                       used_ids: &mut BTreeSet<String>,
                       duplicate_ids: &BTreeSet<String>,
                       counters: &mut BTreeMap<&'static str, usize>| {
        let Some(title) = entry_title.take() else {
            return;
        };
        let lines = std::mem::take(entry_lines);
        classify_entry_block(
            sec,
            title,
            entry_line,
            &lines,
            readable,
            needs_clarification,
            notes_only,
            used_ids,
            duplicate_ids,
            counters,
        );
    };

    let flush_prose = |sec_opt: Option<LocalSkillSectionKind>,
                       prose_lines: &mut Vec<(usize, String)>,
                       readable: &mut Vec<LocalSkillEntry>,
                       needs_clarification: &mut Vec<ClarificationItem>,
                       notes_only: &mut Vec<NoteItem>,
                       used_ids: &mut BTreeSet<String>,
                       counters: &mut BTreeMap<&'static str, usize>| {
        let collected = std::mem::take(prose_lines);
        if collected.is_empty() {
            return;
        }
        let Some(sec) = sec_opt else {
            let line_no = collected[0].0;
            let body = collected
                .into_iter()
                .map(|(_, l)| l)
                .collect::<Vec<_>>()
                .join("\n");
            if !body.trim().is_empty() {
                notes_only.push(NoteItem {
                    section: None,
                    title: "Ghi chú đầu tài liệu".to_owned(),
                    source_line: line_no,
                    text: body,
                });
            }
            return;
        };
        classify_freeform_section_lines(
            sec,
            &collected,
            readable,
            needs_clarification,
            notes_only,
            used_ids,
            counters,
        );
    };

    for (idx, raw_line) in normalized.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim();
        let trimmed_start = raw_line.trim_start();
        if let Some(fence_ch) = active_fence {
            if trimmed_start.starts_with(fence_ch)
                && trimmed_start.chars().take_while(|&c| c == fence_ch).count() >= 3
            {
                active_fence = None;
            }
            if cur_entry_title.is_some() {
                cur_entry_lines.push(raw_line.to_owned());
            } else if !trimmed.is_empty() {
                section_prose_lines.push((line_no, raw_line.to_owned()));
            }
            continue;
        }
        if trimmed_start.starts_with("```") || trimmed_start.starts_with("~~~") {
            let fence_ch = trimmed_start.chars().next().expect("fence char");
            active_fence = Some(fence_ch);
            if cur_entry_title.is_some() {
                cur_entry_lines.push(raw_line.to_owned());
            } else {
                section_prose_lines.push((line_no, raw_line.to_owned()));
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("<!-- skill-format:") {
            let ver_str = rest.trim_end_matches("-->").trim();
            let parsed_ver = ver_str.parse::<u32>().unwrap_or(0);
            if parsed_ver != SKILL_FORMAT_VERSION {
                return Err(SkillParseError::UnsupportedSkillFormat {
                    found: parsed_ver,
                    supported: SKILL_FORMAT_VERSION,
                });
            }
            format_version = parsed_ver;
            continue;
        }
        if trimmed.starts_with("<!--") && trimmed.ends_with("-->") {
            let comment_body = trimmed
                .trim_start_matches("<!--")
                .trim_end_matches("-->")
                .trim();
            if comment_body.to_lowercase().contains("approved")
                || comment_body.to_lowercase().contains("đã duyệt")
            {
                needs_clarification.push(ClarificationItem {
                    section: cur_section.unwrap_or(LocalSkillSectionKind::Style),
                    title: "Chú thích tự nhận đã duyệt".to_owned(),
                    source_line: line_no,
                    reason: "Nội dung trong Markdown không thể tự thay thế xác nhận duyệt"
                        .to_owned(),
                    raw_text: trimmed.to_owned(),
                });
            } else if !comment_body.is_empty() {
                notes_only.push(NoteItem {
                    section: cur_section,
                    title: "Chú thích hướng dẫn".to_owned(),
                    source_line: line_no,
                    text: comment_body.to_owned(),
                });
            }
            continue;
        }
        if let Some((lvl, heading_text)) = parse_atx_heading(trimmed) {
            if lvl == 1 && cur_section.is_none() {
                series_title = heading_text.to_owned();
                continue;
            }
            if lvl == 2
                && let Some(sec_kind) = LocalSkillSectionKind::from_heading(heading_text)
            {
                if let Some(prev_sec) = cur_section {
                    flush_entry(
                        prev_sec,
                        &mut cur_entry_title,
                        cur_entry_line,
                        &mut cur_entry_lines,
                        &mut readable,
                        &mut needs_clarification,
                        &mut notes_only,
                        &mut used_ids,
                        &duplicate_explicit_ids,
                        &mut counters,
                    );
                }
                flush_prose(
                    cur_section,
                    &mut section_prose_lines,
                    &mut readable,
                    &mut needs_clarification,
                    &mut notes_only,
                    &mut used_ids,
                    &mut counters,
                );
                cur_section = Some(sec_kind);
                continue;
            }
            if lvl == 3
                && let Some(sec) = cur_section
            {
                flush_entry(
                    sec,
                    &mut cur_entry_title,
                    cur_entry_line,
                    &mut cur_entry_lines,
                    &mut readable,
                    &mut needs_clarification,
                    &mut notes_only,
                    &mut used_ids,
                    &duplicate_explicit_ids,
                    &mut counters,
                );
                flush_prose(
                    Some(sec),
                    &mut section_prose_lines,
                    &mut readable,
                    &mut needs_clarification,
                    &mut notes_only,
                    &mut used_ids,
                    &mut counters,
                );
                cur_entry_title = Some(heading_text.to_owned());
                cur_entry_line = line_no;
                continue;
            }
        }

        if cur_entry_title.is_some() {
            cur_entry_lines.push(raw_line.to_owned());
        } else if !trimmed.is_empty() {
            section_prose_lines.push((line_no, raw_line.to_owned()));
        }
    }

    if let Some(sec) = cur_section {
        flush_entry(
            sec,
            &mut cur_entry_title,
            cur_entry_line,
            &mut cur_entry_lines,
            &mut readable,
            &mut needs_clarification,
            &mut notes_only,
            &mut used_ids,
            &duplicate_explicit_ids,
            &mut counters,
        );
    }
    flush_prose(
        cur_section,
        &mut section_prose_lines,
        &mut readable,
        &mut needs_clarification,
        &mut notes_only,
        &mut used_ids,
        &mut counters,
    );

    Ok(LocalSkillPreview {
        format_version,
        series_title,
        source_sha256,
        readable,
        needs_clarification,
        notes_only,
    })
}

fn next_id_for_section(
    sec: LocalSkillSectionKind,
    used: &mut BTreeSet<String>,
    counters: &mut BTreeMap<&'static str, usize>,
) -> ScopeIdentifier {
    let prefix = match sec {
        LocalSkillSectionKind::Style => "style",
        LocalSkillSectionKind::CharactersAndAliases => "char",
        LocalSkillSectionKind::TermsAndTitles => "term",
        LocalSkillSectionKind::Places => "place",
        LocalSkillSectionKind::Addressing => "addr",
        LocalSkillSectionKind::Exceptions => "exception",
    };
    let count = counters.entry(prefix).or_insert(0);
    loop {
        *count += 1;
        let candidate = format!("{prefix}-{:02}", *count);
        if used.insert(candidate.clone()) {
            return ScopeIdentifier::parse(candidate).expect("valid auto id");
        }
    }
}

fn scan_explicit_local_ids(normalized: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut reserved = BTreeSet::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut active_fence: Option<char> = None;
    let mut in_section = false;
    let mut in_entry = false;

    for raw_line in normalized.lines() {
        let trimmed_start = raw_line.trim_start();
        if let Some(fence_ch) = active_fence {
            if trimmed_start.starts_with(fence_ch)
                && trimmed_start.chars().take_while(|&c| c == fence_ch).count() >= 3
            {
                active_fence = None;
            }
            continue;
        }
        if trimmed_start.starts_with("```") || trimmed_start.starts_with("~~~") {
            active_fence = trimmed_start.chars().next();
            continue;
        }
        let trimmed = raw_line.trim();
        if let Some((lvl, heading_text)) = parse_atx_heading(trimmed) {
            if lvl == 2 && LocalSkillSectionKind::from_heading(heading_text).is_some() {
                in_section = true;
                in_entry = false;
            } else if lvl == 3 && in_section {
                in_entry = true;
            }
            continue;
        }
        if in_entry {
            let bullet = trimmed
                .strip_prefix("- ")
                .or_else(|| trimmed.strip_prefix("* "))
                .unwrap_or(trimmed);
            if let Some((k, v)) = bullet.split_once(':')
                && k.trim().eq_ignore_ascii_case("id")
            {
                let id_val = v.trim().to_owned();
                if !id_val.is_empty() && ScopeIdentifier::parse(id_val.clone()).is_ok() {
                    reserved.insert(id_val.clone());
                    *counts.entry(id_val).or_insert(0) += 1;
                }
            }
        }
    }

    let duplicates = counts
        .into_iter()
        .filter_map(|(id, c)| (c > 1).then_some(id))
        .collect();
    (reserved, duplicates)
}

fn is_ambiguous_placeholder(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_lowercase();
    trimmed.contains('?')
        || lower == "chưa rõ"
        || lower == "không rõ"
        || lower == "mơ hồ"
        || lower == "tbd"
        || lower.contains("chưa xác định")
}

#[allow(clippy::too_many_arguments)]
fn classify_entry_block(
    sec: LocalSkillSectionKind,
    title: String,
    source_line: usize,
    lines: &[String],
    readable: &mut Vec<LocalSkillEntry>,
    needs_clarification: &mut Vec<ClarificationItem>,
    notes_only: &mut Vec<NoteItem>,
    used_ids: &mut BTreeSet<String>,
    duplicate_ids: &BTreeSet<String>,
    counters: &mut BTreeMap<&'static str, usize>,
) {
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    let mut free_lines = Vec::new();
    for line in lines {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let bullet = t
            .strip_prefix("- ")
            .or_else(|| t.strip_prefix("* "))
            .unwrap_or(t);
        if let Some((k, v)) = bullet.split_once(':') {
            let key_lower = k.trim().to_lowercase();
            fields.insert(key_lower, v.trim().to_owned());
        } else {
            free_lines.push(t.to_owned());
        }
    }

    if let Some(status) = fields.get("trạng thái").or_else(|| fields.get("status"))
        && (status.to_lowercase().contains("đã duyệt") || status.eq_ignore_ascii_case("approved"))
    {
        needs_clarification.push(ClarificationItem {
            section: sec,
            title,
            source_line,
            reason: "Nội dung tự ghi `đã duyệt` không có hiệu lực nếu chưa xác nhận chính thức"
                .to_owned(),
            raw_text: lines.join("\n"),
        });
        return;
    }

    let id = match fields.get("id") {
        Some(raw_id) if !raw_id.trim().is_empty() => {
            let trimmed_id = raw_id.trim().to_owned();
            let Ok(parsed) = ScopeIdentifier::parse(trimmed_id.clone()) else {
                needs_clarification.push(ClarificationItem {
                    section: sec,
                    title,
                    source_line,
                    reason: format!("Mã ID `{trimmed_id}` không đúng định dạng ASCII"),
                    raw_text: lines.join("\n"),
                });
                return;
            };
            if duplicate_ids.contains(&trimmed_id) {
                needs_clarification.push(ClarificationItem {
                    section: sec,
                    title,
                    source_line,
                    reason: format!("Mã ID `{trimmed_id}` bị trùng lặp trong cùng tài liệu"),
                    raw_text: lines.join("\n"),
                });
                return;
            }
            used_ids.insert(trimmed_id);
            parsed
        }
        _ => next_id_for_section(sec, used_ids, counters),
    };

    let scope = match parse_scope_field(fields.get("phạm vi").map(String::as_str)) {
        Ok(scope) => scope,
        Err(reason) => {
            needs_clarification.push(ClarificationItem {
                section: sec,
                title,
                source_line,
                reason,
                raw_text: lines.join("\n"),
            });
            return;
        }
    };
    let notes = fields.get("ghi chú").filter(|s| !s.is_empty()).cloned();

    let payload = match sec {
        LocalSkillSectionKind::Style => {
            let rule = fields
                .get("quy ước")
                .cloned()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| free_lines.join(" "));
            if rule.trim().is_empty() {
                notes_only.push(NoteItem {
                    section: Some(sec),
                    title,
                    source_line,
                    text: lines.join("\n"),
                });
                return;
            }
            LocalSkillPayload::Style { rule }
        }
        LocalSkillSectionKind::CharactersAndAliases => {
            let src = fields.get("tên gốc").cloned().unwrap_or_default();
            let tr = fields
                .get("tên dịch")
                .cloned()
                .unwrap_or_else(|| title.clone());
            if is_ambiguous_placeholder(&src) || is_ambiguous_placeholder(&tr) {
                needs_clarification.push(ClarificationItem {
                    section: sec,
                    title,
                    source_line,
                    reason: "Mục Nhân vật thiếu hoặc còn mơ hồ ở `Tên gốc` hoặc `Tên dịch`"
                        .to_owned(),
                    raw_text: lines.join("\n"),
                });
                return;
            }
            let aliases = fields
                .get("bí danh")
                .map(|v| {
                    v.split(',')
                        .map(|p| p.trim().to_owned())
                        .filter(|p| !p.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            LocalSkillPayload::Character {
                source_name: src,
                translated_name: tr,
                aliases,
                reading: fields.get("cách đọc").filter(|s| !s.is_empty()).cloned(),
            }
        }
        LocalSkillSectionKind::TermsAndTitles => {
            let src = fields.get("nguyên ngữ").cloned().unwrap_or_default();
            let tr = fields.get("cách dịch").cloned().unwrap_or_default();
            let meaning = fields.get("nghĩa/định danh").cloned().unwrap_or_default();
            if is_ambiguous_placeholder(&src)
                || is_ambiguous_placeholder(&tr)
                || is_ambiguous_placeholder(&meaning)
            {
                needs_clarification.push(ClarificationItem {
                    section: sec,
                    title,
                    source_line,
                    reason: "Thuật ngữ thiếu hoặc còn mơ hồ ở `Nguyên ngữ`, `Cách dịch` hoặc `Nghĩa/định danh`"
                        .to_owned(),
                    raw_text: lines.join("\n"),
                });
                return;
            }
            LocalSkillPayload::Term {
                source_term: src,
                translation: tr,
                meaning,
                reading: fields.get("cách đọc").filter(|s| !s.is_empty()).cloned(),
            }
        }
        LocalSkillSectionKind::Places => {
            let src = fields.get("tên gốc").cloned().unwrap_or_default();
            let tr = fields.get("tên dịch").cloned().unwrap_or_default();
            if is_ambiguous_placeholder(&src) || is_ambiguous_placeholder(&tr) {
                needs_clarification.push(ClarificationItem {
                    section: sec,
                    title,
                    source_line,
                    reason: "Địa danh thiếu hoặc còn mơ hồ ở `Tên gốc` hoặc `Tên dịch`".to_owned(),
                    raw_text: lines.join("\n"),
                });
                return;
            }
            LocalSkillPayload::Place {
                source_name: src,
                translated_name: tr,
            }
        }
        LocalSkillSectionKind::Addressing => {
            let speaker = fields.get("người nói").cloned().unwrap_or_default();
            let listener = fields.get("người nghe").cloned().unwrap_or_default();
            let self_term = fields.get("tự xưng").cloned().unwrap_or_default();
            let call_term = fields.get("cách gọi").cloned().unwrap_or_default();
            let effective_from = fields.get("hiệu lực từ").cloned().unwrap_or_default();
            if is_ambiguous_placeholder(&speaker)
                || is_ambiguous_placeholder(&listener)
                || is_ambiguous_placeholder(&self_term)
                || is_ambiguous_placeholder(&call_term)
                || is_ambiguous_placeholder(&effective_from)
            {
                needs_clarification.push(ClarificationItem {
                    section: sec,
                    title,
                    source_line,
                    reason: "Quy tắc xưng hô thiếu hoặc còn mơ hồ ở `Người nói`, `Người nghe`, `Tự xưng`, `Cách gọi` hoặc `Hiệu lực từ`"
                        .to_owned(),
                    raw_text: lines.join("\n"),
                });
                return;
            }
            LocalSkillPayload::Addressing {
                speaker,
                listener,
                self_term,
                call_term,
                effective_from,
                reader_reveal: fields
                    .get("độc giả biết từ")
                    .filter(|s| !s.is_empty())
                    .cloned(),
            }
        }
        LocalSkillSectionKind::Exceptions => {
            let rule_detail = fields
                .get("cách gọi")
                .or_else(|| fields.get("quy ước"))
                .cloned()
                .unwrap_or_default();
            if is_ambiguous_placeholder(&rule_detail) {
                needs_clarification.push(ClarificationItem {
                    section: sec,
                    title,
                    source_line,
                    reason: "Mục Ngoại lệ thiếu hoặc còn mơ hồ ở `Cách gọi` hoặc `Quy ước`"
                        .to_owned(),
                    raw_text: lines.join("\n"),
                });
                return;
            }
            LocalSkillPayload::Exception {
                related_rule_id: fields
                    .get("quy tắc liên quan")
                    .filter(|s| !s.is_empty())
                    .cloned(),
                rule_detail,
            }
        }
    };

    readable.push(LocalSkillEntry {
        id,
        version: 1,
        section: sec,
        title,
        scope,
        payload,
        notes,
        source_line,
    });
}

fn parse_scope_field(raw: Option<&str>) -> Result<LocalSkillScope, String> {
    let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(LocalSkillScope::WholeSeries);
    };
    let lower = val.to_lowercase();
    if lower == "toàn bộ bộ truyện" {
        return Ok(LocalSkillScope::WholeSeries);
    }
    if val.contains('?')
        || lower.contains("chưa rõ")
        || lower.contains("không rõ")
        || lower.contains("mơ hồ")
        || lower.contains("tbd")
    {
        return Err(format!("Phạm vi `{val}` chưa xác định rõ"));
    }
    Ok(LocalSkillScope::Explicit(val.to_owned()))
}

fn classify_freeform_section_lines(
    sec: LocalSkillSectionKind,
    lines: &[(usize, String)],
    readable: &mut Vec<LocalSkillEntry>,
    needs_clarification: &mut Vec<ClarificationItem>,
    notes_only: &mut Vec<NoteItem>,
    used_ids: &mut BTreeSet<String>,
    counters: &mut BTreeMap<&'static str, usize>,
) {
    for (line_no, raw) in lines {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("Ghi chú:") || trimmed.starts_with(">") {
            let note = trimmed
                .strip_prefix("Ghi chú:")
                .or_else(|| trimmed.strip_prefix('>'))
                .unwrap_or(trimmed)
                .trim();
            notes_only.push(NoteItem {
                section: Some(sec),
                title: sec.heading_vi().to_owned(),
                source_line: *line_no,
                text: note.to_owned(),
            });
            continue;
        }
        if sec == LocalSkillSectionKind::Style {
            let clean = trimmed
                .strip_prefix("- ")
                .or_else(|| trimmed.strip_prefix("* "))
                .unwrap_or(trimmed)
                .trim();
            let id = next_id_for_section(sec, used_ids, counters);
            readable.push(LocalSkillEntry {
                id,
                version: 1,
                section: sec,
                title: "Quy ước văn phong".to_owned(),
                scope: LocalSkillScope::WholeSeries,
                payload: LocalSkillPayload::Style {
                    rule: clean.to_owned(),
                },
                notes: None,
                source_line: *line_no,
            });
            continue;
        }
        // Simple `- term = translation | meaning` or `- source -> translated` or `Chưa rõ`
        if trimmed.starts_with('|') {
            if trimmed.contains("---") {
                continue;
            }
            let cells = split_table_row(trimmed);
            if cells.len() >= 2 && cells[0].eq_ignore_ascii_case("Nguyên ngữ") {
                continue;
            }
            if sec == LocalSkillSectionKind::TermsAndTitles && cells.len() >= 3 {
                if cells
                    .iter()
                    .take(3)
                    .any(|c| c.trim().is_empty() || c.contains('?'))
                {
                    needs_clarification.push(ClarificationItem {
                        section: sec,
                        title: cells.first().cloned().unwrap_or_default(),
                        source_line: *line_no,
                        reason: "Bảng thuật ngữ thiếu cột hoặc còn dấu chưa rõ".to_owned(),
                        raw_text: trimmed.to_owned(),
                    });
                } else {
                    let id = next_id_for_section(sec, used_ids, counters);
                    readable.push(LocalSkillEntry {
                        id,
                        version: 1,
                        section: sec,
                        title: cells[1].clone(),
                        scope: LocalSkillScope::WholeSeries,
                        payload: LocalSkillPayload::Term {
                            source_term: cells[0].clone(),
                            translation: cells[1].clone(),
                            meaning: cells[2].clone(),
                            reading: None,
                        },
                        notes: None,
                        source_line: *line_no,
                    });
                }
                continue;
            }
        }

        if trimmed.contains("->") || trimmed.contains('=') {
            let bullet = trimmed
                .strip_prefix("- ")
                .or_else(|| trimmed.strip_prefix("* "))
                .unwrap_or(trimmed);
            let sep = if bullet.contains("->") { "->" } else { "=" };
            if let Some((left, right)) = bullet.split_once(sep) {
                let left = left.trim();
                let right = right.trim();
                if left.is_empty() || right.is_empty() || right.contains('?') {
                    needs_clarification.push(ClarificationItem {
                        section: sec,
                        title: left.to_owned(),
                        source_line: *line_no,
                        reason: "Mục nhập tự do còn mơ hồ hoặc thiếu vế đích".to_owned(),
                        raw_text: trimmed.to_owned(),
                    });
                } else if sec == LocalSkillSectionKind::Places {
                    let id = next_id_for_section(sec, used_ids, counters);
                    readable.push(LocalSkillEntry {
                        id,
                        version: 1,
                        section: sec,
                        title: right.to_owned(),
                        scope: LocalSkillScope::WholeSeries,
                        payload: LocalSkillPayload::Place {
                            source_name: left.to_owned(),
                            translated_name: right.to_owned(),
                        },
                        notes: None,
                        source_line: *line_no,
                    });
                } else {
                    needs_clarification.push(ClarificationItem {
                        section: sec,
                        title: left.to_owned(),
                        source_line: *line_no,
                        reason: "Thiếu nghĩa/định danh hoặc phạm vi bắt buộc cho mục nhập nhanh"
                            .to_owned(),
                        raw_text: trimmed.to_owned(),
                    });
                }
                continue;
            }
        }

        notes_only.push(NoteItem {
            section: Some(sec),
            title: sec.heading_vi().to_owned(),
            source_line: *line_no,
            text: trimmed.to_owned(),
        });
    }
}
