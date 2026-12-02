//! Native desktop file selection through the user's session bus.

use dbus::arg::{PropMap, RefArg, Variant};
use dbus::blocking::Connection;
use dbus::message::MatchRule;
use std::ffi::OsString;
use std::fs::File;
use std::io::Read;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const DESKTOP: &str = "/org/freedesktop/portal/desktop";
const CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.portal.Request";
const FILE_MANAGER: &str = "org.freedesktop.FileManager1";
const METHOD_TIMEOUT: Duration = Duration::from_secs(5);
const DIALOG_TIMEOUT: Duration = Duration::from_secs(600);
const REPLACE_CHOICE: &str = "replace_existing";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Unavailable;

pub(super) fn choose_epub() -> Result<Option<PathBuf>, Unavailable> {
    let mut options = PropMap::new();
    let filters = vec![(
        "EPUB".to_owned(),
        vec![(0_u32, "*.[eE][pP][uU][bB]".to_owned())],
    )];
    option(&mut options, "filters", filters);
    choose("OpenFile", "Chọn tệp EPUB", options, false)
}

pub(super) fn choose_folder() -> Result<Option<PathBuf>, Unavailable> {
    let mut options = PropMap::new();
    option(&mut options, "directory", true);
    choose("OpenFile", "Chọn thư mục workspace", options, false)
}

pub(super) fn choose_save_path(name: &str) -> Result<Option<PathBuf>, Unavailable> {
    let mut options = PropMap::new();
    option(&mut options, "current_name", name.to_owned());
    choose("SaveFile", "Lưu bản sao ảnh", options, false)
}

pub(super) fn confirm_replacement(path: &Path) -> Result<bool, Unavailable> {
    let mut options = PropMap::new();
    let mut current_file = path.as_os_str().as_bytes().to_vec();
    current_file.push(0);
    option(&mut options, "current_file", current_file);
    option(
        &mut options,
        "choices",
        vec![(
            REPLACE_CHOICE.to_owned(),
            "Thay nội dung tệp đã chọn".to_owned(),
            Vec::<(String, String)>::new(),
            "false".to_owned(),
        )],
    );
    let selected = choose("SaveFile", "Xác nhận thay bản sao ảnh", options, true)?;
    Ok(selected.as_deref() == Some(path))
}

pub(super) fn reveal(path: &Path) -> Result<(), Unavailable> {
    let uri = file_uri(path)?;
    let connection = desktop_bus()?;
    connection
        .with_proxy(
            FILE_MANAGER,
            "/org/freedesktop/FileManager1",
            METHOD_TIMEOUT,
        )
        .method_call(FILE_MANAGER, "ShowItems", (vec![uri], ""))
        .map_err(|_| Unavailable)
}

fn desktop_bus() -> Result<Connection, Unavailable> {
    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return Err(Unavailable);
    }
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").map_err(|_| Unavailable)?;
    Connection::new_address(&address).map_err(|_| Unavailable)
}

fn option(options: &mut PropMap, name: &str, value: impl RefArg + 'static) {
    options.insert(name.into(), Variant(Box::new(value)));
}

fn choose(
    method: &str,
    title: &str,
    mut options: PropMap,
    needs_replacement_consent: bool,
) -> Result<Option<PathBuf>, Unavailable> {
    let connection = desktop_bus()?;
    let unique = connection.unique_name();
    let sender = unique
        .strip_prefix(':')
        .ok_or(Unavailable)?
        .replace('.', "_");
    let token = request_token()?;
    let expected =
        dbus::Path::new(format!("{DESKTOP}/request/{sender}/{token}")).map_err(|_| Unavailable)?;
    option(&mut options, "handle_token", token);
    option(&mut options, "modal", true);

    // Subscribe before creating the request so even an immediate cancellation
    // cannot be lost between the method reply and signal registration.
    let mut rule = MatchRule::new_signal(REQUEST, "Response");
    rule.path = Some(expected.clone());
    rule.sender = Some(PORTAL.into());
    let (response_tx, response_rx) = mpsc::sync_channel(1);
    connection
        .add_match(rule, move |response: (u32, PropMap), _, message| {
            // PropMap is decoded on the callback thread. Only plain owned
            // results travel through the channel to the waiting request.
            let sender = message.sender().map(|name| name.to_string());
            let _ = response_tx
                .try_send((sender, decode_response(response, needs_replacement_consent)));
            true
        })
        .map_err(|_| Unavailable)?;
    let proxy = connection.with_proxy(PORTAL, DESKTOP, METHOD_TIMEOUT);
    let (actual,): (dbus::Path<'static>,) = proxy
        .method_call(CHOOSER, method, ("", title, options))
        .map_err(|_| Unavailable)?;
    let pending = connection.with_proxy(PORTAL, actual.clone(), METHOD_TIMEOUT);
    let result = if actual == expected {
        let bus = connection.with_proxy(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            METHOD_TIMEOUT,
        );
        let owner: Result<(String,), _> =
            bus.method_call("org.freedesktop.DBus", "GetNameOwner", (PORTAL,));
        owner.map_err(|_| Unavailable).and_then(|(owner,)| {
            let deadline = Instant::now() + DIALOG_TIMEOUT;
            loop {
                if let Ok((sender, response)) = response_rx.try_recv()
                    && sender.as_deref() == Some(owner.as_str())
                {
                    break response;
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() || connection.process(remaining).is_err() {
                    break Err(Unavailable);
                }
            }
        })
    } else {
        Err(Unavailable)
    };
    if result.is_err() {
        let _: Result<(), dbus::Error> = pending.method_call(REQUEST, "Close", ());
    }
    result
}

fn request_token() -> Result<String, Unavailable> {
    let mut bytes = [0_u8; 16];
    File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|_| Unavailable)?;
    let mut token = String::from("novel_translate_");
    for byte in bytes {
        use std::fmt::Write;
        write!(token, "{byte:02x}").expect("writing to String succeeds");
    }
    Ok(token)
}

fn decode_response(
    (code, options): (u32, PropMap),
    needs_replacement_consent: bool,
) -> Result<Option<PathBuf>, Unavailable> {
    match code {
        1 => Ok(None),
        0 => {
            if needs_replacement_consent && !replacement_confirmed(&options) {
                return Ok(None);
            }
            let mut items = options
                .get("uris")
                .and_then(|value| value.0.as_iter())
                .ok_or(Unavailable)?;
            let uri = items.next().and_then(RefArg::as_str).ok_or(Unavailable)?;
            if items.next().is_some() {
                return Err(Unavailable);
            }
            path_from_uri(uri).map(Some)
        }
        _ => Err(Unavailable),
    }
}

fn replacement_confirmed(options: &PropMap) -> bool {
    options
        .get("choices")
        .and_then(|variant| variant.0.as_iter())
        .is_some_and(|mut choices| {
            choices.any(|choice| {
                let Some(mut pair) = choice.as_iter() else {
                    return false;
                };
                pair.next().and_then(RefArg::as_str) == Some(REPLACE_CHOICE)
                    && pair.next().and_then(RefArg::as_str) == Some("true")
            })
        })
}

fn path_from_uri(uri: &str) -> Result<PathBuf, Unavailable> {
    let path = uri.strip_prefix("file://").ok_or(Unavailable)?;
    let path = path.strip_prefix("localhost").unwrap_or(path);
    if !path.starts_with('/') || path.bytes().any(|byte| matches!(byte, b'?' | b'#')) {
        return Err(Unavailable);
    }
    let mut decoded = Vec::with_capacity(path.len());
    let mut bytes = path.bytes();
    while let Some(byte) = bytes.next() {
        let byte = if byte == b'%' {
            let high = bytes.next().and_then(hex_digit).ok_or(Unavailable)?;
            let low = bytes.next().and_then(hex_digit).ok_or(Unavailable)?;
            high * 16 + low
        } else {
            byte
        };
        if byte == 0 {
            return Err(Unavailable);
        }
        decoded.push(byte);
    }
    Ok(OsString::from_vec(decoded).into())
}

fn file_uri(path: &Path) -> Result<String, Unavailable> {
    use std::fmt::Write;

    if !path.is_absolute() {
        return Err(Unavailable);
    }
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        match byte {
            0 => return Err(Unavailable),
            byte if byte.is_ascii_alphanumeric()
                || matches!(byte, b'/' | b'-' | b'.' | b'_' | b'~') =>
            {
                uri.push(char::from(byte));
            }
            byte => write!(uri, "%{byte:02X}").expect("writing to String succeeds"),
        }
    }
    Ok(uri)
}

fn hex_digit(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16).map(|digit| digit as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uris_round_trip_unicode_reserved_bytes_and_non_utf8_names() {
        for bytes in [
            b"/tmp/T\xe1\xba\xadp \xe5\xb7\xbb #1%.epub".as_slice(),
            b"/tmp/raw-\xff.png",
        ] {
            let path = PathBuf::from(OsString::from_vec(bytes.to_vec()));
            let uri = file_uri(&path).unwrap();
            assert_eq!(path_from_uri(&uri), Ok(path));
        }
        assert_eq!(path_from_uri("file://localhost/a%20b"), Ok("/a b".into()));
    }

    #[test]
    fn invalid_remote_or_ambiguous_portal_response_is_rejected() {
        for uri in [
            "https://host/image.png",
            "file://remote/a",
            "file:///bad%",
            "file:///bad%00",
            "file:///a#b",
        ] {
            assert_eq!(path_from_uri(uri), Err(Unavailable), "{uri}");
        }
        assert_eq!(decode_response((1, PropMap::new()), false), Ok(None));
        assert_eq!(
            decode_response((2, PropMap::new()), false),
            Err(Unavailable)
        );
        let mut options = PropMap::new();
        option(
            &mut options,
            "uris",
            vec!["file:///a".to_owned(), "file:///b".to_owned()],
        );
        assert_eq!(decode_response((0, options), false), Err(Unavailable));
    }

    #[test]
    fn replacement_requires_an_explicit_choice_for_the_returned_file() {
        for (choice, expected) in [
            (None, None),
            (Some("false"), None),
            (Some("true"), Some(PathBuf::from("/tmp/ảnh.png"))),
        ] {
            let mut result = PropMap::new();
            option(
                &mut result,
                "uris",
                vec!["file:///tmp/%E1%BA%A3nh.png".to_owned()],
            );
            if let Some(choice) = choice {
                option(
                    &mut result,
                    "choices",
                    vec![(REPLACE_CHOICE.to_owned(), choice.to_owned())],
                );
            }
            assert_eq!(decode_response((0, result), true), Ok(expected));
        }
    }
}
