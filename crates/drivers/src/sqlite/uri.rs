//! Builds the `file:` URI that SQLite opens in `mode=ro`.
//!
//! Every byte outside the unreserved set is percent-encoded, so spaces, `?`, `#`, `%` and
//! non-ASCII text cannot be read as URI syntax.

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_encode};
use std::path::Path;

const KEEP: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~')
    .remove(b'/');

fn encode(bytes: &[u8]) -> String {
    percent_encode(bytes, KEEP).to_string()
}

/// Read-only URI for a Unix-style absolute path given as raw bytes.
#[must_use]
pub(crate) fn unix_uri(path: &[u8]) -> String {
    format!("file://{}?mode=ro", encode(path))
}

/// Read-only URI for a Windows path such as `C:\Data\a b.db`, `\\?\C:\Data\a.db` or `\\host\share\a.db`.
#[must_use]
#[cfg_attr(
    unix,
    allow(dead_code, reason = "used on Windows; covered by tests everywhere")
)]
pub(crate) fn windows_uri(path: &str) -> String {
    let mut text = path.replace('\\', "/");
    if let Some(rest) = text.strip_prefix("//?/UNC/") {
        text = format!("//{rest}");
    } else if let Some(rest) = text
        .strip_prefix("//?/")
        .or_else(|| text.strip_prefix("//./"))
    {
        text = rest.to_owned();
    }
    let bytes = text.as_bytes();
    let drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if drive {
        let letter = char::from(bytes[0]);
        format!("file:///{letter}:{}?mode=ro", encode(&bytes[2..]))
    } else {
        format!("file://{}?mode=ro", encode(bytes))
    }
}

/// Read-only URI for an absolute, canonical path on this platform.
#[must_use]
pub(crate) fn read_only_uri(path: &Path) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        unix_uri(path.as_os_str().as_bytes())
    }
    #[cfg(not(unix))]
    {
        windows_uri(&path.to_string_lossy())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_unix_path() {
        assert_eq!(unix_uri(b"/data/app.db"), "file:///data/app.db?mode=ro");
    }

    #[test]
    fn special_characters_are_encoded() {
        let uri = unix_uri("/tmp/a b?c#d%e/é 名.db".as_bytes());
        assert_eq!(
            uri,
            "file:///tmp/a%20b%3Fc%23d%25e/%C3%A9%20%E5%90%8D.db?mode=ro"
        );
        assert_eq!(uri.matches('?').count(), 1);
        assert!(!uri.contains('#'));
    }

    #[test]
    fn non_utf8_bytes_are_encoded() {
        assert_eq!(unix_uri(b"/tmp/\xff.db"), "file:///tmp/%FF.db?mode=ro");
    }

    #[test]
    fn windows_drive_paths() {
        assert_eq!(
            windows_uri(r"C:\Users\Ana Novak\data #1\a?.db"),
            "file:///C:/Users/Ana%20Novak/data%20%231/a%3F.db?mode=ro"
        );
        assert_eq!(
            windows_uri(r"\\?\D:\db\x.sqlite"),
            "file:///D:/db/x.sqlite?mode=ro"
        );
    }

    #[test]
    fn windows_unc_paths() {
        assert_eq!(
            windows_uri(r"\\?\UNC\srv\share\my db.sqlite"),
            "file:////srv/share/my%20db.sqlite?mode=ro"
        );
        assert_eq!(
            windows_uri(r"\\srv\share\a.db"),
            "file:////srv/share/a.db?mode=ro"
        );
    }
}
