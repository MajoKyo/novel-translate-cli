//! Real EPUB/import/storage lookups with an offline operating-system adapter.
#[allow(dead_code, unused_imports)]
#[path = "../src/epub_dialog.rs"]
mod epub_dialog;
#[path = "../src/book_reading/fixtures.rs"]
mod fixtures;
#[allow(dead_code)]
#[path = "../src/import_commands.rs"]
mod import_commands;
#[allow(dead_code)]
#[path = "../src/import_service.rs"]
mod import_service;
#[allow(dead_code)]
#[path = "support/epub.rs"]
mod zip_fixture;

use novel_translate::book_reading::BookReader;
use novel_translate::image_actions::{ImagePlatform, SaveDestination, execute};
use nt_application::workspace::create_workspace;
use nt_storage::SqliteWorkspaceRepository;
use nt_tui::book_reading::{BookImageId, BookImageUseId, BookOutline};
use nt_tui::image_actions::{
    ImageAction, ImageActionError as Error, ImageOutcome, ImageRequest, ImageSelection,
    OperationLease,
};
use nt_tui::{BookWorkspace, VolumeCommands};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "nt-image-service-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("test-owned image workspace must be cleaned");
    }
}

struct Fixture {
    // Readers close before the task-owned directory cleanup runs on Windows.
    reader: BookReader,
    service: import_service::ImportService,
    workspace: BookWorkspace,
    outline: Arc<BookOutline>,
    source: PathBuf,
    temp: Temp,
}
impl Fixture {
    fn new(version: u8) -> Self {
        let temp = Temp::new();
        let root = temp.0.join("Bộ thử 日本語");
        let metadata = create_workspace(&SqliteWorkspaceRepository, &root).unwrap();
        let mut workspace = BookWorkspace {
            path: root,
            series: metadata.series.id,
            generation: metadata.current_generation,
        };
        let source = temp.0.join("tập nguồn.epub");
        fs::write(&source, fixtures::book(version, false, false)).unwrap();
        let service = import_service::ImportService::default();
        let publication = service.import_epub(&workspace, &source).unwrap();
        workspace.generation = publication.generation;
        let reader = BookReader::default();
        let outline = reader.outline(&workspace, &publication.volume).unwrap();
        Self {
            reader,
            service,
            workspace,
            outline,
            source,
            temp,
        }
    }
    fn request(&self, image: BookImageId, action: ImageAction) -> ImageRequest {
        ImageRequest {
            serial: 1,
            selection: ImageSelection {
                context: self.outline.context.clone().unwrap(),
                image,
                occurrence: None,
            },
            action,
            lease: OperationLease::default(),
        }
    }
    fn source_path(&self, image: BookImageId) -> PathBuf {
        self.workspace.path.join(
            self.outline.images[image.0]
                .source_relative_path
                .as_ref()
                .unwrap(),
        )
    }
}

type Choose = Box<dyn FnOnce(&str) -> Result<Option<SaveDestination>, Error> + Send>;
#[derive(Default)]
struct Platform {
    revealed: Mutex<Vec<PathBuf>>,
    names: Mutex<Vec<String>>,
    choice: Mutex<Option<Choose>>,
    reveal_error: Option<Error>,
}
impl Platform {
    fn choosing(
        run: impl FnOnce(&str) -> Result<Option<SaveDestination>, Error> + Send + 'static,
    ) -> Self {
        Self {
            choice: Mutex::new(Some(Box::new(run))),
            ..Self::default()
        }
    }
}
impl ImagePlatform for Platform {
    fn reveal(&self, path: &Path) -> Result<(), Error> {
        if let Some(error) = self.reveal_error {
            return Err(error);
        }
        self.revealed.lock().unwrap().push(path.to_path_buf());
        Ok(())
    }
    fn choose_save(&self, name: &str) -> Result<Option<SaveDestination>, Error> {
        self.names.lock().unwrap().push(name.into());
        self.choice.lock().unwrap().take().unwrap()(name)
    }
}

#[test]
fn epub2_and_3_equal_basenames_reveal_distinct_verified_source_paths_and_copy_exact_bytes() {
    for version in [2, 3] {
        let fixture = Fixture::new(version);
        let before: Vec<_> = fixture
            .outline
            .images
            .iter()
            .map(|image| {
                (
                    image.canonical_path.clone(),
                    fs::read(fixture.source_path(image.id)).unwrap(),
                )
            })
            .collect();
        let platform = Platform::default();
        let mut copies = Vec::new();
        for suffix in ["Images/A/same.png", "Images/B/same.png"] {
            let image = fixture
                .outline
                .images
                .iter()
                .find(|image| image.canonical_path.ends_with(suffix))
                .unwrap();
            let request = fixture.request(image.id, ImageAction::Reveal);
            assert_eq!(
                execute(&fixture.reader, &platform, &request),
                Ok(ImageOutcome::Opened)
            );
            let source = fs::canonicalize(fixture.source_path(image.id)).unwrap();
            assert_eq!(
                fs::canonicalize(platform.revealed.lock().unwrap().last().unwrap()).unwrap(),
                source
            );
            let folder = fixture
                .temp
                .0
                .join(format!("bản sao {} 日本語", image.id.0));
            fs::create_dir(&folder).unwrap();
            let copy = folder.join("same.png");
            let destination = copy.clone();
            let chooser = Platform::choosing(move |name| {
                assert_eq!(name, "same.png");
                Ok(Some(SaveDestination::new_file(destination)))
            });
            let request = fixture.request(image.id, ImageAction::SaveCopy);
            assert!(matches!(
                execute(&fixture.reader, &chooser, &request),
                Ok(ImageOutcome::Saved(_))
            ));
            let bytes = fs::read(copy).unwrap();
            assert_eq!(bytes, fs::read(source).unwrap());
            copies.push(bytes);
        }
        assert_ne!(
            copies[0], copies[1],
            "same basename must not select the same image"
        );
        assert_eq!(platform.revealed.lock().unwrap().len(), 2);
        let reopened = BookReader::default()
            .outline(
                &fixture.workspace,
                &fixture.outline.context.as_ref().unwrap().volume,
            )
            .unwrap();
        assert_eq!(reopened.context, fixture.outline.context);
        assert_eq!(
            reopened
                .entries
                .iter()
                .map(|entry| &entry.title)
                .collect::<Vec<_>>(),
            fixture
                .outline
                .entries
                .iter()
                .map(|entry| &entry.title)
                .collect::<Vec<_>>()
        );
        for (path, bytes) in before {
            assert_eq!(
                fs::read(
                    fixture.workspace.path.join(
                        reopened
                            .images
                            .iter()
                            .find(|image| image.canonical_path == path)
                            .unwrap()
                            .source_relative_path
                            .as_ref()
                            .unwrap()
                    )
                )
                .unwrap(),
                bytes
            );
        }
    }
}

#[test]
fn cancelled_or_failed_chooser_and_explorer_do_not_report_success_or_create_outputs() {
    let fixture = Fixture::new(3);
    let request = fixture.request(BookImageId(0), ImageAction::SaveCopy);
    assert_eq!(
        execute(&fixture.reader, &Platform::choosing(|_| Ok(None)), &request),
        Ok(ImageOutcome::Cancelled)
    );
    for error in [Error::PermissionDenied, Error::Unavailable] {
        let request = fixture.request(BookImageId(0), ImageAction::SaveCopy);
        assert_eq!(
            execute(
                &fixture.reader,
                &Platform::choosing(move |_| Err(error)),
                &request
            ),
            Err(error)
        );
        let request = fixture.request(BookImageId(0), ImageAction::Reveal);
        assert_eq!(
            execute(
                &fixture.reader,
                &Platform {
                    reveal_error: Some(error),
                    ..Platform::default()
                },
                &request
            ),
            Err(error)
        );
    }
}

#[test]
fn stale_full_version_resource_and_occurrence_are_rejected_before_any_os_request() {
    let fixture = Fixture::new(3);
    for change in 0..6 {
        let mut request = fixture.request(BookImageId(0), ImageAction::Reveal);
        match change {
            0 => request.selection.context.version.epub_sha256 = [0; 32],
            1 => request.selection.context.version.parser_version = "wrong".into(),
            2 => request.selection.context.version.mapping_version = [0; 32],
            3 => request.selection.image = BookImageId(usize::MAX),
            4 => request.selection.occurrence = Some(BookImageUseId(usize::MAX)),
            _ => {
                let occurrence = fixture
                    .outline
                    .occurrences
                    .iter()
                    .find(|usage| usage.image != Some(BookImageId(0)))
                    .unwrap();
                request.selection.occurrence = Some(occurrence.id);
            }
        }
        let platform = Platform::default();
        assert_eq!(
            execute(&fixture.reader, &platform, &request),
            Err(if change < 3 {
                Error::Stale
            } else {
                Error::InvalidSource
            })
        );
        assert!(platform.revealed.lock().unwrap().is_empty());
    }
}

#[test]
fn missing_and_corrupt_snapshot_image_are_not_repaired_or_revealed_from_object_fallback() {
    for corrupt in [false, true] {
        let fixture = Fixture::new(3);
        let source = fixture.source_path(BookImageId(0));
        if corrupt {
            fs::write(&source, b"wrong source bytes").unwrap();
        } else {
            fs::remove_file(&source).unwrap();
        }
        let platform = Platform::default();
        assert_eq!(
            execute(
                &fixture.reader,
                &platform,
                &fixture.request(BookImageId(0), ImageAction::Reveal)
            ),
            Err(Error::InvalidSource)
        );
        assert!(platform.revealed.lock().unwrap().is_empty());
        if corrupt {
            assert_eq!(fs::read(source).unwrap(), b"wrong source bytes");
        } else {
            assert!(!source.exists());
        }
    }
}

#[test]
fn context_cancel_during_chooser_preserves_old_target_and_no_copy_is_published() {
    let fixture = Fixture::new(3);
    let path = fixture.temp.0.join("old.png");
    fs::write(&path, b"old destination").unwrap();
    let request = fixture.request(BookImageId(0), ImageAction::SaveCopy);
    let lease = request.lease.clone();
    let destination = path.clone();
    let platform = Platform::choosing(move |_| {
        let choice = SaveDestination::confirmed_replacement(destination)?;
        lease.cancel(); // UI selection change invalidates the outstanding chooser.
        Ok(Some(choice))
    });
    assert_eq!(
        execute(&fixture.reader, &platform, &request),
        Err(Error::Cancelled)
    );
    assert_eq!(fs::read(path).unwrap(), b"old destination");
}

#[test]
fn actual_new_generation_during_chooser_rejects_the_old_snapshot_without_saving() {
    let fixture = Fixture::new(3);
    let path = fixture.temp.0.join("copy.png");
    let destination = path.clone();
    let workspace = fixture.workspace.clone();
    let epub = fixture.source.clone();
    let platform = Platform::choosing(move |_| {
        let change = import_service::ImportService::default()
            .import_epub(&workspace, &epub)
            .unwrap();
        assert_ne!(change.generation, workspace.generation);
        Ok(Some(SaveDestination::new_file(destination)))
    });
    assert_eq!(
        execute(
            &fixture.reader,
            &platform,
            &fixture.request(BookImageId(0), ImageAction::SaveCopy)
        ),
        Err(Error::Stale)
    );
    assert!(!path.exists());
    assert!(fixture.service.has_book_browser());
}
