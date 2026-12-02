use super::*;
use crate::import_codec::{
    ResourceRole, ScopeContentKind, ScopeDecisionMatch, ScopeLocation, ScopeRecord, StoredMainFlow,
    StoredMappingStatus, StoredNavigationTarget, StoredProtectedUnit, StoredUnitRun,
};

pub(super) fn build(
    workspace: &BookWorkspace,
    volume: &VolumeId,
    record: Option<VolumeRecord>,
    issues: Vec<ReviewIssue>,
    malformed_cover_marker_count: usize,
) -> Result<CachedBook, BookError> {
    let mut book = CachedBook {
        workspace: workspace.clone(),
        volume: volume.clone(),
        record,
        malformed_cover_marker_count,
        outline: Arc::new(BookOutline {
            context: None,
            entries: Vec::new(),
            images: Vec::new(),
            occurrences: Vec::new(),
            main_chapters: 0,
            provisional_chapters: 0,
            issue_records: issues.len(),
            issue_counts: super::issues::counts(&issues),
        }),
        blocks: HashMap::new(),
        spans: Vec::new(),
        occurrences: HashMap::new(),
        owners: HashMap::new(),
        issues,
    };
    let Some(record) = book.record.as_ref() else {
        return Ok(book);
    };
    let context = BookReadContext {
        workspace: workspace.clone(),
        volume: volume.clone(),
        version: BookVersion {
            epub_sha256: record.source.epub_sha256.0,
            parser_version: record.source.parser_version.clone(),
            mapping_version: record.source.mapping_version.0,
        },
    };
    for (document_index, document) in record.source_index.documents.iter().enumerate() {
        for (block_index, block) in document.blocks.iter().enumerate() {
            if book
                .blocks
                .insert(block.id.0, (document_index, block_index))
                .is_some()
            {
                return Err(BookError::InvalidSource);
            }
        }
    }
    let mut outline = BookOutline {
        context: Some(context),
        entries: Vec::new(),
        images: Vec::new(),
        occurrences: Vec::new(),
        main_chapters: 0,
        provisional_chapters: 0,
        issue_records: book.issues.len(),
        issue_counts: super::issues::counts(&book.issues),
    };
    let rows = record.mapping.volume.main_flow.len() + record.mapping.volume.auxiliary.len();
    for row in 0..rows {
        let id = BookEntryId(outline.entries.len());
        let ranges = ranges(record, row)?;
        let mut units = 0_u64;
        for range in ranges {
            book.owners
                .entry(range.block_id.0)
                .or_default()
                .push(SourceOwner {
                    start: range.start,
                    end: range.end,
                    entry: id,
                    relative: units,
                });
            units = units
                .checked_add(u64::from(range.end - range.start))
                .ok_or(BookError::ReadLimit)?;
        }
        let first_block = ranges
            .first()
            .and_then(|range| book.blocks.get(&range.block_id.0))
            .map(|&(document, block)| &record.source_index.documents[document].blocks[block]);
        let (title, chapter, kind, role_status, boundary_status, evidence) =
            entry(record, row, ranges.first(), first_block);
        if kind == BookEntryKind::Chapter {
            outline.main_chapters += 1;
            if role_status != BookEvidenceStatus::Confirmed
                || boundary_status != BookEvidenceStatus::Confirmed
            {
                outline.provisional_chapters += 1;
            }
        }
        outline.entries.push(BookEntry {
            id,
            parent: None,
            mapping_row: row,
            chapter,
            title,
            kind,
            role_status,
            boundary_status,
            evidence,
            source: ranges.first().map(location),
            image_uses: BookImageUses::default(),
            unit_count: units,
        });
        book.spans.push(EntrySpan {
            row,
            start: 0,
            end: units,
        });
    }
    for owners in book.owners.values_mut() {
        owners.sort_by_key(|owner| owner.start);
    }
    let mut image_ids = HashMap::<String, BookImageId>::new();
    for resource in record
        .resources
        .iter()
        .filter(|resource| resource.role == ResourceRole::Image)
    {
        let id = BookImageId(outline.images.len());
        image_ids.insert(resource.canonical_path.clone(), id);
        outline.images.push(BookImage {
            id,
            name: filename(&resource.canonical_path),
            canonical_path: resource.canonical_path.clone(),
            object_sha256: Some(resource.object_sha256.0),
            byte_len: Some(resource.byte_len),
            source_relative_path: resource.source_relative_path.clone(),
            uses: Vec::new(),
            unassigned_reason: Some(
                if resource
                    .uses
                    .iter()
                    .any(|usage| usage.source_path.ends_with(".css"))
                {
                    "Ảnh có tham chiếu từ CSS nhưng chưa có vị trí trong chương."
                } else {
                    "Ảnh được giữ trong tài nguyên của tập nhưng chưa có vị trí trong chương."
                }
                .into(),
            ),
        });
    }
    for resource in record
        .inventory
        .resources
        .iter()
        .filter(|resource| resource.media_type.starts_with("image/"))
    {
        let Some(path) = resource.path.as_ref() else {
            continue;
        };
        if image_ids.contains_key(path) {
            continue;
        }
        let id = BookImageId(outline.images.len());
        image_ids.insert(path.clone(), id);
        outline.images.push(BookImage {
            id,
            name: filename(path),
            canonical_path: path.clone(),
            object_sha256: None,
            byte_len: None,
            source_relative_path: None,
            uses: Vec::new(),
            unassigned_reason: Some(
                "Ảnh được khai báo trong sách nhưng tệp nguồn chưa đọc được.".into(),
            ),
        });
    }
    let mut root_images = vec![Vec::new(); rows];
    for document in &record.source_index.documents {
        for block in &document.blocks {
            let mut offset = 0_u32;
            for run in &block.unit_runs {
                match run {
                    StoredUnitRun::Text(run) => {
                        offset += run
                            .validate()
                            .map_err(|_| BookError::InvalidSource)?
                            .unit_count();
                    }
                    StoredUnitRun::Protected(run) => {
                        if let StoredProtectedUnit::Image {
                            resource_path,
                            alt,
                            external,
                            ..
                        } = &run.unit
                        {
                            let id = BookImageUseId(outline.occurrences.len());
                            let source = location(&StoredBlockRange {
                                canonical_path: document.canonical_path.clone(),
                                block_id: block.id,
                                start: offset,
                                end: offset + 1,
                            });
                            let owner = book.owner(&source);
                            let image = resource_path
                                .as_ref()
                                .and_then(|path| image_ids.get(path))
                                .copied();
                            let reason = if *external {
                                Some(
                                    "Ảnh trỏ ra ngoài sách; ứng dụng không tải tài nguyên này."
                                        .into(),
                                )
                            } else if image.is_none() {
                                Some(
                                    "Chưa giải được tham chiếu ảnh về tài nguyên nguồn trong tập."
                                        .into(),
                                )
                            } else if owner.is_none() {
                                Some("Biết vị trí nguồn của ảnh nhưng chưa gắn được vào mục nội dung.".into())
                            } else {
                                None
                            };
                            outline.occurrences.push(BookImageOccurrence {
                                id,
                                image,
                                entry: owner.map(|value| value.0),
                                entry_offset: owner.map(|value| value.1),
                                source,
                                spine_positions: document.spine_positions.clone(),
                                alt: alt.as_deref().map(clean),
                                reason,
                            });
                            book.occurrences.insert((block.id.0, offset), id);
                            if let Some(image) = image {
                                outline.images[image.0].uses.push(id);
                                if owner.is_some() {
                                    outline.images[image.0].unassigned_reason = None;
                                }
                            }
                            if let Some((entry, _)) = owner {
                                root_images[entry.0].push(id);
                            }
                        }
                        offset += 1;
                    }
                }
            }
        }
    }
    for (index, mut ids) in root_images.into_iter().enumerate() {
        ids.sort_by_key(|id| outline.occurrences[id.0].entry_offset);
        outline.entries[index].image_uses = BookImageUses::from(ids);
    }
    append_parts(&mut book, &mut outline)?;
    book.outline = Arc::new(outline);
    Ok(book)
}

fn filename(path: &str) -> String {
    clean(path.rsplit('/').next().unwrap_or(path))
}

type EntryDescription = (
    String,
    Option<u32>,
    BookEntryKind,
    BookEvidenceStatus,
    BookEvidenceStatus,
    String,
);

fn entry(
    record: &VolumeRecord,
    row: usize,
    first: Option<&StoredBlockRange>,
    first_block: Option<&crate::import_codec::StoredSourceBlock>,
) -> EntryDescription {
    match record.mapping.volume.main_flow.get(row) {
        Some(StoredMainFlow::Chapter(chapter)) => {
            let mut title = chapter
                .label
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(clean)
                .unwrap_or_else(|| format!("Chương {}", chapter.chapter_id));
            if chapter.status != StoredMappingStatus::Confirmed
                && chapter
                    .start_evidence
                    .iter()
                    .any(|evidence| evidence.label.as_deref() == Some(title.as_str()))
                && let Some(heading) = first_block.and_then(heading_text)
                && heading.split_whitespace().eq(title.split_whitespace())
            {
                // Navigation parsing folds whitespace. When both sources name
                // the same heading, retain the captured original typography.
                // A user-edited label that differs from the captured label
                // also wins, even if the edit only changes spacing.
                title = heading;
            }
            let boundary = match chapter.status {
                StoredMappingStatus::Confirmed => BookEvidenceStatus::Confirmed,
                StoredMappingStatus::Provisional => BookEvidenceStatus::Provisional,
                StoredMappingStatus::NeedsReview => BookEvidenceStatus::NeedsReview,
            };
            let (kind, status, mut evidence) = role(record, first, &title);
            if let Some(heading) = first_block.and_then(heading_text)
                && !heading.split_whitespace().eq(title.split_whitespace())
            {
                evidence.push_str(&format!(" Nhãn hiện tại ‘{title}’ khác tiêu đề đầu nguồn ‘{heading}’; giữ nguyên hai nhãn để đối chiếu."));
            }
            (
                title,
                Some(chapter.chapter_id),
                kind,
                status,
                boundary,
                evidence,
            )
        }
        Some(StoredMainFlow::OutOfChapter { .. }) => (
            format!("Ngoài chương {}", row + 1),
            None,
            BookEntryKind::StorySection,
            BookEvidenceStatus::Provisional,
            BookEvidenceStatus::Provisional,
            "Nguồn được giữ theo thứ tự đọc; vùng này chưa có ranh giới chương riêng.".into(),
        ),
        Some(StoredMainFlow::Unclassified { .. }) => (
            format!("Vùng chưa rõ {}", row + 1),
            None,
            BookEntryKind::Unclassified,
            BookEvidenceStatus::NeedsReview,
            BookEvidenceStatus::NeedsReview,
            "Cần đối chiếu vị trí bắt đầu và kết thúc với mục lục hoặc nguyên tác.".into(),
        ),
        None => {
            let title = first
                .map(|range| filename(&range.canonical_path))
                .unwrap_or_else(|| "Phần phụ".into());
            (
                title,
                None,
                BookEntryKind::Auxiliary,
                BookEvidenceStatus::SourceHint,
                BookEvidenceStatus::Provisional,
                "Mục nguồn nằm ngoài luồng chương chính.".into(),
            )
        }
    }
}

fn heading_text(block: &crate::import_codec::StoredSourceBlock) -> Option<String> {
    if !matches!(
        block.element_name.as_str(),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
    ) {
        return None;
    }
    let mut text = String::new();
    for run in &block.unit_runs {
        match run {
            StoredUnitRun::Text(run) => {
                for unit in run.validate().ok()?.units() {
                    if text.len().saturating_add(unit.text.len()) > MAX_PAGE_BYTES {
                        return None;
                    }
                    text.push_str(unit.text);
                }
            }
            StoredUnitRun::Protected(run) => {
                if let StoredProtectedUnit::Ruby { base, .. } = &run.unit {
                    if text.len().saturating_add(base.len()) > MAX_PAGE_BYTES {
                        return None;
                    }
                    text.push_str(base);
                }
            }
        }
    }
    Some(clean(&text))
}

fn role(
    record: &VolumeRecord,
    first: Option<&StoredBlockRange>,
    title: &str,
) -> (BookEntryKind, BookEvidenceStatus, String) {
    if let Some(first) = first {
        for item in &record.scope.records {
            let ScopeRecord::Content(content) = item else {
                continue;
            };
            let ScopeLocation::TextRanges { ranges } = &content.input.observation.location else {
                continue;
            };
            if !ranges.iter().any(|range| {
                range.block_id == first.block_id
                    && range.start < first.end
                    && range.end > first.start
            }) {
                continue;
            }
            if let ScopeDecisionMatch::Reused { decision } = &content.decision {
                return (
                    kind(decision.kind),
                    BookEvidenceStatus::Confirmed,
                    "Phân loại đã được xác nhận cho đúng nguồn và mapping đang mở.".into(),
                );
            }
            if let [candidate] = content.input.observation.possible_kinds.as_slice() {
                return (kind(*candidate), BookEvidenceStatus::SourceHint, "Vai trò được gợi ý bởi ngữ nghĩa đã lưu trong EPUB; chưa tự xác nhận phân loại.".into());
            }
        }
    }
    let trimmed = title.trim();
    let inferred = if ["序章", "プロローグ", "はじめに", "Prologue"]
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
    {
        BookEntryKind::Opening
    } else if ["終章", "エピローグ", "Epilogue"]
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
    {
        BookEntryKind::Ending
    } else if ["あとがき", "後書き", "Afterword"]
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
    {
        BookEntryKind::Afterword
    } else if [
        "目次",
        "奥付",
        "著者紹介",
        "著者略歴",
        "表紙",
        "口絵",
        "Copyright",
        "Contents",
    ]
    .iter()
    .any(|prefix| trimmed.starts_with(prefix))
    {
        BookEntryKind::Auxiliary
    } else {
        BookEntryKind::Chapter
    };
    (inferred, BookEvidenceStatus::Provisional, "Vai trò hiển thị dựa trên nhãn nguồn và bản đồ chương; phân loại nội dung vẫn chưa được xác nhận.".into())
}

fn kind(kind: ScopeContentKind) -> BookEntryKind {
    match kind {
        ScopeContentKind::Opening => BookEntryKind::Opening,
        ScopeContentKind::Chapter => BookEntryKind::Chapter,
        ScopeContentKind::Ending => BookEntryKind::Ending,
        ScopeContentKind::SideStory => BookEntryKind::SideStory,
        ScopeContentKind::Afterword => BookEntryKind::Afterword,
        ScopeContentKind::OtherStory => BookEntryKind::StorySection,
        _ => BookEntryKind::Auxiliary,
    }
}

fn append_parts(book: &mut CachedBook, outline: &mut BookOutline) -> Result<(), BookError> {
    let record = book.record.as_ref().ok_or(BookError::InvalidSource)?;
    let anchors: HashMap<_, _> = record
        .source_index
        .anchors
        .iter()
        .filter(|anchor| anchor.is_unique)
        .map(|anchor| {
            (
                (anchor.canonical_path.as_str(), anchor.fragment.as_str()),
                anchor,
            )
        })
        .collect();
    let first_part = outline.entries.len();
    let mut seen = HashMap::new();
    for tree in &record.mapping.navigation {
        let mut nodes = vec![None; tree.items.len()];
        for (node_index, item) in tree.items.iter().enumerate() {
            let Some(StoredNavigationTarget::Resolved {
                canonical_path,
                fragment: Some(fragment),
            }) = &item.target
            else {
                continue;
            };
            let Some(anchor) = anchors.get(&(canonical_path.as_str(), fragment.as_str())) else {
                continue;
            };
            let source = location(&StoredBlockRange {
                canonical_path: canonical_path.clone(),
                block_id: anchor.block_id,
                start: anchor.unit_offset,
                end: anchor.unit_offset + 1,
            });
            let Some((root_entry, offset)) = book.owner(&source) else {
                continue;
            };
            let root = book.spans[root_entry.0];
            let label = clean(&item.label);
            if item.parent_index.is_none()
                || (offset == 0
                    && outline.entries[root_entry.0]
                        .title
                        .split_whitespace()
                        .eq(label.split_whitespace()))
            {
                nodes[node_index] = Some(root_entry);
                continue;
            }
            let parent = item
                .parent_index
                .and_then(|index| nodes.get(index as usize).copied().flatten())
                .filter(|id| book.spans[id.0].row == root.row && book.spans[id.0].start <= offset)
                .unwrap_or(root_entry);
            let key = (anchor.block_id, anchor.unit_offset, label.clone());
            if let Some(&id) = seen.get(&key) {
                nodes[node_index] = Some(id);
                continue;
            }
            let id = BookEntryId(outline.entries.len());
            seen.insert(key, id);
            nodes[node_index] = Some(id);
            outline.entries.push(BookEntry {
                id,
                parent: Some(parent),
                mapping_row: root.row,
                chapter: outline.entries[root_entry.0].chapter,
                title: label,
                kind: BookEntryKind::Part,
                role_status: BookEvidenceStatus::SourceHint,
                boundary_status: BookEvidenceStatus::Provisional,
                evidence: "Mục con có liên kết nguồn trong mục lục; giữ bên trong chương hiện tại."
                    .into(),
                source: Some(source),
                image_uses: BookImageUses::default(),
                unit_count: root.end - offset,
            });
            book.spans.push(EntrySpan {
                row: root.row,
                start: offset,
                end: root.end,
            });
        }
    }
    let part_count = outline.entries.len().saturating_sub(first_part);
    let mut stable_bounds = book.spans.clone();
    let mut stable = false;
    for _ in 0..=part_count {
        let mut children: HashMap<BookEntryId, Vec<usize>> = HashMap::new();
        for index in first_part..outline.entries.len() {
            let parent = outline.entries[index]
                .parent
                .ok_or(BookError::InvalidSource)?;
            children.entry(parent).or_default().push(index);
        }
        for siblings in children.values_mut() {
            siblings.sort_by_key(|&index| (book.spans[index].start, index));
        }
        let mut next_start = HashMap::new();
        for siblings in children.values() {
            for pair in siblings.windows(2) {
                next_start.insert(pair[0], book.spans[pair[1]].start);
            }
        }

        let mut bounds = book.spans.clone();
        let mut outside_parent = Vec::new();
        for index in first_part..outline.entries.len() {
            let parent = outline.entries[index]
                .parent
                .ok_or(BookError::InvalidSource)?;
            if parent.0 >= index {
                return Err(BookError::InvalidSource);
            }
            let span = book.spans[index];
            let parent_end = bounds.get(parent.0).ok_or(BookError::InvalidSource)?.end;
            if span.start >= parent_end {
                outside_parent.push(index);
                continue;
            }
            let end = next_start
                .get(&index)
                .copied()
                .unwrap_or(parent_end)
                .min(parent_end);
            if end < span.start {
                return Err(BookError::InvalidSource);
            }
            bounds[index] = EntrySpan { end, ..span };
        }

        if outside_parent.is_empty() {
            stable_bounds = bounds;
            stable = true;
            break;
        }

        let mut promoted = false;
        for index in outside_parent {
            let root = BookEntryId(book.spans[index].row);
            if outline.entries[index].parent == Some(root) {
                return Err(BookError::InvalidSource);
            }
            outline.entries[index].parent = Some(root);
            outline.entries[index].boundary_status = BookEvidenceStatus::NeedsReview;
            outline.entries[index].evidence =
                "Vị trí mục con không nằm trong khoảng nguồn của mục cha; cần đối chiếu mục lục."
                    .into();
            promoted = true;
        }
        if !promoted {
            return Err(BookError::InvalidSource);
        }
    }
    if !stable {
        return Err(BookError::InvalidSource);
    }

    for (index, span) in stable_bounds.iter().copied().enumerate().skip(first_part) {
        let unit_count = span
            .end
            .checked_sub(span.start)
            .ok_or(BookError::InvalidSource)?;
        book.spans[index] = span;
        outline.entries[index].unit_count = unit_count;
        let ids = &outline.entries[span.row].image_uses;
        let left = ids.as_slice().partition_point(|id| {
            outline.occurrences[id.0]
                .entry_offset
                .is_some_and(|offset| offset < span.start)
        });
        let right = ids.as_slice().partition_point(|id| {
            outline.occurrences[id.0]
                .entry_offset
                .is_some_and(|offset| offset < span.end)
        });
        outline.entries[index].image_uses =
            ids.subrange(left, right).ok_or(BookError::InvalidSource)?;
    }
    Ok(())
}
