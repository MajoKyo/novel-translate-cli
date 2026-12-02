#![cfg(target_os = "linux")]

#[path = "support/epub.rs"]
mod epub;

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use rusqlite::Connection;
use serde_json::Value;

const VOLUME: &str = "11111111111111111111111111111111";

struct Fixture {
    root: PathBuf,
    workspace: PathBuf,
    source: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "nt-linux-cli-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).expect("create isolated test directory");
        let fixture = Self {
            workspace: root.join("Bộ truyện 日本語"),
            source: root.join("Tập 01 巻.epub"),
            root,
        };
        fs::write(&fixture.source, epub::book(3, epub::CHAPTER)).expect("write EPUB fixture");
        fixture
    }

    fn cli(&self, args: &[&OsStr]) -> (i32, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_novel-translate-cli"))
            .args(["--non-interactive", "--json"])
            .args(args)
            .current_dir(&self.root)
            .env("HOME", &self.root)
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .stdin(Stdio::null())
            .output()
            .expect("run CLI without a desktop session");
        let code = output.status.code().expect("normal process exit");
        let value: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!("{error}: {}", String::from_utf8_lossy(&output.stderr));
        });
        assert_eq!(value["schema_version"], 1);
        (code, value)
    }

    fn workspace(&self, action: &str) -> (i32, Value) {
        self.cli(&[
            "workspace".as_ref(),
            action.as_ref(),
            self.workspace.as_os_str(),
        ])
    }

    fn import(&self, source: &Path) -> (i32, Value) {
        self.cli(&[
            "import".as_ref(),
            source.as_os_str(),
            "--volume".as_ref(),
            VOLUME.as_ref(),
            "--workspace".as_ref(),
            self.workspace.as_os_str(),
        ])
    }

    fn state(&self) -> (String, i64) {
        let db = Connection::open(self.workspace.join("series.sqlite3")).expect("open test DB");
        db.query_row(
            "SELECT generation_id, (SELECT count(*) FROM volumes) FROM current_generation",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("read current generation and volume count")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn headless_cli_creates_imports_changes_scope_and_reopens_unicode_paths() {
    let fixture = Fixture::new();
    let (code, created) = fixture.workspace("create");
    assert_eq!(code, 0, "{created}");
    assert_eq!(fixture.state(), ("g0".into(), 0));

    let (code, imported) = fixture.import(&fixture.source);
    assert!(matches!(code, 0 | 4), "{imported}");
    assert_eq!(imported["result"]["volume_id"], VOLUME);
    assert_eq!(imported["result"]["published"], true);
    assert_eq!(imported["result"]["content_mode"], "all-text");

    let (code, scope) = fixture.cli(&[
        "scope".as_ref(),
        "set".as_ref(),
        "--content".as_ref(),
        "story".as_ref(),
        "--volume".as_ref(),
        VOLUME.as_ref(),
        "--workspace".as_ref(),
        fixture.workspace.as_os_str(),
    ]);
    assert_eq!(code, 4, "{scope}");
    assert_eq!(scope["state"], "awaiting_approval");
    assert_eq!(scope["result"]["published"], true);
    assert_eq!(scope["result"]["content_mode"], "story");

    let (code, reopened) = fixture.workspace("open");
    assert_eq!(code, 0, "{reopened}");
    assert_eq!(fixture.state().0, scope["result"]["generation_id"]);
    assert_eq!(fixture.state().1, 1);
}

#[test]
fn symlink_epub_is_rejected_before_volume_registration() {
    let fixture = Fixture::new();
    let (code, created) = fixture.workspace("create");
    assert_eq!(code, 0, "{created}");
    let link = fixture.root.join("Liên kết.epub");
    symlink(&fixture.source, &link).expect("create a symlink to a valid EPUB");

    let (code, rejected) = fixture.import(&link);
    assert_eq!(code, 3, "{rejected}");
    assert_eq!(rejected["state"], "failed");
    assert!(rejected["result"].is_null());
    assert_eq!(fixture.state(), ("g0".into(), 0));
    assert_eq!(
        fs::read(&fixture.source).unwrap(),
        epub::book(3, epub::CHAPTER)
    );
}
