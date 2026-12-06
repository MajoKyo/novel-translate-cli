use super::*;
use ratatui::buffer::CellWidth;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone)]
pub(super) struct Row {
    pub text: String,
    pub action: Option<Action>,
    pub unit: u64,
    pub source: Option<BookSourceLocation>,
}

impl Row {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            action: None,
            unit: 0,
            source: None,
        }
    }
    pub fn action(text: impl Into<String>, action: Action) -> Self {
        Self {
            action: Some(action),
            ..Self::text(text)
        }
    }
}

pub(super) fn wrap(text: &str, width: u16) -> Vec<String> {
    let width = usize::from(width.max(1));
    let mut result = Vec::new();
    let mut line = String::new();
    let mut used = 0;
    for grapheme in text.graphemes(true) {
        if grapheme == "\n" {
            result.push(std::mem::take(&mut line));
            used = 0;
            continue;
        }
        let size = usize::from(grapheme.cell_width());
        if used + size > width && !line.is_empty() {
            result.push(std::mem::take(&mut line));
            used = 0;
        }
        line.push_str(grapheme);
        used += size;
    }
    result.push(line);
    result
}

fn info(rows: &mut Vec<Row>, text: &str, width: u16) {
    rows.extend(wrap(text, width).into_iter().map(Row::text));
}

pub(super) fn edit_allowed(view: &BookView, key: char) -> bool {
    match key {
        'p' | 'b' => true,
        'k' => view
            .source
            .as_ref()
            .is_some_and(|source| source.classification.is_some()),
        'n' => view.chapter.is_some() && view.version.is_some(),
        'm' => view.chapter.is_some() && view.next_chapter.is_some() && view.version.is_some(),
        's' => view.chapter.is_some() && view.source.is_some() && view.version.is_some(),
        'd' => {
            view.chapter.is_some()
                && view.source.is_some()
                && view.version.is_some()
                && (view.previous_chapter.is_some() || view.next_chapter.is_some())
        }
        _ => false,
    }
}

fn issue_label(kind: BookIssueKind) -> &'static str {
    match kind {
        BookIssueKind::Source => "Nguồn nguyên tác",
        BookIssueKind::Navigation => "Mục lục",
        BookIssueKind::ImageReference => "Liên kết ảnh",
        BookIssueKind::Mapping => "Bản đồ chương",
        BookIssueKind::Boundary => "Ranh giới chương",
        BookIssueKind::Classification => "Phân loại nội dung",
        BookIssueKind::Relationship => "Liên kết giữa các phần",
        BookIssueKind::DecisionComparison => "Đối chiếu quyết định",
        BookIssueKind::NoteClassification => "Phân loại chú thích",
        BookIssueKind::NoteDecisionComparison => "Đối chiếu quyết định chú thích",
    }
}

pub(super) fn source_at_anchor(browser: &Browser) -> Option<BookSourceLocation> {
    let Mode::Read(entry) = browser.place.mode else {
        return None;
    };
    let page = browser.page.as_ref().filter(|page| {
        page.entry == entry
            && page.start == browser.place.page
            && browser.context() == Some(&page.context)
    })?;
    let mut unit = page.start;
    for item in &page.items {
        let count = item.source.end?.checked_sub(item.source.start?)?;
        let end = unit + u64::from(count);
        if browser.place.anchor >= unit && browser.place.anchor < end {
            let mut source = item.source.clone();
            if let BookReadContent::Text { text, .. } = &item.content
                && text.graphemes(true).count() == count as usize
            {
                source.start =
                    Some(source.start? + u32::try_from(browser.place.anchor - unit).ok()?);
                source.end = source.start.map(|start| start + 1);
            }
            return Some(source);
        }
        unit = end;
    }
    None
}

struct SourceLines {
    rows: Vec<Row>,
    text: String,
    used: u16,
    width: u16,
    unit: u64,
    source: Option<BookSourceLocation>,
}

impl SourceLines {
    fn flush(&mut self) {
        if !self.text.is_empty() {
            self.rows.push(Row {
                text: std::mem::take(&mut self.text),
                action: None,
                unit: self.unit,
                source: self.source.take(),
            });
        }
        self.used = 0;
    }
    fn append(&mut self, text: &str, unit: u64, source: &BookSourceLocation) {
        for grapheme in text.graphemes(true) {
            if grapheme == "\n" {
                self.flush();
                continue;
            }
            let size = grapheme.cell_width();
            if self.used.saturating_add(size) > self.width && !self.text.is_empty() {
                self.flush();
            }
            if self.text.is_empty() {
                self.unit = unit;
                self.source = Some(source.clone());
            }
            self.text.push_str(grapheme);
            self.used = self.used.saturating_add(size);
        }
    }
}

fn read_rows(browser: &Browser, outline: &BookOutline, entry: BookEntryId, width: u16) -> Vec<Row> {
    let Some(page) = browser
        .page
        .as_ref()
        .filter(|page| page.entry == entry && page.start == browser.place.page)
    else {
        return vec![Row::text(if browser.error.is_some() {
            "Chưa đọc được phần này. Chọn Đọc lại để thử lại."
        } else {
            "Đang đọc nguyên tác…"
        })];
    };
    let mut lines = SourceLines {
        rows: Vec::new(),
        text: String::new(),
        used: 0,
        width: width.max(1),
        unit: page.start,
        source: None,
    };
    let mut unit = page.start;
    for item in &page.items {
        let count = item
            .source
            .end
            .unwrap_or(0)
            .saturating_sub(item.source.start.unwrap_or(0));
        match &item.content {
            BookReadContent::Text { text, .. } => {
                let exact = text.graphemes(true).count() == count as usize;
                for (index, grapheme) in text.graphemes(true).enumerate() {
                    let mut source = item.source.clone();
                    if exact {
                        source.start = source.start.map(|start| start + index as u32);
                        source.end = source.start.map(|start| start + 1);
                    }
                    lines.append(
                        grapheme,
                        unit + if exact { index as u64 } else { 0 },
                        &source,
                    );
                }
            }
            BookReadContent::Ruby { base, annotation } => {
                lines.append(&format!("{base}〔{annotation}〕"), unit, &item.source)
            }
            BookReadContent::Image { occurrence } => {
                lines.flush();
                let usage = &outline.occurrences[occurrence.0];
                let name = usage
                    .image
                    .and_then(|id| outline.images.get(id.0))
                    .map_or("Ảnh chưa xác định", |image| image.name.as_str());
                let ordinal = outline.entries[entry.0]
                    .image_uses
                    .as_slice()
                    .iter()
                    .position(|id| id == occurrence)
                    .map_or(1, |index| index + 1);
                for text in wrap(&format!("[Ảnh {ordinal} · {name}]"), width) {
                    lines.rows.push(Row {
                        text,
                        action: usage.image.map(|_| Action::ImageUse(*occurrence)),
                        unit,
                        source: Some(item.source.clone()),
                    });
                }
            }
            BookReadContent::LineBreak => {
                if lines.text.is_empty() {
                    lines.rows.push(Row {
                        unit,
                        source: Some(item.source.clone()),
                        ..Row::text("")
                    });
                } else {
                    lines.flush();
                }
            }
            BookReadContent::SceneBreak => {
                lines.flush();
                lines.rows.push(Row {
                    unit,
                    source: Some(item.source.clone()),
                    ..Row::text("＊ ＊ ＊")
                });
            }
            BookReadContent::Marker { label } => {
                lines.append(&format!("[Mốc: {label}]"), unit, &item.source)
            }
        }
        unit += u64::from(count);
        if item.paragraph_end {
            lines.flush();
            lines.rows.push(Row {
                unit: unit.saturating_sub(1),
                source: Some(item.source.clone()),
                ..Row::text("")
            });
        }
    }
    lines.flush();
    if lines.rows.is_empty() {
        lines.rows.push(Row::text("Đã đến cuối phần đang đọc."));
    }
    for (available, label, action) in [
        (page.start > 0, "Phần nguyên tác trước", Action::Previous),
        (page.next.is_some(), "Phần nguyên tác tiếp", Action::Next),
    ] {
        if available {
            lines.rows.push(Row {
                unit: unit.saturating_sub(1),
                ..Row::action(label, action)
            });
        }
    }
    lines.rows
}

pub(super) fn tree(browser: &Browser) -> Vec<BookEntryId> {
    let Some(outline) = &browser.outline else {
        return Vec::new();
    };
    let query = browser.chapter_query.trim().to_lowercase();
    if !query.is_empty() {
        return outline
            .entries
            .iter()
            .filter(|entry| entry.title.to_lowercase().contains(&query))
            .map(|entry| entry.id)
            .collect();
    }
    let mut children = std::collections::HashMap::<Option<BookEntryId>, Vec<BookEntryId>>::new();
    for entry in &outline.entries {
        children.entry(entry.parent).or_default().push(entry.id);
    }
    let mut stack: Vec<_> = children
        .get(&None)
        .into_iter()
        .flatten()
        .rev()
        .copied()
        .collect();
    let mut result = Vec::new();
    while let Some(id) = stack.pop() {
        result.push(id);
        if browser.expanded.contains(&id)
            && let Some(items) = children.get(&Some(id))
        {
            stack.extend(items.iter().rev().copied());
        }
    }
    result
}

pub(super) fn entry_label(outline: &BookOutline, entry: &BookEntry) -> String {
    let mut depth = 0;
    let mut parent = entry.parent;
    while let Some(id) = parent {
        depth += 1;
        parent = outline.entries.get(id.0).and_then(|entry| entry.parent);
        if depth >= 256 {
            break;
        }
    }
    let marker = if entry.kind == BookEntryKind::Part {
        "·"
    } else {
        "▸"
    };
    format!("{}{marker} {}", "  ".repeat(depth.min(8)), entry.title)
}

pub(super) fn rows(browser: &Browser, width: u16, mode: Mode) -> Vec<Row> {
    let mut rows = Vec::new();
    let Some(outline) = &browser.outline else {
        info(
            &mut rows,
            if browser.pending.is_some() {
                "Đang đọc mục lục…"
            } else if browser.error.is_some() {
                "Chọn Đọc lại để đọc nguồn đã lưu."
            } else if browser.catalog_ready {
                "Workspace chưa có tập. Chọn ＋ Nhập tập truyện."
            } else {
                "Đang đọc danh sách tập…"
            },
            width,
        );
        return rows;
    };
    if outline.context.is_none() {
        rows.push(Row::text("Chưa có nguồn trong tập này."));
        return rows;
    }
    if mode == Mode::Images(None)
        && let Some(error) = &browser.image_catalog_error
    {
        info(
            &mut rows,
            &format!("Chưa đọc được danh sách ảnh: {}", error.message()),
            width,
        );
        rows.push(Row::action("Đọc lại nguồn đã lưu", Action::Retry));
        return rows;
    }
    if mode == Mode::Images(None)
        && let Some(catalog) = &browser.image_catalog
    {
        for resource in &catalog.entries {
            let name = resource.canonical_path.as_deref().unwrap_or(&resource.name);
            let reason = resource
                .unavailable
                .as_ref()
                .map_or_else(String::new, |reason| format!(" · {reason}"));
            rows.push(Row::action(
                format!("{} · {} vị trí{reason}", name, resource.occurrences.len()),
                Action::CatalogImage(resource.key),
            ));
        }
        if rows.is_empty() {
            rows.push(Row::text("Tập này không có ảnh (0). Esc: Trở về."));
        }
        return rows;
    }
    match mode {
        Mode::UnavailableImage(key) => {
            if let Some(resource) = browser
                .image_catalog
                .as_ref()
                .and_then(|catalog| catalog.entries.get(key.0))
            {
                info(
                    &mut rows,
                    resource
                        .unavailable
                        .as_deref()
                        .unwrap_or("Nguồn ảnh không khả dụng."),
                    width,
                );
            }
        }
        Mode::Tree => {
            for id in tree(browser) {
                let entry = &outline.entries[id.0];
                rows.push(Row::action(entry_label(outline, entry), Action::Entry(id)));
            }
        }
        Mode::Entry(id) => {
            if let Some(entry) = outline.entries.get(id.0) {
                rows.push(Row::action("Đọc chương", Action::Read(id, 0)));
                rows.push(Row::action(
                    format!("Ảnh trong chương ({})", entry.image_uses.len()),
                    Action::Images(Some(id)),
                ));
                rows.push(Row::action("Thao tác khác", Action::More));
                for child in outline
                    .entries
                    .iter()
                    .filter(|child| child.parent == Some(id))
                {
                    rows.push(Row::action(child.title.clone(), Action::Entry(child.id)));
                }
                if entry.boundary_status != BookEvidenceStatus::Confirmed {
                    info(
                        &mut rows,
                        "Ranh giới tạm: điểm bắt đầu/kết thúc vẫn cần đối chiếu với nguồn.",
                        width,
                    );
                }
                info(&mut rows, &entry.evidence, width);
            }
        }
        Mode::Read(entry) => return read_rows(browser, outline, entry, width),
        Mode::Images(entry) => {
            let ids: Vec<_> = match entry {
                Some(entry) => outline.entries[entry.0]
                    .image_uses
                    .as_slice()
                    .iter()
                    .filter_map(|id| {
                        outline.occurrences[id.0]
                            .image
                            .map(|image| (image, Some(*id)))
                    })
                    .collect(),
                None => outline
                    .images
                    .iter()
                    .map(|image| (image.id, None))
                    .collect(),
            };
            let mut names = std::collections::HashMap::new();
            for image in &outline.images {
                *names.entry(image.name.as_str()).or_insert(0_usize) += 1;
            }
            for (index, (id, usage)) in ids.into_iter().enumerate() {
                let image = &outline.images[id.0];
                let name = if names
                    .get(image.name.as_str())
                    .is_some_and(|count| *count > 1)
                {
                    image.canonical_path.as_str()
                } else {
                    image.name.as_str()
                };
                let label = if entry.is_some() {
                    format!("Ảnh {} · {}", index + 1, name)
                } else {
                    format!("{} · {} vị trí", name, image.uses.len())
                };
                rows.push(Row::action(
                    label,
                    usage.map_or(Action::Image(id), Action::ImageUse),
                ));
            }
            if rows.is_empty() {
                rows.push(Row::text("Chưa có ảnh gắn với mục này."));
            }
        }
        Mode::Image(id) => {
            if let Some(image) = outline.images.get(id.0) {
                if let Some(usage) = browser
                    .place
                    .image_use
                    .and_then(|id| outline.occurrences.get(id.0))
                {
                    rows.push(Row::action(
                        "Đến vị trí ảnh đã chọn",
                        Action::Occurrence(usage.id),
                    ));
                    if let Some(entry) = usage.entry.and_then(|id| outline.entries.get(id.0)) {
                        let index = entry
                            .image_uses
                            .as_slice()
                            .iter()
                            .position(|id| *id == usage.id)
                            .map_or(1, |index| index + 1);
                        info(&mut rows, &format!("{} › Ảnh {index}", entry.title), width);
                    }
                }
                rows.push(Row::action("Các vị trí trong nguyên tác", Action::Uses(id)));
                if let [usage] = image.uses.as_slice() {
                    rows.push(Row::action("Đến vị trí ảnh", Action::Occurrence(*usage)));
                }
                rows.push(Row::action(
                    "Mở thư mục chứa ảnh",
                    Action::ImageAction(crate::image_actions::ImageAction::Reveal),
                ));
                rows.push(Row::action(
                    "Lưu bản sao vào…",
                    Action::ImageAction(crate::image_actions::ImageAction::SaveCopy),
                ));
                info(&mut rows, &format!("Tập: {}", browser.title), width);
                info(&mut rows, &format!("Tệp gốc: {}", image.name), width);
                info(
                    &mut rows,
                    &format!("Trong EPUB: {}", image.canonical_path),
                    width,
                );
                if let Some(reason) = &image.unassigned_reason {
                    info(&mut rows, reason, width);
                }
                for usage in &image.uses {
                    let usage = &outline.occurrences[usage.0];
                    let ordinal = usage
                        .entry
                        .and_then(|id| outline.entries.get(id.0))
                        .and_then(|entry| {
                            entry
                                .image_uses
                                .as_slice()
                                .iter()
                                .position(|id| *id == usage.id)
                        })
                        .map(|index| index + 1);
                    let label = usage
                        .entry
                        .and_then(|id| outline.entries.get(id.0))
                        .map_or("Chưa gắn vào chương", |entry| entry.title.as_str());
                    info(
                        &mut rows,
                        &format!(
                            "{} › {label}{} · {}",
                            browser.title,
                            ordinal.map_or_else(String::new, |index| format!(" › Ảnh {index}")),
                            usage.source.path
                        ),
                        width,
                    );
                    if let Some(reason) = &usage.reason {
                        info(&mut rows, reason, width);
                    }
                }
            }
        }
        Mode::Uses(id) => {
            if let Some(image) = outline.images.get(id.0) {
                for (index, usage) in image.uses.iter().enumerate() {
                    let item = &outline.occurrences[usage.0];
                    let title = item
                        .entry
                        .and_then(|entry| outline.entries.get(entry.0))
                        .map_or("Chưa gắn vào chương", |entry| entry.title.as_str());
                    rows.push(Row::action(
                        format!("Vị trí {} · {title}", index + 1),
                        Action::Occurrence(*usage),
                    ));
                }
                if image.uses.is_empty() {
                    info(
                        &mut rows,
                        "Ảnh chưa có vị trí trong nguyên tác. Tệp vẫn nằm trong danh sách ảnh toàn tập.",
                        width,
                    );
                }
            }
        }
        Mode::Issues => {
            if let Some(page) = browser
                .issues
                .as_ref()
                .filter(|page| page.start == browser.place.issue_page)
            {
                for issue in &page.issues {
                    rows.push(Row::action(
                        format!(
                            "{} · {} · {}",
                            issue.index + 1,
                            issue_label(issue.kind),
                            issue.message
                        ),
                        Action::Issue(issue.index),
                    ));
                }
                if page.issues.is_empty() {
                    rows.push(Row::text(
                        "Không có ghi nhận cần xem lại trong phiên bản này.",
                    ));
                }
                if page.start > 0 {
                    rows.push(Row::action("Trang ghi nhận trước", Action::Previous));
                }
                if page.next.is_some() {
                    rows.push(Row::action("Trang ghi nhận tiếp", Action::Next));
                }
            } else {
                rows.push(Row::text(if browser.error.is_some() {
                    "Chưa đọc được lý do. Chọn Đọc lại."
                } else {
                    "Đang đọc các lý do cần xem lại…"
                }));
            }
        }
        Mode::Issue(index) => {
            if let Some(issue) = browser
                .issues
                .as_ref()
                .and_then(|page| page.issues.iter().find(|issue| issue.index == index))
            {
                if let (Some(entry), Some(offset)) = (issue.entry, issue.entry_offset) {
                    rows.push(Row::action(
                        "Đến nguyên tác liên quan",
                        Action::Read(entry, offset),
                    ));
                }
                info(
                    &mut rows,
                    &format!("Loại: {}", issue_label(issue.kind)),
                    width,
                );
                info(&mut rows, &issue.message, width);
                if let Some(source) = &issue.source {
                    info(
                        &mut rows,
                        &format!(
                            "Nguồn: {}{}",
                            source.path,
                            source
                                .line
                                .map(|line| format!(" · dòng {line}"))
                                .unwrap_or_default()
                        ),
                        width,
                    );
                }
                if let Some(reason) = &issue.unlocated_reason {
                    info(&mut rows, reason, width);
                }
            }
        }
        Mode::More => {
            let Some(view) = &browser.menu else {
                rows.push(Row::text(if browser.error.is_some() {
                    "Chưa đọc được thao tác cho vị trí này. Chọn Đọc lại."
                } else {
                    "Đang đọc các thao tác cho vị trí đang chọn…"
                }));
                return rows;
            };
            for (label, key) in [
                ("Phạm vi của tập", 'p'),
                ("Mặc định cho bộ truyện", 'b'),
                ("Phân loại nội dung", 'k'),
                ("Đổi tên chương", 'n'),
                ("Gộp chương", 'm'),
                ("Tách chương", 's'),
                ("Dời ranh giới", 'd'),
            ] {
                if edit_allowed(view, key) {
                    rows.push(Row::action(label, Action::Edit(key)));
                }
            }
            info(
                &mut rows,
                "Các chỉnh sửa mở bản nháp. Chỉ xác nhận rõ sau xem trước mới lưu.",
                width,
            );
        }
    }
    rows
}
