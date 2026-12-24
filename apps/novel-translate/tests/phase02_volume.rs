#![cfg(any(windows, target_os = "linux"))]

#[path = "support/epub.rs"]
mod epub;

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Barrier;
use std::sync::atomic::{AtomicUsize, Ordering};

use novel_translate::import_workflow::{
    ImportFlowError, ImportTarget, Publication, prepare_registered_import, read_saved_volume,
};
use nt_application::volume_import::{
    GenerationCommitError, GenerationId, ImportWriteError, VolumeId, source_scope::ScopeMode,
};
use nt_application::workspace::{WorkspaceRepository, create_workspace};
use nt_storage::{SqliteVolumeImportReader, SqliteWorkspaceRepository};
use rusqlite::Connection;
use serde_json::Value;

const V1: &str = "11111111111111111111111111111111";
const V2: &str = "22222222222222222222222222222222";
const BAD: &str = "33333333333333333333333333333333";

struct Fixture {
    root: PathBuf,
    workspace: PathBuf,
    epub: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "nt-p02-t12-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let workspace = root.join("Workspace 日本語");
        create_workspace(&SqliteWorkspaceRepository, &workspace).unwrap();
        let epub = root.join("巻 01.epub");
        fs::write(&epub, epub::book(3, epub::CHAPTER)).unwrap();
        Self {
            root,
            workspace,
            epub,
        }
    }

    fn cli(&self, args: &[&OsStr]) -> (i32, Value, Output) {
        let output = Command::new(env!("CARGO_BIN_EXE_novel-translate-cli"))
            .args(args)
            .current_dir(&self.root)
            .stdin(Stdio::null())
            .env("HOME", &self.root)
            .env("LOCALAPPDATA", &self.root)
            .env("APPDATA", &self.root)
            .env("TEMP", &self.root)
            .env("TMP", &self.root)
            .output()
            .unwrap();
        let code = output.status.code().unwrap();
        let stdout = std::str::from_utf8(&output.stdout).unwrap();
        let stderr = std::str::from_utf8(&output.stderr).unwrap();
        assert_eq!(stdout.lines().count(), 1, "{stdout}\n{stderr}");
        for stream in [stdout, stderr] {
            assert!(!stream.contains(&*self.root.to_string_lossy()));
            assert!(!stream.contains("巻 01"));
        }
        let value: Value = serde_json::from_str(stdout).unwrap();
        assert_eq!(value.as_object().unwrap().len(), 8);
        assert_eq!(value["schema_version"], 1);
        assert!(value["task_id"].is_null());
        (code, value, output)
    }

    fn import(&self, path: &Path, volume: &str) -> (i32, Value, Output) {
        self.cli(&[
            OsStr::new("--workspace"),
            self.workspace.as_os_str(),
            OsStr::new("import"),
            path.as_os_str(),
            OsStr::new("--volume"),
            OsStr::new(volume),
            OsStr::new("--json"),
            OsStr::new("--non-interactive"),
        ])
    }

    fn version(&self) -> (String, i64) {
        let db = Connection::open(self.workspace.join("series.sqlite3")).unwrap();
        db.query_row(
            "SELECT generation_id, (SELECT count(*) FROM volumes) FROM current_generation",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn cli_registers_two_ids_and_scope_survives_reopen_without_changing_the_other_volume() {
    let fx = Fixture::new();
    for volume in [V1, V2] {
        let (exit, json, _) = fx.import(&fx.epub, volume);
        assert!(
            matches!(exit, 0 | 4) && json["result"]["published"] == true,
            "{json}"
        );
        assert_eq!(json["result"]["content_mode"], "all-text");
        assert_eq!(json["result"]["volume_id"], volume);
        assert!(
            json["result"]["epub_sha256"]
                .as_str()
                .is_some_and(|hash| hash.len() == 64)
        );
    }
    assert_eq!(fx.version().1, 2);
    let (code, result, _) = fx.cli(&[
        OsStr::new("scope"),
        OsStr::new("set"),
        OsStr::new("--content"),
        OsStr::new("story"),
        OsStr::new("--volume"),
        OsStr::new(V1),
        OsStr::new("--workspace"),
        fx.workspace.as_os_str(),
        OsStr::new("--json"),
    ]);
    assert_eq!(code, 4, "{result}");
    assert_eq!(result["state"], "awaiting_approval");
    assert_eq!(result["result"]["published"], true);
    assert_eq!(result["result"]["content_mode"], "story");
    assert!(
        !result["result"]["review_pending"]
            .as_object()
            .unwrap()
            .is_empty()
    );

    let meta = SqliteWorkspaceRepository.open(&fx.workspace).unwrap();
    let mut reader = SqliteVolumeImportReader::open(&fx.workspace).unwrap();
    let snapshot = reader.begin_snapshot().unwrap();
    let listed = snapshot.volumes().unwrap();
    assert_eq!(listed.len(), 2);
    assert!(
        listed
            .iter()
            .all(|volume| volume.display_title.as_deref() == Some("Codec test"))
    );
    for (raw, mode) in [(V1, ScopeMode::Story), (V2, ScopeMode::AllText)] {
        let id = VolumeId::parse(raw).unwrap();
        let opened = read_saved_volume(&fx.workspace, &meta.series.id, &id, None).unwrap();
        assert_eq!(opened.version.state.mode(), mode);
        assert!(!opened.record.unwrap().mapping.volume.main_flow.is_empty());
    }
    snapshot.finish().unwrap();
    let g0 = reader
        .begin_generation_snapshot(&GenerationId::parse("g0").unwrap())
        .unwrap();
    assert!(g0.volumes().unwrap().is_empty());
    for raw in [V1, V2] {
        let id = VolumeId::parse(raw).unwrap();
        assert!(matches!(
            g0.volume(&id),
            Err(ImportWriteError::InvalidVolume)
        ));
        assert!(matches!(
            g0.open_payload(&id),
            Err(ImportWriteError::InvalidVolume)
        ));
    }
}

#[test]
fn invalid_arguments_and_sources_never_create_a_volume_or_publish_a_generation() {
    let fx = Fixture::new();
    let invalid_file = fx.root.join("private malformed.epub");
    fs::write(&invalid_file, b"not a zip").unwrap();
    let before = fx.version();
    let (invalid_id, invalid_json, _) = fx.import(&fx.epub, "secret_bad_id");
    assert_eq!(invalid_id, 2);
    assert_eq!(invalid_json["command"], "import");
    assert_eq!(invalid_json["state"], "failed");
    assert!(invalid_json["result"].is_null());
    let (malformed, malformed_json, output) = fx.import(&invalid_file, BAD);
    assert_eq!(malformed, 3);
    assert_eq!(malformed_json["issues"][0]["code"], "epub.invalid");
    assert!(!String::from_utf8_lossy(&output.stderr).contains("private malformed"));
    let (wrong_extension, wrong_json, _) = fx.import(&fx.root.join("secret.zip"), BAD);
    assert_eq!(wrong_extension, 3);
    assert_eq!(wrong_json["issues"][0]["code"], "epub.extension");
    let (scope, scope_json, _) = fx.cli(&[
        OsStr::new("scope"),
        OsStr::new("set"),
        OsStr::new("--content"),
        OsStr::new("story"),
        OsStr::new("--volume"),
        OsStr::new(BAD),
        OsStr::new("--workspace"),
        fx.workspace.as_os_str(),
        OsStr::new("--json"),
    ]);
    assert_eq!(scope, 3);
    assert_eq!(scope_json["issues"][0]["code"], "volume.invalid_target");
    assert_eq!(fx.version(), before);
}

#[test]
fn one_registration_wins_on_a_shared_parent_and_replay_returns_the_same_generation() {
    let fx = Fixture::new();
    let make = |id| {
        let mut reader = SqliteVolumeImportReader::open(&fx.workspace).unwrap();
        let view = reader.begin_snapshot().unwrap();
        let (operation, generation) = view.new_write_ids().unwrap();
        let target = ImportTarget {
            series: view.series_id().clone(),
            expected_parent: view.generation_id().clone(),
            volume: VolumeId::parse(id).unwrap(),
            operation,
            generation,
        };
        view.finish().unwrap();
        prepare_registered_import(&fx.workspace, &fx.epub, target)
            .ok()
            .unwrap()
    };
    let left = make(V1);
    let right = make(V2);
    assert_eq!(fx.version(), ("g0".into(), 0));
    let barrier = Barrier::new(2);
    let (first, second) = std::thread::scope(|scope| {
        let thread = scope.spawn(|| {
            barrier.wait();
            left.submit()
        });
        barrier.wait();
        let second = right.submit();
        (thread.join().unwrap(), second)
    });
    let (saved, error, request) = if first.is_ok() {
        (first, second, left)
    } else {
        (second, first, right)
    };
    assert!(
        matches!(
            &error,
            Err(ImportFlowError::Storage(ImportWriteError::Generation(
                GenerationCommitError::StaleGeneration
            )))
        ),
        "unexpected registration loser: {:?}",
        error.as_ref().err()
    );
    let Publication::Published {
        saved,
        replayed: false,
    } = saved.unwrap()
    else {
        panic!("expected one successful first registration");
    };
    let Publication::Published {
        saved: replayed,
        replayed: true,
    } = request.submit().unwrap()
    else {
        panic!("expected first registration to replay");
    };
    assert_eq!(saved.generation, replayed.generation);
    assert_eq!(fx.version(), (saved.generation.as_str().to_owned(), 1));
}

#[test]
fn schema_three_with_an_import_preserves_legacy_history_and_backs_up_the_source() {
    let fx = Fixture::new();
    let series = SqliteWorkspaceRepository
        .open(&fx.workspace)
        .unwrap()
        .series
        .id;
    let database = Connection::open(fx.workspace.join("series.sqlite3")).unwrap();
    database
        .execute(
            "INSERT INTO volumes (series_id, volume_id, display_title, created_at_utc_ms)
             VALUES (?1, ?2, 'Legacy Vol', 1)",
            (series.as_str(), V1),
        )
        .unwrap();
    database
        .execute(
            "INSERT INTO cp05_volume_versions (series_id, generation_id, volume_id, state, mode)
             VALUES (?1, 'g0', ?2, 'unimported', 'all-text')",
            (series.as_str(), V1),
        )
        .unwrap();
    drop(database);
    assert!(matches!(fx.import(&fx.epub, V1).0, 0 | 4));
    let before = fx.version();
    let database = Connection::open(fx.workspace.join("series.sqlite3")).unwrap();
    database
        .execute_batch(
            "DROP TABLE p03_reuse_provenance;
             DROP TABLE p03_approval_intents;
             DROP TABLE p03_candidate_versions;
             DROP TABLE p03_candidate_occurrences;
             DROP TABLE p03_candidates;
             DROP TABLE p03_local_skill_history;
             DROP TABLE p03_local_skill_entries;
             DROP TABLE p03_local_skill_documents;
             DROP TABLE p03_shared_skill_selections;
             DROP TABLE p03_occurrences;
             DROP TABLE p03_dependency_edges;
             DROP TABLE p03_markdown_outbox;
             DROP TABLE p03_projection_units;
             DROP TABLE p03_projections;
             DROP TABLE p03_state_events;
             DROP TABLE p03_unit_states;
             DROP TABLE p03_revisions;
             DROP TABLE p03_unit_source_ranges;
             DROP TABLE p03_translation_units;
             DROP TABLE volume_folders; DROP TABLE cp06_volume_registrations; PRAGMA user_version=3;",
        )
        .unwrap();
    drop(database);
    let opened = SqliteWorkspaceRepository.open(&fx.workspace).unwrap();
    assert_eq!(opened.schema_version, 9);
    assert_eq!(fx.version(), before);
    let id = VolumeId::parse(V1).unwrap();
    assert!(
        read_saved_volume(&fx.workspace, &opened.series.id, &id, None)
            .unwrap()
            .record
            .is_some()
    );
    let backup = fs::read_dir(&fx.workspace)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            if !path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".nt-migration-backup-")
            {
                return false;
            }
            Connection::open(path.join("series.sqlite3"))
                .ok()
                .and_then(|db| {
                    db.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))
                        .ok()
                })
                == Some(3)
        })
        .unwrap();
    let backed_up = Connection::open(backup.join("series.sqlite3")).unwrap();
    let version: u32 = backed_up
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 3);
    let stored_path: String = backed_up.query_row(
        "SELECT source_relative_path FROM cp05_resource_refs WHERE source_relative_path IS NOT NULL",
        [],
        |row| row.get(0),
    ).unwrap();
    assert_eq!(
        fs::read(backup.join(&stored_path)).unwrap(),
        fs::read(fx.workspace.join(&stored_path)).unwrap()
    );
    assert!(
        fs::read_to_string(backup.join("manifest.sha256"))
            .unwrap()
            .contains(&stored_path)
    );
}

#[test]
fn multiple_volumes_get_short_sequential_folders_and_reimport_preserves_previous_snapshot() {
    const V3: &str = "33333333333333333333333333333333";
    let fx = Fixture::new();
    let epub2 = fx.root.join("巻 02.epub");
    let epub3 = fx.root.join("巻 03.epub");
    let epub1_rev = fx.root.join("巻 01 rev.epub");
    fs::write(
        &epub2,
        epub::book(3, &epub::CHAPTER.replace("第一章", "第二章")),
    )
    .unwrap();
    fs::write(
        &epub3,
        epub::book(3, &epub::CHAPTER.replace("第一章", "第三章")),
    )
    .unwrap();
    fs::write(
        &epub1_rev,
        epub::book(3, &epub::CHAPTER.replace("第一章", "第一章改")),
    )
    .unwrap();

    let (code1, json1, _) = fx.import(&fx.epub, V1);
    assert!(matches!(code1, 0 | 4));
    let (code2, _, _) = fx.import(&epub2, V2);
    assert!(matches!(code2, 0 | 4));
    let (code3, _, _) = fx.import(&epub3, V3);
    assert!(matches!(code3, 0 | 4));

    assert!(
        fx.workspace
            .join("volumes/vol-01/images/source/OPS/Images/a.png")
            .is_file()
    );
    assert!(
        fx.workspace
            .join("volumes/vol-02/images/source/OPS/Images/a.png")
            .is_file()
    );
    assert!(
        fx.workspace
            .join("volumes/vol-03/images/source/OPS/Images/a.png")
            .is_file()
    );

    let first_gen =
        GenerationId::parse(json1["result"]["generation_id"].as_str().unwrap()).unwrap();
    let (code_rev, json_rev, _) = fx.import(&epub1_rev, V1);
    assert!(matches!(code_rev, 0 | 4));
    let rev_sha = json_rev["result"]["epub_sha256"].as_str().unwrap();
    assert!(
        fx.workspace
            .join(format!(
                "volumes/vol-01/s/{}/images/source/OPS/Images/a.png",
                &rev_sha[..12]
            ))
            .is_file()
    );
    let opened = SqliteWorkspaceRepository.open(&fx.workspace).unwrap();
    let v1 = VolumeId::parse(V1).unwrap();
    assert!(
        read_saved_volume(&fx.workspace, &opened.series.id, &v1, Some(&first_gen))
            .unwrap()
            .record
            .is_some()
    );
    assert!(
        read_saved_volume(&fx.workspace, &opened.series.id, &v1, None)
            .unwrap()
            .record
            .is_some()
    );
}

#[test]
fn large_japanese_volume_fits_within_import_working_memory_budget() {
    let fx = Fixture::new();
    let mut chapter = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Large</title></head><body><h1 id="title">第一章</h1>"#,
    );
    // ~4,500 paragraphs with ruby tags (~180,000 Japanese chars and >250k JSON objects),
    // matching real multi-chapter Light Novel EPUB volumes.
    let sentence = "異世界から始まる物語の本文が続き、<ruby>異世界<rt>いせかい</rt></ruby>の風が静かに吹き抜けていく。";
    for index in 0..4_500 {
        chapter.push_str(&format!("<p id=\"p{index}\">{sentence}</p>"));
    }
    chapter.push_str(
        r#"<p id="end"><img src="../Images/a.png" alt="挿絵"/><a epub:type="noteref" href="notes.xhtml#note">1</a></p></body></html>"#,
    );
    let large_epub = fx.root.join("large-ln.epub");
    fs::write(&large_epub, epub::book(3, &chapter)).unwrap();

    let (code, json, _) = fx.import(&large_epub, V1);
    assert!(
        matches!(code, 0 | 4),
        "large Japanese LN must import cleanly: {json}"
    );
    assert!(
        fx.workspace
            .join("volumes/vol-01/images/source/OPS/Images/a.png")
            .is_file()
    );
}

#[test]
fn local_kobo_reader_script_imports_with_review_issue_while_remote_and_svg_scripts_stay_blocked() {
    let fx = Fixture::new();
    let png: Vec<u8> = "89504e470d0a1a0a0000000d49484452000000010000000108060000001f15c4890000000b49444154789c636000020000050001a5f645400000000049454e44ae426082"
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect();
    let container = br#"<?xml version="1.0"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="item/standard.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;
    let opf = br#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/" version="3.0" unique-identifier="uid"><metadata><dc:identifier id="uid">urn:uuid:kobo-test-15</dc:identifier><dc:title>Kobo Shim Novel 15</dc:title><dc:language>ja</dc:language><meta property="dcterms:modified">2026-01-01T00:00:00Z</meta></metadata><manifest><item id="toc" href="navigation-documents.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="ch" href="xhtml/p-001.xhtml" media-type="application/xhtml+xml"/><item id="img" href="image/cover.png" media-type="image/png"/><item id="js-kobo" href="../js/kobo.js" media-type="application/javascript"/></manifest><spine><itemref idref="ch"/></spine></package>"#;
    let nav = br#"<?xml version="1.0" encoding="UTF-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Navigation</title><script type="text/javascript" src="../js/kobo.js"/></head><body><nav epub:type="toc"><ol><li><a href="xhtml/p-001.xhtml#ch1">Chapter 1</a></li></ol></nav></body></html>"#;
    let chapter = br#"<?xml version="1.0" encoding="UTF-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Chapter 1</title><script type="text/javascript" src="../../js/kobo.js"/></head><body><h1 id="ch1">Chapter 1</h1><p><span class="koboSpan" id="kobo.1.1">Static prose survives.</span><img src="../image/cover.png" alt="cover"/></p></body></html>"#;
    let kobo_epub = fx.root.join("kobo-vol-15.epub");
    fs::write(
        &kobo_epub,
        epub::stored_zip(&[
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", container),
            ("item/standard.opf", opf),
            ("item/navigation-documents.xhtml", nav),
            ("item/xhtml/p-001.xhtml", chapter),
            ("item/image/cover.png", png.as_slice()),
            ("js/kobo.js", b"function paginate() {}"),
        ]),
    )
    .unwrap();

    let (code, json, _) = fx.import(&kobo_epub, V1);
    assert_eq!(
        code, 4,
        "kobo scripted EPUB should import as NeedsReview: {json}"
    );
    assert_eq!(json["result"]["published"], true);
    assert!(
        fx.workspace
            .join("volumes/vol-01/images/source/item/image/cover.png")
            .is_file()
    );
    assert!(
        !fx.workspace
            .join("volumes/vol-01/images/source/js/kobo.js")
            .exists()
    );

    let remote_chapter = epub::CHAPTER.replace(
        "</head>",
        r#"<script type="text/javascript" src="https://blocked.invalid/app.js"/></head>"#,
    );
    let remote_epub = fx.root.join("remote-script.epub");
    fs::write(&remote_epub, epub::book(3, &remote_chapter)).unwrap();
    let (remote_code, remote_json, _) = fx.import(&remote_epub, V2);
    assert_eq!(
        remote_code, 3,
        "remote script must remain blocked: {remote_json}"
    );
    assert_eq!(remote_json["issues"][0]["code"], "epub.source_incomplete");

    let svg_opf = br#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" xmlns:dc="http://purl.org/dc/elements/1.1/" version="3.0" unique-identifier="uid"><metadata><dc:identifier id="uid">urn:uuid:scripted-svg</dc:identifier><dc:title>Scripted SVG</dc:title><dc:language>ja</dc:language><meta property="dcterms:modified">2026-01-01T00:00:00Z</meta></metadata><manifest><item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/><item id="ch" href="ch.xhtml" media-type="application/xhtml+xml"/><item id="pic" href="pic.svg" media-type="image/svg+xml"/></manifest><spine><itemref idref="ch"/></spine></package>"#;
    let svg_nav = br#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Nav</title></head><body><nav epub:type="toc"><ol><li><a href="ch.xhtml">Ch</a></li></ol></nav></body></html>"#;
    let svg_ch = br#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>Ch</title></head><body><p>Hello<img src="pic.svg" alt="svg"/></p></body></html>"#;
    let scripted_svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><script>alert(1)</script><rect width="10" height="10"/></svg>"#;
    let svg_epub = fx.root.join("scripted-svg.epub");
    fs::write(
        &svg_epub,
        epub::stored_zip(&[
            ("mimetype", b"application/epub+zip"),
            ("META-INF/container.xml", br#"<?xml version="1.0"?><container xmlns="urn:oasis:names:tc:opendocument:xmlns:container" version="1.0"><rootfiles><rootfile full-path="OPS/book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#),
            ("OPS/book.opf", svg_opf),
            ("OPS/nav.xhtml", svg_nav),
            ("OPS/ch.xhtml", svg_ch),
            ("OPS/pic.svg", scripted_svg),
        ]),
    )
    .unwrap();
    let (svg_code, svg_json, _) = fx.import(&svg_epub, BAD);
    assert_eq!(svg_code, 3, "scripted SVG must remain blocked: {svg_json}");
    assert_eq!(svg_json["issues"][0]["code"], "epub.source_incomplete");
}
