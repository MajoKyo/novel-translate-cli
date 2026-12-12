use super::*;
use crate::import_codec::{
    InventoryCode, ReferenceIssue, ReferenceTarget, ScopeLocation, ScopeRecord, SourceIssue,
    StoredMainFlow, StoredMapIssue, UnresolvedReference,
};

fn kind(issue: ReviewIssue) -> BookIssueKind {
    match issue {
        ReviewIssue::Source(_) => BookIssueKind::Source,
        ReviewIssue::Navigation(_) => BookIssueKind::Navigation,
        ReviewIssue::ResourceReference(_) => BookIssueKind::ImageReference,
        ReviewIssue::Mapping(_) => BookIssueKind::Mapping,
        ReviewIssue::UnclassifiedBoundary(_) => BookIssueKind::Boundary,
        ReviewIssue::Classification(_) => BookIssueKind::Classification,
        ReviewIssue::Relationship(_) => BookIssueKind::Relationship,
        ReviewIssue::DecisionComparison(_) => BookIssueKind::DecisionComparison,
        ReviewIssue::NoteClassification(_) => BookIssueKind::NoteClassification,
        ReviewIssue::NoteDecisionComparison(_) => BookIssueKind::NoteDecisionComparison,
    }
}

pub(super) fn counts(issues: &[ReviewIssue]) -> Vec<BookIssueCount> {
    let mut result: Vec<BookIssueCount> = Vec::new();
    for &issue in issues {
        let kind = kind(issue);
        if let Some(count) = result.iter_mut().find(|count| count.kind == kind) {
            count.records += 1;
        } else {
            result.push(BookIssueCount { kind, records: 1 });
        }
    }
    result
}

pub(super) fn page(
    book: &CachedBook,
    context: &BookReadContext,
    start: usize,
    limit: usize,
) -> Result<BookIssuePage, BookError> {
    if start > book.issues.len() {
        return Err(BookError::InvalidEdit);
    }
    let end = start
        .saturating_add(limit.clamp(1, MAX_ISSUE_PAGE))
        .min(book.issues.len());
    let record = book.record.as_ref().ok_or(BookError::InvalidSource)?;
    let mut issues = Vec::new();
    for (offset, &issue) in book.issues[start..end].iter().enumerate() {
        let (message, source) = describe(record, issue)?;
        let owner = source.as_ref().and_then(|source| book.owner(source));
        let image_path = referenced_image(record, issue)
            .or_else(|| source.as_ref().map(|source| source.path.as_str()));
        let image = image_path
            .and_then(|path| {
                book.outline
                    .images
                    .iter()
                    .find(|image| image.canonical_path == path)
            })
            .map(|image| image.id);
        let unlocated_reason = if owner.is_none() {
            Some(if source.is_some() {
                "Có thông tin tệp hoặc liên kết nhưng chưa xác định được một vị trí duy nhất trong chương."
            } else {
                "Ghi nhận thuộc toàn tập; nguồn chưa cung cấp vị trí đoạn hoặc ảnh cụ thể."
            }.into())
        } else {
            None
        };
        issues.push(BookReviewIssue {
            index: start + offset,
            kind: kind(issue),
            message,
            source,
            entry: owner.map(|value| value.0),
            entry_offset: owner.map(|value| value.1),
            image,
            unlocated_reason,
        });
    }
    Ok(BookIssuePage {
        context: context.clone(),
        start,
        total: book.issues.len(),
        next: (end < book.issues.len()).then_some(end),
        issues,
    })
}

fn file(path: Option<&str>, line: Option<u32>, column: Option<u32>) -> Option<BookSourceLocation> {
    path.filter(|path| !path.is_empty())
        .map(|path| BookSourceLocation {
            path: path.to_owned(),
            block: None,
            start: None,
            end: None,
            line,
            column,
        })
}

fn scope_source(source: &ScopeLocation) -> Option<BookSourceLocation> {
    match source {
        ScopeLocation::TextRanges { ranges } => ranges.first().map(|range| {
            location(&StoredBlockRange {
                canonical_path: range.canonical_path.clone(),
                block_id: range.block_id,
                start: range.start,
                end: range.end,
            })
        }),
        ScopeLocation::Element { canonical_path, .. }
        | ScopeLocation::Attribute { canonical_path, .. } => file(Some(canonical_path), None, None),
    }
}

fn record_source(record: &VolumeRecord, index: usize) -> Option<BookSourceLocation> {
    match record.scope.records.get(index)? {
        ScopeRecord::Content(item) => scope_source(&item.input.observation.location),
        ScopeRecord::Related(item) => scope_source(&item.input.location),
        ScopeRecord::NoteReference(item) => scope_source(&item.location),
    }
}

fn describe(
    record: &VolumeRecord,
    issue: ReviewIssue,
) -> Result<(String, Option<BookSourceLocation>), BookError> {
    let result = match issue {
        ReviewIssue::Source(index) => match record.diagnostics.source.get(index).ok_or(BookError::InvalidSource)? {
            SourceIssue::InventoryPartial {} => ("Chưa kiểm kê đầy đủ các thành phần của sách.".into(),None),
            SourceIssue::InvalidOptionalNavigation {canonical_path} => ("Tệp mục lục phụ không đọc được; cần đối chiếu ranh giới với nguồn.".into(),file(Some(canonical_path),None,None)),
            SourceIssue::Inventory {value} => (inventory_message(value.code).into(),file(value.resource_path.as_deref(),value.line,value.column)),
            SourceIssue::UnsupportedFixedLayout {canonical_path} => ("Trang cố định này chưa được hỗ trợ đầy đủ; cần kiểm tra nội dung và vị trí ảnh.".into(),file(Some(canonical_path),None,None)),
            SourceIssue::UnsupportedEncryption {canonical_path} => ("Tài nguyên bị mã hóa nên chưa thể đọc và đối chiếu đầy đủ.".into(),file(Some(canonical_path),None,None)),
            SourceIssue::DuplicateXhtmlId {canonical_path,id} => (format!("Mốc nguồn ‘{}’ bị trùng trong cùng tệp; liên kết tới mốc cần đối chiếu.",clean(id)),file(Some(canonical_path),None,None)),
            SourceIssue::ProtectedResourceMissing {canonical_path} => ("Ảnh hoặc tài nguyên được nhắc trong nguyên tác chưa có tệp nguồn hợp lệ.".into(),file(Some(canonical_path),None,None)),
        },
        ReviewIssue::Navigation(index) => {
            let issue=record.diagnostics.navigation.get(index).ok_or(BookError::InvalidSource)?;
            (navigation_message(&issue.code).into(),file(issue.resource_path.as_deref(),issue.line,issue.column))
        }
        ReviewIssue::ResourceReference(index) => match record.diagnostics.unresolved_resource_uses.get(index).ok_or(BookError::InvalidSource)? {
            UnresolvedReference::Reference(usage) => {
                let description=match &usage.target {
                    ReferenceTarget::Missing {path,..} => format!("Liên kết tới tài nguyên ‘{}’ chưa tìm thấy đích hợp lệ.",clean(path)),
                    ReferenceTarget::Ambiguous {} => "Liên kết tài nguyên có nhiều đích có thể khớp; chưa chọn được đích duy nhất.".into(),
                    ReferenceTarget::External {..} => "Liên kết trỏ ra ngoài EPUB; tài nguyên chưa được tải vào nguồn của tập.".into(),
                    ReferenceTarget::Invalid {reason} => reference_message(reason).into(),
                    ReferenceTarget::Internal {..} => "Tham chiếu tài nguyên chưa được đối chiếu đầy đủ với nguồn đã lưu.".into(),
                };
                let source=if let [occurrence]=usage.source_occurrences.as_slice() {
                    Some(location(&StoredBlockRange {canonical_path:usage.source_path.clone(),block_id:occurrence.block_id,start:occurrence.unit_offset,end:occurrence.unit_offset+1}))
                } else {file(Some(&usage.source_path),Some(usage.location.line),Some(usage.location.column))};
                (description,source)
            }
            UnresolvedReference::Diagnostic(issue) => (reference_message(&issue.code).into(),reference_source(&issue.code).or_else(||file(Some(&issue.source_path),issue.location.as_ref().map(|location| location.line),issue.location.as_ref().map(|location| location.column)))),
        },
        ReviewIssue::Mapping(index) => match record.diagnostics.mapping.get(index).ok_or(BookError::InvalidSource)? {
            StoredMapIssue::NavigationSourceUnavailable {resource_path,..} => ("Chưa có mục lục nguồn dùng được để xác lập ranh giới; bản đồ hiện tại cần đối chiếu.".into(),file(resource_path.as_deref(),None,None)),
            StoredMapIssue::NavigationTargetUnresolved {resource_path,label,raw_href,..} => (format!("Mục lục ‘{}’ chưa tìm được vị trí nguồn{}.",clean(label),raw_href.as_deref().map(|href|format!(" từ liên kết ‘{}’",clean(href))).unwrap_or_default()),file(Some(resource_path),None,None)),
            StoredMapIssue::NavigationTargetAmbiguous {resource_path,label,..} => (format!("Mục lục ‘{}’ có nhiều vị trí nguồn cùng khớp; cần chọn đúng ranh giới.",clean(label)),file(Some(resource_path),None,None)),
            StoredMapIssue::NavigationSourcesConflict {from_path,to_path,..} => ("Các nguồn mục lục đưa ra thông tin ranh giới khác nhau; cần đối chiếu thứ tự và nhãn gốc.".into(),file(from_path.as_deref().or(to_path.as_deref()),None,None)),
            StoredMapIssue::NavigationHeadingConflict {from_path,to_path,..} => ("Mục lục và tiêu đề trong nguyên tác không thống nhất về ranh giới; cần xem lại vị trí bắt đầu/kết thúc.".into(),file(from_path.as_deref().or(to_path.as_deref()),None,None)),
            StoredMapIssue::ConfirmedBoundaryStale {canonical_path,block_id,..} => ("Ranh giới đã xác nhận thuộc một phiên bản nguồn hoặc mapping khác; cần đối chiếu lại trước khi dùng.".into(),Some(location(&StoredBlockRange {canonical_path:canonical_path.clone(),block_id:*block_id,start:0,end:1}))),
            StoredMapIssue::HeadingFallback {canonical_path,block_id,..} => ("Ranh giới tạm đang dựa vào tiêu đề trong nguyên tác vì mục lục chưa đủ căn cứ.".into(),Some(location(&StoredBlockRange {canonical_path:canonical_path.clone(),block_id:*block_id,start:0,end:1}))),
            StoredMapIssue::FileEdgeFallback {canonical_path,block_id} => ("Ranh giới tạm đang theo mép tệp nguồn; một chương có thể tiếp tục ở tệp khác.".into(),Some(location(&StoredBlockRange {canonical_path:canonical_path.clone(),block_id:*block_id,start:0,end:1}))),
            StoredMapIssue::InputDiagnostic {value} => (navigation_message(&value.code).into(),file(value.resource_path.as_deref(),value.line,value.column)),
        },
        ReviewIssue::UnclassifiedBoundary(index) => {
            let Some(StoredMainFlow::Unclassified {ranges,..})=record.mapping.volume.main_flow.get(index) else{return Err(BookError::InvalidSource)};
            ("Vùng nguồn chưa được gắn ranh giới chương rõ ràng. Hãy đối chiếu điểm bắt đầu và kết thúc.".into(),ranges.first().map(location))
        }
        ReviewIssue::Classification(index) => ("Chưa xác nhận phần này là nội dung truyện hay phần phụ; phạm vi xử lý còn cần kiểm tra.".into(),record_source(record,index)),
        ReviewIssue::Relationship(index) => ("Nhãn, chú thích hoặc nội dung liên quan chưa gắn được duy nhất với phần truyện tương ứng.".into(),record_source(record,index)),
        ReviewIssue::DecisionComparison(index) => ("Quyết định phân loại đã có cần đối chiếu lại vì nguồn hoặc mapping hiện tại đã khác.".into(),record_source(record,index)),
        ReviewIssue::NoteClassification(index) => ("Chú thích này chưa được xác nhận phạm vi xử lý.".into(),record.scope.notes.get(index).and_then(|note|scope_source(&note.content.input.observation.location))),
        ReviewIssue::NoteDecisionComparison(index) => ("Phân loại chú thích đã có cần đối chiếu với nguồn và mapping đang mở.".into(),record.scope.notes.get(index).and_then(|note|scope_source(&note.content.input.observation.location))),
    };
    Ok(result)
}

fn reference_source(mut issue: &ReferenceIssue) -> Option<BookSourceLocation> {
    let mut source = None;
    while let ReferenceIssue::At {
        source_path,
        line,
        column,
        reason,
    } = issue
    {
        source = file(Some(source_path), *line, *column).or(source);
        issue = reason;
    }
    source
}

fn referenced_image(record: &VolumeRecord, issue: ReviewIssue) -> Option<&str> {
    let ReviewIssue::ResourceReference(index) = issue else {
        return None;
    };
    let UnresolvedReference::Reference(usage) =
        record.diagnostics.unresolved_resource_uses.get(index)?
    else {
        return None;
    };
    match &usage.target {
        ReferenceTarget::Internal { path, .. } | ReferenceTarget::Missing { path, .. } => {
            Some(path)
        }
        _ => None,
    }
}

fn reference_message(issue: &ReferenceIssue) -> &'static str {
    match issue {
        ReferenceIssue::At { reason, .. } => reference_message(reason),
        ReferenceIssue::Missing {} => {
            "Không tìm thấy tài nguyên hoặc mốc mà liên kết đang tham chiếu."
        }
        ReferenceIssue::Ambiguous {} => {
            "Liên kết tài nguyên khớp nhiều đích; chưa xác định được đích duy nhất."
        }
        ReferenceIssue::External {} => {
            "Tài nguyên nằm ngoài EPUB và chưa được đọc vào nguồn của tập."
        }
        ReferenceIssue::UnsafeUri {} => {
            "Địa chỉ tài nguyên không an toàn hoặc không thuộc phạm vi EPUB được hỗ trợ."
        }
        ReferenceIssue::InvalidCss {} => {
            "CSS có cấu trúc không đọc được; vị trí ảnh hoặc tài nguyên liên quan cần đối chiếu."
        }
        ReferenceIssue::InvalidSrcset {} => {
            "Danh sách ảnh thay thế có cú pháp không đọc được; cần đối chiếu ảnh nguồn."
        }
        ReferenceIssue::ImportCycle {} => {
            "Các tệp CSS tham chiếu vòng; chưa kiểm tra được đầy đủ các tài nguyên liên quan."
        }
        ReferenceIssue::SourceMismatch {} => {
            "Tham chiếu tài nguyên không khớp với phiên bản nguồn đã lưu."
        }
        ReferenceIssue::XmlMalformed {} => {
            "Tệp nguồn có XML không đọc được nên tham chiếu chưa được xác định đầy đủ."
        }
        _ => {
            "Việc kiểm tra tham chiếu tài nguyên chưa hoàn tất trong giới hạn đọc an toàn; cần đối chiếu tại tệp nguồn này."
        }
    }
}

fn navigation_message(code: &str) -> &'static str {
    // These are the saved SourceInputDiagnostic codes. Keep the existing
    // string-valued wire format; do not parse Debug output or change it.
    match code {
        "NavigationMissing" => {
            "Sách thiếu mục lục dùng được; cần đối chiếu ranh giới với nguyên tác."
        }
        "NavigationSourcesConflict" | "NavigationTreeMismatch" => {
            "Các mục lục nguồn không thống nhất; giữ bằng chứng riêng để đối chiếu nhãn và thứ tự."
        }
        "NavigationTargetMissing" | "NavigationTargetUnlisted" => {
            "Liên kết mục lục trỏ tới tài nguyên thiếu hoặc chưa được khai báo trong EPUB."
        }
        "NavigationTargetAmbiguous" => {
            "Liên kết mục lục khớp nhiều đích; chưa xác định được một vị trí duy nhất."
        }
        "NavigationInvalidXml" | "NavigationXmlUnavailable" | "NavigationInvalidXhtmlRoot" => {
            "Tệp mục lục không đọc được thành tài liệu XML/XHTML hợp lệ; cần kiểm tra nguồn."
        }
        "NavigationDepthLimitExceeded" => {
            "Mục lục lồng quá sâu so với giới hạn đọc an toàn; cây hiện tại cần đối chiếu."
        }
        "NavigationStructureUnsupported" => {
            "Cấu trúc mục lục chưa được hỗ trợ đầy đủ; cần đối chiếu mục và liên kết nguồn."
        }
        _ => {
            "Thông tin mục lục chưa giải được đầy đủ; cần đối chiếu nhãn, liên kết và vị trí nguồn."
        }
    }
}

fn inventory_message(code: InventoryCode) -> &'static str {
    use InventoryCode::*;
    match code {
        NavigationMissing => {
            "Sách thiếu mục lục dùng được; ranh giới chương cần đối chiếu với nguyên tác."
        }
        NavigationSourcesConflict => {
            "Các mục lục nguồn đưa ra thông tin khác nhau; cần đối chiếu nhãn và thứ tự."
        }
        NavigationTargetMissing | NavigationTargetUnlisted | NavigationTargetAmbiguous => {
            "Đích liên kết mục lục thiếu, chưa được khai báo hoặc chưa xác định duy nhất."
        }
        NavigationInvalidXml | NavigationStructureUnsupported | NavigationDepthLimitExceeded => {
            "Cấu trúc mục lục chưa đọc được đầy đủ; cần kiểm tra tệp mục lục nguồn."
        }
        ResourceMissing | SpineResourceMissing | ReferencedImageMissing => {
            "Tệp tài nguyên hoặc ảnh được tham chiếu không có trong EPUB tại địa chỉ đã khai báo."
        }
        ResourcePathAmbiguous => {
            "Có nhiều tài nguyên cùng khớp địa chỉ; cần đối chiếu đúng tệp nguồn."
        }
        ReferencedImageUnlisted => {
            "Ảnh được sử dụng trong nội dung nhưng chưa được khai báo đầy đủ trong danh sách tài nguyên."
        }
        UnsupportedEncryption
        | EncryptedResourceMissing
        | EncryptedResourceUnlisted
        | EncryptionMetadataInvalid => {
            "Tài nguyên có vấn đề mã hóa hoặc thông tin mã hóa; chưa thể đối chiếu đầy đủ nội dung."
        }
        FixedLayoutTextUnsupported | FixedLayoutPageUnsupported => {
            "Trang cố định có thành phần chưa hỗ trợ; cần kiểm tra chữ và vị trí ảnh của trang."
        }
        ExternalReferenceNotRead | ExternalResourceNotRead | RemoteResourcesUnsupported => {
            "Tài nguyên trỏ ra ngoài EPUB, chưa được tải và kiểm tra trong nguồn đã lưu."
        }
        ScriptedContentUnsupported => {
            "Nội dung phụ thuộc script chưa được hỗ trợ đầy đủ; cần đối chiếu nguồn."
        }
        XmlMalformed
        | XmlExternalEntityRejected
        | XmlEntityReferenceUnknown
        | XmlEncodingUnsupported => {
            "XML hoặc mã hóa văn bản không đọc được an toàn; cần kiểm tra tệp nguồn được ghi nhận."
        }
        _ => {
            "Cấu trúc hoặc tài nguyên EPUB chưa được kiểm tra đầy đủ; cần đối chiếu thông tin tại tệp nguồn được ghi nhận."
        }
    }
}
