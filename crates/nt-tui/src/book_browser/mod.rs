//! Version-bound book navigation. Projection and UI actions never write data.
mod content;
mod render;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
#[path = "../image_viewer/browser_tests.rs"]
mod viewer_tests;

use crate::book_reading::*;
use crate::image_actions::{ImageAction, ImageSelection};
use crate::{BookError, BookView, BookWorkspace};
use nt_application::volume_import::VolumeId;
use std::collections::HashSet;
use std::sync::Arc;

#[cfg(test)]
pub(crate) use render::cover_viewport;
pub(crate) use render::{BrowserFrame, ascii_safe};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Request {
    pub serial: u64,
    pub kind: RequestKind,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum RequestKind {
    Outline(VolumeId),
    Content(BookReadContext, BookEntryId, u64),
    Issues(BookReadContext, usize),
    Edit(
        BookReadContext,
        BookEntryId,
        Option<BookSourceLocation>,
        Option<char>,
    ),
}

pub(crate) enum Reply {
    Outline(Result<Arc<BookOutline>, BookError>),
    Content(Result<BookReadPage, BookError>),
    Issues(Result<BookIssuePage, BookError>),
    Edit(Result<BookView, BookError>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ImageSizeAction {
    Cycle,
    Grow,
    Shrink,
}

pub(crate) enum Effect {
    None,
    Read(Request),
    BeginEdit(BookView, char),
    Import,
    ReloadCatalog,
    LeaveFocus,
    Help,
    ShiftVolume(bool),
    SelectVolume(VolumeId),
    GoLibrary,
    GoExport,
    ImageSize(ImageSizeAction),
    Shutdown,
    Image(ImageSelection, ImageAction),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Mode {
    Tree,
    Entry(BookEntryId),
    Read(BookEntryId),
    Images(Option<BookEntryId>),
    Image(BookImageId),
    UnavailableImage(crate::image_viewer::CatalogImageKey),
    Uses(BookImageId),
    Issues,
    Issue(usize),
    More,
}

#[derive(Clone, Debug)]
struct Place {
    mode: Mode,
    cursor: usize,
    scroll: usize,
    tree_scroll: usize,
    page: u64,
    anchor: u64,
    issue_page: usize,
    tree: Option<BookEntryId>,
    tree_focus: bool,
    cover_focus: bool,
    more_entry: Option<BookEntryId>,
    source: Option<BookSourceLocation>,
    image_use: Option<BookImageUseId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct MenuTarget {
    context: BookReadContext,
    entry: BookEntryId,
    source: Option<BookSourceLocation>,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            mode: Mode::Tree,
            cursor: 0,
            scroll: 0,
            tree_scroll: 0,
            page: 0,
            anchor: 0,
            issue_page: 0,
            tree: None,
            tree_focus: true,
            cover_focus: false,
            more_entry: None,
            source: None,
            image_use: None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Action {
    Entry(BookEntryId),
    Read(BookEntryId, u64),
    Images(Option<BookEntryId>),
    Image(BookImageId),
    ImageUse(BookImageUseId),
    CatalogImage(crate::image_viewer::CatalogImageKey),
    Cover,
    NextImage,
    PreviousImage,
    Uses(BookImageId),
    Occurrence(BookImageUseId),
    Issues,
    Issue(usize),
    More,
    Edit(char),
    Back,
    Retry,
    Next,
    Previous,
    Import,
    #[cfg_attr(not(test), allow(dead_code))]
    Exit,
    #[cfg_attr(not(test), allow(dead_code))]
    Help,
    PreviousVolume,
    NextVolume,
    SelectVolume(VolumeId),
    GoLibrary,
    GoExport,
    ToggleChapters,
    ToggleChapterSearch,
    ClearChapterSearch,
    Select(usize),
    Activate(usize),
    ImageAction(ImageAction),
    CycleImageSize,
    GrowImageSize,
    ShrinkImageSize,
}

#[derive(Default)]
pub(crate) struct Browser {
    workspace: Option<BookWorkspace>,
    volume: Option<VolumeId>,
    pub outline: Option<Arc<BookOutline>>,
    image_catalog: Option<Arc<crate::image_viewer::ImageCatalog>>,
    image_catalog_error: Option<BookError>,
    page: Option<BookReadPage>,
    issues: Option<BookIssuePage>,
    place: Place,
    back: Vec<Place>,
    remembered: Vec<(BookReadContext, Place, Vec<Place>)>,
    expanded: HashSet<BookEntryId>,
    pending: Option<Request>,
    error: Option<BookError>,
    serial: u64,
    catalog_ready: bool,
    width: u16,
    area_width: u16,
    in_shell: bool,
    sidebar_full: bool,
    controls_focused: bool,
    overview_mode: bool,
    overview_chapters_expanded: bool,
    library_chapters_collapsed: bool,
    image_size: crate::theme::ImageSizePreset,
    chapter_query: String,
    chapter_search_active: bool,
    pub volume_count: usize,
    pub volumes: Vec<(VolumeId, String, bool)>,
    pub title: String,
    pub notice: String,
    pub status: String,
    pub cover_status: String,
    pub just_imported: bool,
    menu: Option<BookView>,
    menu_target: Option<MenuTarget>,
}

impl Browser {
    pub fn image_selection(&self) -> Option<ImageSelection> {
        let Mode::Image(image) = self.place.mode else {
            return None;
        };
        let context = self.context()?.clone();
        self.outline.as_ref()?.images.get(image.0)?;
        Some(ImageSelection {
            context,
            image,
            occurrence: self.place.image_use,
        })
    }

    pub(crate) fn set_image_catalog(&mut self, catalog: Arc<crate::image_viewer::ImageCatalog>) {
        if self.context() == Some(&catalog.context)
            && catalog
                .entries
                .iter()
                .enumerate()
                .all(|(index, entry)| entry.key.0 == index)
            && catalog
                .cover
                .is_none_or(|key| key.0 < catalog.entries.len())
        {
            self.image_catalog = Some(catalog);
            self.image_catalog_error = None;
        }
    }

    pub(crate) fn expects(&self, request: &Request) -> bool {
        self.pending.as_ref() == Some(request)
    }

    pub(crate) fn image_catalog_failed(&mut self, error: BookError) {
        self.image_catalog = None;
        self.image_catalog_error = None;
        self.image_catalog_error = Some(error);
    }

    fn image_count(&self) -> usize {
        self.image_catalog.as_ref().map_or_else(
            || {
                self.outline
                    .as_ref()
                    .map_or(0, |outline| outline.images.len())
            },
            |catalog| catalog.entries.len(),
        )
    }

    fn has_cover_control(&self) -> bool {
        self.image_catalog
            .as_ref()
            .and_then(|catalog| catalog.cover)
            .is_some()
    }

    pub(crate) fn searching(&self) -> bool {
        self.chapter_search_active
    }

    pub(crate) fn set_shell_context(&mut self, in_shell: bool, sidebar_full: bool) {
        self.in_shell = in_shell;
        self.sidebar_full = sidebar_full;
    }

    pub(crate) fn set_controls_focused(&mut self, focused: bool) {
        self.controls_focused = focused;
    }

    pub(crate) fn set_overview_mode(&mut self, overview: bool) {
        self.overview_mode = overview;
    }

    pub(crate) fn set_image_size(&mut self, size: crate::theme::ImageSizePreset) {
        self.image_size = size;
    }

    pub(crate) fn chapters_expanded(&self) -> bool {
        if self.chapter_search_active || !self.chapter_query.is_empty() {
            return true;
        }
        if self.overview_mode {
            self.overview_chapters_expanded
        } else {
            !self.library_chapters_collapsed
        }
    }

    pub(crate) fn selected_entry_index(&self) -> Option<usize> {
        self.place.tree.map(|id| id.0)
    }

    pub(crate) fn sidebar_outline(&self) -> Vec<(BookEntryId, String, u16, usize)> {
        let Some(outline) = &self.outline else {
            return Vec::new();
        };
        outline
            .entries
            .iter()
            .filter(|entry| entry.parent.is_none())
            .take(12)
            .map(|entry| {
                let title = if entry.title.trim().is_empty() {
                    format!("Chương {}", entry.id.0 + 1)
                } else {
                    entry.title.clone()
                };
                let issues = usize::from(
                    entry.role_status == BookEvidenceStatus::NeedsReview
                        || entry.boundary_status == BookEvidenceStatus::NeedsReview,
                );
                (entry.id, title, 0, issues)
            })
            .collect()
    }

    pub(crate) fn is_hero_root(&self) -> bool {
        self.viewer_frame().is_none() && matches!(self.place.mode, Mode::Tree | Mode::Entry(_))
    }

    pub(crate) fn is_viewer_active(&self) -> bool {
        self.viewer_frame().is_some()
    }

    pub(crate) fn open_image_viewer_if_ready(&mut self) -> Effect {
        if self.viewer_frame().is_some() {
            return Effect::None;
        }
        let Some(catalog) = &self.image_catalog else {
            return Effect::None;
        };
        let Some(first) = catalog
            .cover
            .or_else(|| catalog.entries.first().map(|entry| entry.key))
        else {
            return Effect::None;
        };
        self.action(Action::CatalogImage(first))
    }

    pub(crate) fn clear_viewer_mode(&mut self) {
        while self.viewer_frame().is_some() {
            if self.back.is_empty() {
                self.place.mode = Mode::Tree;
                break;
            }
            self.place = self.back.pop().unwrap_or_default();
        }
    }

    fn viewer_frame(&self) -> Option<crate::image_viewer::ViewerFrame> {
        let catalog = self
            .image_catalog
            .as_ref()
            .filter(|catalog| self.context() == Some(&catalog.context))?;
        let index = match self.place.mode {
            Mode::Image(image) => catalog
                .entries
                .iter()
                .position(|entry| entry.image == Some(image))?,
            Mode::UnavailableImage(key) => key.0,
            _ => return None,
        };
        let resource = catalog.entries.get(index)?.clone();
        let entries = catalog
            .entries
            .iter()
            .map(|entry| {
                let is_cover = catalog.cover == Some(entry.key);
                let label = if is_cover {
                    format!("Ảnh bìa ({})", entry.name)
                } else {
                    entry.name.clone()
                };
                (entry.key, label, is_cover)
            })
            .collect();
        let mut status = self
            .cover_status
            .replace("Bìa:", "Ảnh:")
            .replace("ảnh bìa", "ảnh");
        if status.contains("không hợp lệ hoặc đã thay đổi") {
            status.push_str(" Kiểm tra nguồn và quyền đọc ảnh.");
        }
        Some(crate::image_viewer::ViewerFrame {
            index,
            total: catalog.entries.len(),
            resource,
            entries,
            occurrence: self.place.image_use,
            status,
            notice: self.status.clone(),
            title: self.title.clone(),
            image_size: self.image_size,
        })
    }

    pub(crate) fn image_resolution(&self) -> Option<crate::BookCoverResolution> {
        let frame = self.viewer_frame()?;
        Some(frame.resource.resolution(self.context()?))
    }

    pub(crate) fn image_viewport_in_shell(
        &self,
        main_area: ratatui::layout::Rect,
        sidebar_full: bool,
    ) -> Option<crate::cover_images::ViewportRect> {
        if self.viewer_frame().is_some() {
            crate::image_viewer::shell_viewport_with(main_area, self.image_size)
        } else {
            render::shell_cover_viewport_with(
                main_area,
                self.context().is_some(),
                self.place.mode,
                self.volumes.len(),
                sidebar_full,
                self.chapters_expanded(),
                self.image_size,
                self.place.cover_focus && self.controls_focused,
            )
        }
    }

    #[cfg(test)]
    pub(crate) fn image_viewport(
        &self,
        area: ratatui::layout::Rect,
    ) -> Option<crate::cover_images::ViewportRect> {
        if self.viewer_frame().is_some() {
            crate::image_viewer::viewport(area)
        } else {
            render::cover_viewport(area, self.context().is_some(), self.place.mode)
        }
    }

    fn remember(&mut self) {
        if let Some(context) = self.context().cloned() {
            self.remembered.retain(|(key, _, _)| key != &context);
            if self.remembered.len() == 128 {
                self.remembered.remove(0);
            }
            self.remembered
                .push((context, self.place.clone(), self.back.clone()));
        }
    }

    pub fn workspace(&mut self, workspace: BookWorkspace) {
        self.remember();
        self.workspace = Some(workspace);
        self.volume = None;
        self.outline = None;
        self.image_catalog = None;
        self.image_catalog_error = None;
        self.page = None;
        self.issues = None;
        self.menu = None;
        self.menu_target = None;
        self.place = Place::default();
        self.back.clear();
        self.expanded.clear();
        self.pending = None;
        self.error = None;
        self.catalog_ready = false;
        self.notice.clear();
        self.status.clear();
        self.just_imported = false;
        self.title.clear();
        self.chapter_query.clear();
        self.chapter_search_active = false;
    }

    pub fn catalog_ready(&mut self) {
        self.catalog_ready = true;
    }
    pub fn catalog_loaded(&self) -> bool {
        self.catalog_ready
    }
    pub fn catalog_error(&mut self, error: BookError) {
        self.error = Some(error);
    }

    pub fn select(
        &mut self,
        workspace: &BookWorkspace,
        volume: VolumeId,
        title: String,
        imported: bool,
    ) -> Effect {
        self.remember();
        self.workspace = Some(workspace.clone());
        self.volume = Some(volume.clone());
        self.title = title;
        self.notice.clear();
        self.just_imported = imported;
        self.place = Place::default();
        self.back.clear();
        self.expanded.clear();
        self.outline = None;
        self.image_catalog = None;
        self.image_catalog_error = None;
        self.page = None;
        self.issues = None;
        self.menu = None;
        self.menu_target = None;
        self.chapter_query.clear();
        self.chapter_search_active = false;
        self.request(RequestKind::Outline(volume))
    }

    pub(crate) fn context(&self) -> Option<&BookReadContext> {
        self.outline.as_ref()?.context.as_ref()
    }

    pub(crate) fn effective_mode(&self, area_width: u16) -> Mode {
        if area_width >= 120 && self.place.mode == Mode::Tree {
            self.place.tree.map_or(Mode::Tree, Mode::Entry)
        } else {
            self.place.mode
        }
    }

    fn request(&mut self, kind: RequestKind) -> Effect {
        self.serial = self.serial.wrapping_add(1);
        let request = Request {
            serial: self.serial,
            kind: kind.clone(),
        };
        self.pending = Some(request.clone());
        self.error = None;
        Effect::Read(request)
    }

    pub fn accept(&mut self, request: &Request, reply: Reply) -> Effect {
        if self.pending.as_ref() != Some(request) {
            return Effect::None;
        }
        self.pending = None;
        let result = match (request.kind.clone(), reply) {
            (RequestKind::Outline(volume), Reply::Outline(result))
                if self.volume.as_ref() == Some(&volume) =>
            {
                result.and_then(|outline| {
                    if let Some(context) = &outline.context
                        && (context.volume != volume
                            || self.workspace.as_ref() != Some(&context.workspace))
                    {
                        return Err(BookError::Stale);
                    }
                    self.place.tree = outline.entries.first().map(|entry| entry.id);
                    if let Some(context) = &outline.context
                        && let Some((_, place, back)) = self
                            .remembered
                            .iter()
                            .rev()
                            .find(|(key, _, _)| key == context)
                    {
                        self.place = place.clone();
                        self.back = back.clone();
                    }
                    self.outline = Some(outline);
                    self.reveal_tree();
                    Ok(())
                })
            }
            (RequestKind::Content(context, entry, start), Reply::Content(result)) => result
                .and_then(|page| {
                    if self.context() != Some(&context)
                        || page.context != context
                        || page.entry != entry
                        || page.start != start
                    {
                        return Err(BookError::Stale);
                    }
                    self.page = Some(page);
                    self.width = 0;
                    Ok(())
                }),
            (RequestKind::Issues(context, start), Reply::Issues(result)) => {
                result.and_then(|page| {
                    if self.context() != Some(&context)
                        || page.context != context
                        || page.start != start
                    {
                        return Err(BookError::Stale);
                    }
                    self.issues = Some(page);
                    Ok(())
                })
            }
            (RequestKind::Edit(context, entry, source, key), Reply::Edit(result)) => {
                return match result {
                    Ok(view)
                        if self.context() == Some(&context)
                            && view.version.as_ref() == Some(&context.version) =>
                    {
                        if let Some(key) = key {
                            if content::edit_allowed(&view, key) {
                                Effect::BeginEdit(view, key)
                            } else {
                                Effect::None
                            }
                        } else {
                            let target = MenuTarget {
                                context: context.clone(),
                                entry,
                                source: source.clone(),
                            };
                            if self.place.mode != Mode::More
                                || self.current_menu_target().as_ref() != Some(&target)
                            {
                                self.error = Some(BookError::Stale);
                                Effect::None
                            } else {
                                self.menu = Some(view);
                                self.menu_target = Some(target);
                                Effect::None
                            }
                        }
                    }
                    Ok(_) => {
                        self.error = Some(BookError::Stale);
                        Effect::None
                    }
                    Err(error) => {
                        self.error = Some(error);
                        Effect::None
                    }
                };
            }
            _ => Err(BookError::Stale),
        };
        if let Err(error) = result {
            self.error = Some(error);
            return Effect::None;
        }
        self.ensure_data()
    }

    fn ensure_data(&mut self) -> Effect {
        let Some(context) = self.context().cloned() else {
            return Effect::None;
        };
        match self.place.mode {
            Mode::More if !self.menu_matches_target() => {
                self.menu = None;
                self.menu_target = None;
                let Some(target) = self.current_menu_target() else {
                    return Effect::None;
                };
                let kind = RequestKind::Edit(target.context, target.entry, target.source, None);
                if self
                    .pending
                    .as_ref()
                    .is_some_and(|pending| pending.kind == kind)
                {
                    Effect::None
                } else {
                    self.request(kind)
                }
            }
            Mode::Read(entry)
                if self.page.as_ref().is_none_or(|page| {
                    page.context != context || page.entry != entry || page.start != self.place.page
                }) =>
            {
                self.request(RequestKind::Content(context, entry, self.place.page))
            }
            Mode::Issues | Mode::Issue(_)
                if self.issues.as_ref().is_none_or(|page| {
                    page.context != context || page.start != self.place.issue_page
                }) =>
            {
                self.request(RequestKind::Issues(context, self.place.issue_page))
            }
            _ => Effect::None,
        }
    }

    fn push(&mut self, mode: Mode) {
        if self.back.len() == 64 {
            self.back.remove(0);
        }
        self.back.push(self.place.clone());
        self.pending = None;
        self.error = None;
        self.place.mode = mode;
        self.place.cursor = 0;
        self.place.scroll = 0;
        self.place.tree_focus = mode == Mode::Tree;
        self.place.cover_focus = false;
        self.place.more_entry = None;
    }

    fn reveal_tree(&mut self) {
        let Some(outline) = &self.outline else {
            return;
        };
        let mut selected = self.place.tree;
        for _ in 0..outline.entries.len() {
            let Some(parent) = selected
                .and_then(|id| outline.entries.get(id.0))
                .and_then(|entry| entry.parent)
            else {
                break;
            };
            self.expanded.insert(parent);
            selected = Some(parent);
        }
    }

    fn current_menu_target(&self) -> Option<MenuTarget> {
        Some(MenuTarget {
            context: self.context()?.clone(),
            entry: self.place.more_entry?,
            source: self.place.source.clone(),
        })
    }

    fn menu_matches_target(&self) -> bool {
        self.menu.is_some() && self.menu_target.as_ref() == self.current_menu_target().as_ref()
    }

    fn entry(&self) -> Option<BookEntryId> {
        if self.place.mode == Mode::More {
            return self.place.more_entry;
        }
        if self.place.tree_focus {
            return self.place.tree;
        }
        match self.place.mode {
            Mode::Entry(entry) | Mode::Read(entry) | Mode::Images(Some(entry)) => Some(entry),
            _ => self.place.tree,
        }
    }

    pub fn action(&mut self, action: Action) -> Effect {
        if self.context().is_none()
            && !matches!(
                action,
                Action::Import
                    | Action::Exit
                    | Action::Help
                    | Action::PreviousVolume
                    | Action::NextVolume
                    | Action::SelectVolume(_)
                    | Action::GoLibrary
                    | Action::GoExport
                    | Action::ToggleChapters
                    | Action::ToggleChapterSearch
                    | Action::ClearChapterSearch
                    | Action::Retry
                    | Action::Back
                    | Action::Select(_)
                    | Action::Activate(_)
            )
        {
            return Effect::None;
        }
        match action {
            Action::ImageAction(action) => {
                return self
                    .image_selection()
                    .map_or(Effect::None, |selection| Effect::Image(selection, action));
            }
            Action::Import => return Effect::Import,
            Action::Exit => return Effect::Shutdown,
            Action::Help => return Effect::Help,
            Action::PreviousVolume => return Effect::ShiftVolume(false),
            Action::NextVolume => return Effect::ShiftVolume(true),
            Action::SelectVolume(volume) => return Effect::SelectVolume(volume),
            Action::GoLibrary => return Effect::GoLibrary,
            Action::GoExport => return Effect::GoExport,
            Action::CycleImageSize => return Effect::ImageSize(ImageSizeAction::Cycle),
            Action::GrowImageSize => return Effect::ImageSize(ImageSizeAction::Grow),
            Action::ShrinkImageSize => return Effect::ImageSize(ImageSizeAction::Shrink),
            Action::ToggleChapters => {
                if self.chapter_search_active || !self.chapter_query.is_empty() {
                    self.action(Action::ClearChapterSearch);
                    self.overview_chapters_expanded = false;
                    self.library_chapters_collapsed = true;
                    return Effect::None;
                }
                if self.overview_mode {
                    self.overview_chapters_expanded = !self.overview_chapters_expanded;
                } else {
                    self.library_chapters_collapsed = !self.library_chapters_collapsed;
                }
                return Effect::None;
            }
            Action::ToggleChapterSearch => {
                self.place.cover_focus = false;
                self.overview_chapters_expanded = true;
                self.library_chapters_collapsed = false;
                self.chapter_search_active = !self.chapter_search_active;
                if !self.chapter_search_active && !self.chapter_query.is_empty() {
                    // Keep existing filter until explicitly cleared.
                }
                return Effect::None;
            }
            Action::ClearChapterSearch => {
                self.chapter_search_active = false;
                self.chapter_query.clear();
                self.place.tree_scroll = 0;
                self.place.cursor = 0;
                if let Some(first) = content::tree(self).first().copied() {
                    self.place.tree = Some(first);
                }
                return Effect::None;
            }
            Action::Retry => {
                self.remember();
                self.pending = None;
                self.error = None;
                self.outline = None;
                self.image_catalog = None;
                self.image_catalog_error = None;
                self.page = None;
                self.issues = None;
                self.catalog_ready = false;
                return Effect::ReloadCatalog;
            }
            Action::Entry(entry) => {
                self.place.cover_focus = false;
                self.place.tree = Some(entry);
                self.expanded.insert(entry);
                self.push(Mode::Entry(entry));
            }
            Action::Read(entry, offset) => {
                self.chapter_search_active = false;
                if self.in_shell && matches!(self.place.mode, Mode::Tree | Mode::Entry(_)) {
                    self.place.cover_focus = false;
                    self.place.tree = Some(entry);
                    self.expanded.insert(entry);
                }
                self.push(Mode::Read(entry));
                self.place.tree = Some(entry);
                self.place.page = offset;
                self.place.anchor = offset;
            }
            Action::Images(entry) => self.push(Mode::Images(entry)),
            Action::Cover => {
                if let Some(key) = self
                    .image_catalog
                    .as_ref()
                    .and_then(|catalog| catalog.cover)
                {
                    self.place.cover_focus = true;
                    self.place.tree_focus = false;
                    return self.action(Action::CatalogImage(key));
                }
            }
            Action::CatalogImage(key) => {
                if let Some(resource) = self
                    .image_catalog
                    .as_ref()
                    .and_then(|catalog| catalog.entries.get(key.0))
                    .filter(|item| item.key == key)
                {
                    let mode = resource
                        .image
                        .map_or(Mode::UnavailableImage(key), Mode::Image);
                    self.push(mode);
                    self.place.image_use = None;
                }
            }
            Action::NextImage | Action::PreviousImage => {
                if let Some(frame) = self.viewer_frame() {
                    let next = if matches!(action, Action::NextImage) {
                        frame
                            .index
                            .saturating_add(1)
                            .min(frame.total.saturating_sub(1))
                    } else {
                        frame.index.saturating_sub(1)
                    };
                    if next != frame.index {
                        let resource = &self
                            .image_catalog
                            .as_ref()
                            .expect("viewer has catalog")
                            .entries[next];
                        self.place.mode = resource
                            .image
                            .map_or(Mode::UnavailableImage(resource.key), Mode::Image);
                        self.place.image_use = None;
                    }
                }
            }
            Action::Image(image) => {
                self.push(Mode::Image(image));
                self.place.image_use = None;
            }
            Action::ImageUse(id) => {
                if let Some(image) = self
                    .outline
                    .as_ref()
                    .and_then(|outline| outline.occurrences.get(id.0))
                    .and_then(|usage| usage.image)
                {
                    self.push(Mode::Image(image));
                    self.place.image_use = Some(id);
                }
            }
            Action::Uses(image) => self.push(Mode::Uses(image)),
            Action::Occurrence(id) => {
                if let Some(usage) = self
                    .outline
                    .as_ref()
                    .and_then(|outline| outline.occurrences.get(id.0))
                    && let (Some(entry), Some(offset)) = (usage.entry, usage.entry_offset)
                {
                    return self.action(Action::Read(entry, offset));
                }
                self.notice =
                    "Vị trí này chưa gắn được vào một chương; xem thông tin nguồn của ảnh.".into();
            }
            Action::Issues => {
                self.push(Mode::Issues);
                self.place.issue_page = 0;
            }
            Action::Issue(index) => self.push(Mode::Issue(index)),
            Action::More => {
                let context = self.context().cloned();
                let entry = self.entry();
                let source = self.selected_source();
                self.menu = None;
                self.menu_target = None;
                self.push(Mode::More);
                self.place.more_entry = entry;
                self.place.source = source.clone();
                if let (Some(context), Some(entry)) = (context, entry) {
                    return self.request(RequestKind::Edit(context, entry, source, None));
                }
            }
            Action::Edit(key) => {
                if self.place.mode == Mode::More {
                    if self.menu_matches_target() {
                        let view = self.menu.as_ref().expect("matching target has a menu");
                        return if content::edit_allowed(view, key) {
                            Effect::BeginEdit(view.clone(), key)
                        } else {
                            Effect::None
                        };
                    }
                    return self.ensure_data();
                }
                if let (Some(context), Some(entry)) = (self.context().cloned(), self.entry()) {
                    let source = self.selected_source();
                    return self.request(RequestKind::Edit(context, entry, source, Some(key)));
                }
            }
            Action::Back => {
                if self.place.mode == Mode::Tree && self.back.is_empty() {
                    return Effect::LeaveFocus;
                }
                self.pending = None;
                self.error = None;
                self.notice.clear();
                self.place = self.back.pop().unwrap_or_default();
            }
            Action::Next => match self.place.mode {
                Mode::Read(_) => {
                    if let Some(next) = self.page.as_ref().and_then(|page| page.next) {
                        self.push(self.place.mode);
                        self.place.page = next;
                        self.place.anchor = next;
                    }
                }
                Mode::Issues => {
                    if let Some(next) = self.issues.as_ref().and_then(|page| page.next) {
                        self.place.issue_page = next;
                        self.place.cursor = 0;
                        self.place.scroll = 0;
                    }
                }
                _ => {}
            },
            Action::Previous => match self.place.mode {
                Mode::Read(entry) if self.place.page > 0 => {
                    self.pending = None;
                    self.error = None;
                    if self.back.last().is_some_and(|previous| {
                        previous.mode == Mode::Read(entry) && previous.page < self.place.page
                    }) {
                        self.place = self.back.pop().expect("the previous source page exists");
                    } else {
                        self.place.page = 0;
                        self.place.anchor = 0;
                        self.place.cursor = 0;
                        self.place.scroll = 0;
                    }
                }
                Mode::Issues => {
                    self.place.issue_page = self.place.issue_page.saturating_sub(100);
                    self.place.cursor = 0;
                    self.place.scroll = 0;
                }
                _ => {}
            },
            Action::Select(index) | Action::Activate(index) => {
                let mode = self.effective_mode(self.area_width);
                let rows = content::rows(self, self.width.max(1), mode);
                let Some(row) = rows.get(index) else {
                    return Effect::None;
                };
                self.place.cover_focus = false;
                self.place.tree_focus = false;
                self.place.cursor = index;
                if matches!(mode, Mode::Read(_)) {
                    self.place.anchor = row.unit;
                }
                if matches!(action, Action::Activate(_))
                    && let Some(action) = row.action.clone()
                {
                    return self.action(action);
                }
            }
        }
        self.reveal_tree();
        self.ensure_data()
    }

    fn selected_source(&self) -> Option<BookSourceLocation> {
        if self.place.mode == Mode::More {
            return self.place.source.clone();
        }
        if matches!(self.place.mode, Mode::Read(_)) && !self.place.tree_focus {
            return content::source_at_anchor(self).or_else(|| {
                content::rows(self, self.width.max(1), self.place.mode)
                    .get(self.place.cursor)
                    .and_then(|row| row.source.clone())
            });
        }
        None
    }

    pub fn fallback_body(&self) -> String {
        let mut text = format!("{}\n{}", self.title, self.notice);
        if let Some(outline) = &self.outline {
            text.push_str(&format!(
                "\n{} chương chính · {} ảnh · {} ghi nhận cần xem lại",
                outline.main_chapters,
                outline.images.len(),
                outline.issue_records
            ));
            for entry in outline
                .entries
                .iter()
                .filter(|entry| entry.parent.is_none())
                .take(12)
            {
                text.push_str(&format!("\n{}", entry.title));
            }
        }
        text
    }
}
