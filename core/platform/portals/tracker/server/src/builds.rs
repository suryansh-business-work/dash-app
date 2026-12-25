//! The installers the build put on the server. One folder per version under the builds folder (`/builds` in the container,
//! `TRACKER_BUILDS_DIR` elsewhere): `1.2.7/DashApp-Time-Tracker-1.2.7-win-x64.exe` with `….exe.sha256` next to it and an optional
//! `notes.txt`. Nobody registers them: a folder whose files are named as the build names them is a published release, on the
//! downloads page and for the update check of installed apps. A release written by hand for the same version wins.

use crate::releases::parts;
use mongodb::bson::{Document, doc};
use std::path::{Path, PathBuf};

pub const FOLDER_VAR: &str = "TRACKER_BUILDS_DIR";
const DEFAULT_FOLDER: &str = "/builds";
const NAME_START: &str = "DashApp-Time-Tracker-";

/// Where the build puts its files.
pub fn folder() -> PathBuf {
    std::env::var_os(FOLDER_VAR).map_or_else(|| DEFAULT_FOLDER.into(), PathBuf::from)
}

/// What a file name says: the version, the system and the processor. `None` for any other name.
pub fn named(file: &str) -> Option<(&str, &'static str, &'static str)> {
    let (version, rest) = file.strip_prefix(NAME_START)?.split_once('-')?;
    let (system, last) = rest.split_once('-')?;
    let (arch, ext) = last.rsplit_once('.')?;
    let platform = match (system, ext) {
        ("win", "exe") => "win32",
        ("mac", "dmg") => "darwin",
        ("linux", "AppImage" | "deb") => "linux",
        ("android", "apk") => "android",
        _ => return None,
    };
    let arch = match arch {
        "x64" | "amd64" | "x86_64" => "x64",
        "arm64" | "aarch64" => "arm64",
        "universal" => "universal",
        _ => return None,
    };
    (!version.contains('-') && parts(version).is_some()).then_some((version, platform, arch))
}

/// The 64 hex characters a `.sha256` file starts with, or nothing.
fn checksum(of: &Path) -> String {
    let mut name = of.as_os_str().to_owned();
    name.push(".sha256");
    let text = std::fs::read_to_string(PathBuf::from(name)).unwrap_or_default();
    let sum = text.split_whitespace().next().unwrap_or_default();
    if sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()) {
        sum.to_ascii_lowercase()
    } else {
        String::new()
    }
}

/// One version's folder as a release; nothing for a folder without a fitting file.
fn release(path: &Path, origin: &str) -> Option<Document> {
    let version = path.file_name()?.to_str()?;
    if version.contains('-') || parts(version).is_none() || !path.is_dir() {
        return None;
    }
    let mut files = Vec::new();
    let mut at = 0_i64;
    for entry in std::fs::read_dir(path).ok()?.flatten() {
        let name = entry.file_name().into_string().unwrap_or_default();
        let (named_version, platform, arch) = match named(&name) {
            Some(n) if n.0 == version => n,
            _ => continue,
        };
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let made = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(0));
        at = at.max(made);
        files.push(doc! {
            "platform": platform, "arch": arch, "url": format!("{origin}/downloads/files/{named_version}/{name}"),
            "size": i64::try_from(meta.len()).unwrap_or(i64::MAX), "sha256": checksum(&entry.path()), "name": name,
        });
    }
    files.sort_by_key(|f| {
        (
            f.get_str("platform").unwrap_or_default().to_owned(),
            f.get_str("arch").unwrap_or_default().to_owned(),
            f.get_str("name").unwrap_or_default().to_owned(),
        )
    });
    if files.is_empty() {
        return None;
    }
    let notes = std::fs::read_to_string(path.join("notes.txt")).unwrap_or_default();
    let notes: String = notes.trim().chars().take(4000).collect();
    Some(doc! {
        "_id": format!("build-{version}"), "version": version, "minimumVersion": "", "notes": notes, "published": true,
        "publishedAt": at, "at": at, "by": "build", "files": files, "auto": true,
    })
}

/// Every version found in `dir`, with the files' addresses on `origin`.
pub fn scan(dir: &Path, origin: &str) -> Vec<Document> {
    let Ok(versions) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    versions
        .flatten()
        .filter_map(|v| release(&v.path(), origin))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder_with(files: &[(&str, &str)]) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tracker-builds-{}", portal_engine::seal::token(8)));
        for (path, text) in files {
            let at = dir.join(path);
            std::fs::create_dir_all(at.parent().expect("a folder")).expect("folder");
            std::fs::write(at, text).expect("file");
        }
        dir
    }

    #[test]
    fn reads_what_a_file_name_says() {
        let got = |n| named(n).map(|(v, p, a)| format!("{v} {p} {a}"));
        assert_eq!(
            got("DashApp-Time-Tracker-1.2.3-win-x64.exe").as_deref(),
            Some("1.2.3 win32 x64")
        );
        assert_eq!(
            got("DashApp-Time-Tracker-1.2.3-mac-arm64.dmg").as_deref(),
            Some("1.2.3 darwin arm64")
        );
        assert_eq!(
            got("DashApp-Time-Tracker-1.2.3-linux-x86_64.AppImage").as_deref(),
            Some("1.2.3 linux x64")
        );
        assert_eq!(
            got("DashApp-Time-Tracker-1.2.3-linux-amd64.deb").as_deref(),
            Some("1.2.3 linux x64")
        );
        assert_eq!(
            got("DashApp-Time-Tracker-1.2.3-android-universal.apk").as_deref(),
            Some("1.2.3 android universal")
        );
        for other in [
            "DashApp-Time-Tracker-1.2-win-x64.exe",
            "DashApp-Time-Tracker-1.2.3-win-x64.dmg",
            "DashApp-Time-Tracker-1.2.3-win-mips.exe",
            "DashApp-Time-Tracker-1.2.3-beos-x64.exe",
            "Other-1.2.3-win-x64.exe",
            "DashApp-Time-Tracker-1.2.3-win-x64.exe.sha256",
            "DashApp-Time-Tracker-1.2.3",
            "DashApp-Time-Tracker-..-win-x64.exe",
            "DashApp-Time-Tracker-1.2.3-beta-win-x64.exe",
        ] {
            assert_eq!(named(other), None, "{other}");
        }
    }

    #[test]
    fn a_folder_of_installers_is_a_release() {
        let sum = "ab".repeat(32);
        let dir = folder_with(&[
            ("1.0.2/DashApp-Time-Tracker-1.0.2-win-x64.exe", "windows"),
            (
                "1.0.2/DashApp-Time-Tracker-1.0.2-win-x64.exe.sha256",
                &format!("{}  a.exe\n", sum.to_uppercase()),
            ),
            ("1.0.2/DashApp-Time-Tracker-1.0.2-mac-arm64.dmg", "mac"),
            (
                "1.0.2/DashApp-Time-Tracker-1.0.2-mac-arm64.dmg.sha256",
                "not a sum",
            ),
            (
                "1.0.2/DashApp-Time-Tracker-1.0.1-linux-x64.deb",
                "from another version",
            ),
            ("1.0.2/notes.txt", "  What is new.  \n"),
            ("1.0.2/readme.md", "not an installer"),
            (
                "1.0.10/DashApp-Time-Tracker-1.0.10-linux-x64.AppImage",
                "linux",
            ),
            (
                "empty/DashApp-Time-Tracker-1.0.2-win-x64.exe",
                "folder is not a version",
            ),
            ("1.0.3/readme.md", "nothing to download"),
            (
                "1.0.4-beta/DashApp-Time-Tracker-1.0.4-win-x64.exe",
                "folder is not a version",
            ),
        ]);
        let mut found = scan(&dir, "https://tracker.test");
        found.sort_by_key(|r| parts(r.get_str("version").unwrap_or_default()));
        assert_eq!(found.len(), 2);
        let two = &found[0];
        assert_eq!(two.get_str("version"), Ok("1.0.2"));
        assert_eq!(two.get_str("notes"), Ok("What is new."));
        assert_eq!(two.get_bool("published"), Ok(true));
        let files = two.get_array("files").expect("files");
        assert_eq!(files.len(), 2);
        let mac = files[0].as_document().expect("mac");
        assert_eq!(
            (mac.get_str("platform"), mac.get_str("arch")),
            (Ok("darwin"), Ok("arm64"))
        );
        assert_eq!(mac.get_str("sha256"), Ok(""));
        assert_eq!(
            mac.get_str("url"),
            Ok(
                "https://tracker.test/downloads/files/1.0.2/DashApp-Time-Tracker-1.0.2-mac-arm64.dmg"
            )
        );
        let win = files[1].as_document().expect("windows");
        assert_eq!(
            (win.get_i64("size"), win.get_str("sha256")),
            (Ok(7), Ok(sum.as_str()))
        );
        assert!(two.get_i64("publishedAt").expect("a day") > 0);
        assert_eq!(found[1].get_str("version"), Ok("1.0.10"));
        assert_eq!(found[1].get_str("notes"), Ok(""));
        std::fs::remove_dir_all(dir).expect("clean up");
    }

    #[test]
    fn a_missing_folder_has_no_releases() {
        assert!(scan(Path::new("/there/is/no/such/builds"), "https://x.test").is_empty());
        assert!(folder().to_str().is_some());
    }
}
