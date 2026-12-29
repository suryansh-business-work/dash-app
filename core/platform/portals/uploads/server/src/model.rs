//! What a file is: its kind and format, read from its first bytes, and the rows this portal keeps.

use mongodb::bson::{DateTime, Document, doc};
use portal_engine::files;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The `portal` of the files this portal stores itself.
pub const LIBRARY: &str = "uploads";

pub const KINDS: &[&str] = &["image", "video", "audio", "document", "archive"];
/// How a file came: sent by a person, fetched from a link, through an upload link, saved by the picture tools, or told
/// by another portal.
pub const SOURCES: &[&str] = &["upload", "import", "link", "edit", "portal"];
/// Who did what nobody did by hand.
pub const SYSTEM: &str = "system@uploads";

const DOCX: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const PPTX: &str = "application/vnd.openxmlformats-officedocument.presentationml.presentation";

/// Every format the library takes: its key in the rules, its type and the extensions it goes by.
const FORMATS: &[(&str, &str, &[&str])] = &[
    ("jpg", "image/jpeg", &["jpg", "jpeg"]),
    ("png", "image/png", &["png"]),
    ("webp", "image/webp", &["webp"]),
    ("gif", "image/gif", &["gif"]),
    ("mp4", "video/mp4", &["mp4", "m4v"]),
    ("mov", "video/quicktime", &["mov"]),
    ("webm", "video/webm", &["webm"]),
    ("mp3", "audio/mpeg", &["mp3"]),
    ("m4a", "audio/mp4", &["m4a"]),
    ("wav", "audio/wav", &["wav"]),
    ("ogg", "audio/ogg", &["ogg", "oga"]),
    ("pdf", "application/pdf", &["pdf"]),
    ("docx", DOCX, &["docx"]),
    ("xlsx", XLSX, &["xlsx"]),
    ("pptx", PPTX, &["pptx"]),
    ("doc", "application/msword", &["doc"]),
    ("xls", "application/vnd.ms-excel", &["xls"]),
    ("ppt", "application/vnd.ms-powerpoint", &["ppt"]),
    ("csv", "text/csv", &["csv"]),
    ("txt", "text/plain", &["txt"]),
    ("zip", "application/zip", &["zip"]),
    ("gz", "application/gzip", &["gz", "tgz"]),
];

/// The kind of a type: what the library groups files by and the rules limit.
pub fn kind_of(mime: &str) -> &'static str {
    match mime {
        "application/zip" | "application/gzip" => "archive",
        m if m.starts_with("image/") => "image",
        m if m.starts_with("video/") => "video",
        m if m.starts_with("audio/") => "audio",
        _ => "document",
    }
}

/// The rules' key of a type (`image/jpeg` is `jpg`).
pub fn format_of(mime: &str) -> Option<&'static str> {
    FORMATS.iter().find(|f| f.1 == mime).map(|f| f.0)
}

/// The type a name's extension promises. Only good for an early answer: the bytes decide.
pub fn promised(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    FORMATS
        .iter()
        .find(|f| f.2.contains(&ext.as_str()))
        .map(|f| f.1)
}

/// Videos, sound and archives by their first bytes; the engine knows pictures and documents.
fn sniff_media(b: &[u8]) -> Option<&'static str> {
    if b.len() >= 12 && &b[4..8] == b"ftyp" {
        return match &b[8..12] {
            b"qt  " => Some("video/quicktime"),
            b"M4A " | b"M4B " => Some("audio/mp4"),
            // Still pictures of phones share the container; browsers cannot show them.
            b"heic" | b"heix" | b"mif1" | b"avif" => None,
            _ => Some("video/mp4"),
        };
    }
    if b.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        let head = &b[..b.len().min(4096)];
        return head
            .windows(4)
            .any(|w| w == b"webm")
            .then_some("video/webm");
    }
    if b.starts_with(b"OggS") {
        return Some("audio/ogg");
    }
    if b.len() >= 12 && b.starts_with(b"RIFF") && &b[8..12] == b"WAVE" {
        return Some("audio/wav");
    }
    // An MP3 starts with its tags or with a Layer III frame.
    if b.starts_with(b"ID3") || (b.len() > 1 && b[0] == 0xFF && b[1] & 0xE6 == 0xE2) {
        return Some("audio/mpeg");
    }
    if b.starts_with(&[0x1F, 0x8B, 0x08]) {
        return Some("application/gzip");
    }
    None
}

/// The type of a file from its first and last bytes. Text has no signature: it needs the whole file (`whole`).
pub fn sniff(head: &[u8], tail: &[u8], name: &str) -> Option<&'static str> {
    if let Some(mime) = sniff_media(head) {
        return Some(mime);
    }
    if head.starts_with(b"PK\x03\x04") {
        // Office documents are ZIP files; the list of what is inside sits at the end.
        let ends = [head, tail].concat();
        return files::sniff(&ends, name).or(Some("application/zip"));
    }
    files::sniff(head, name)
}

/// Is this a type only the whole file can tell (text)?
pub fn needs_whole(name: &str) -> bool {
    matches!(promised(name), Some("text/csv" | "text/plain"))
}

/// Shown in the browser; the rest downloads.
pub fn previews(mime: &str) -> bool {
    files::inline(mime) || mime.starts_with("video/") || mime.starts_with("audio/")
}

/// An older version of a file, kept so it can come back.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Version {
    pub n: i64,
    pub blob: String,
    pub mime: String,
    pub size: i64,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub sha256: String,
    pub at: DateTime,
    pub by: String,
}

/// The copy of a file in the organization's Google Drive, or why there is none yet.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct DriveCopy {
    /// The version the Drive has; 0 before the first copy.
    pub version: i64,
    /// Its page in the Drive.
    pub link: String,
    pub at: Option<DateTime>,
    /// Times in a row it did not work, the last reason, and when it is tried again.
    pub tries: i64,
    pub error: String,
    pub next_at: Option<DateTime>,
}

/// One file: of the library (`portal` is `uploads`), or the note another portal's events left about one of its own.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileRow {
    #[serde(rename = "_id")]
    pub id: String,
    pub org: String,
    pub portal: String,
    pub name: String,
    /// The name in lower case, for sorting.
    pub name_key: String,
    pub mime: String,
    pub kind: String,
    pub size: i64,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub sha256: Option<String>,
    /// Where the bytes are (`store`); none for other portals' files.
    pub blob: Option<String>,
    pub version: i64,
    #[serde(default)]
    pub versions: Vec<Version>,
    /// When these bytes came, and who brought them.
    pub bytes_at: DateTime,
    pub bytes_by: String,
    /// Counts every change, so two people cannot overwrite each other.
    pub rev: i64,
    pub folder: Option<String>,
    /// `private` (the person who uploaded it and the admins), `team` or `public` (anyone with its address).
    pub visibility: String,
    pub public_key: Option<String>,
    /// When its public address stops working. It always does: a person says for how long.
    #[serde(default)]
    pub public_until: Option<DateTime>,
    /// How often someone opened that address.
    #[serde(default)]
    pub public_opens: i64,
    pub note: Option<String>,
    /// Who uploaded it; for an upload link, who made the link.
    pub owner: String,
    /// Who sent it through an upload link.
    pub sender: Option<String>,
    /// `upload`, `import`, `link`, `edit` or `portal`.
    pub source: String,
    pub link: Option<String>,
    pub module: Option<String>,
    pub field: Option<String>,
    pub record: Option<String>,
    pub url: Option<String>,
    pub created_at: DateTime,
    pub updated_at: DateTime,
    /// When the last event about it happened (other portals' files).
    pub told_at: Option<DateTime>,
    pub deleted_at: Option<DateTime>,
    pub deleted_by: Option<String>,
    pub delete_reason: Option<String>,
    pub downloads: i64,
    #[serde(default)]
    pub drive: Option<DriveCopy>,
}

pub fn iso(d: DateTime) -> Option<String> {
    d.try_to_rfc3339_string().ok()
}

impl FileRow {
    pub fn own(&self) -> bool {
        self.portal == LIBRARY
    }

    /// As the API shows it.
    pub fn view(&self) -> Value {
        json!({
            "id": self.id, "portal": self.portal, "name": self.name, "mime": self.mime, "kind": self.kind,
            "size": self.size, "width": self.width, "height": self.height, "version": self.version,
            "folder": self.folder, "visibility": self.visibility, "note": self.note, "owner": self.owner,
            "sender": self.sender, "source": self.source, "publicUntil": self.public_until.and_then(iso), "module": self.module, "field": self.field,
            "record": self.record, "url": self.url, "previews": previews(&self.mime),
            "createdAt": iso(self.created_at), "updatedAt": iso(self.updated_at),
            "deletedAt": self.deleted_at.and_then(iso), "deletedBy": self.deleted_by,
            "deleteReason": self.delete_reason, "downloads": self.downloads,
        })
    }
}

/// Who asks: plain members see the team's files and their own; owners and admins see everything.
#[derive(Debug, Clone)]
pub struct Viewer {
    pub email: String,
    pub admin: bool,
}

impl Viewer {
    pub fn sees(&self, f: &FileRow) -> bool {
        self.admin || f.owner == self.email || (f.own() && f.visibility != "private")
    }

    /// Only files of the library change here, by who uploaded them or an admin.
    pub fn changes(&self, f: &FileRow) -> bool {
        f.own() && (self.admin || f.owner == self.email)
    }

    /// The same rule as [`Viewer::sees`], for queries.
    pub fn filter(&self) -> Document {
        if self.admin {
            return doc! {};
        }
        doc! { "$or": [
            { "owner": &self.email },
            { "portal": LIBRARY, "visibility": { "$in": ["team", "public"] } },
        ] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_are_read_from_the_bytes() {
        let t = |b: &[u8], name: &str| sniff(b, b"", name);
        assert_eq!(t(b"\0\0\0\x18ftypisom0000", "a.mp4"), Some("video/mp4"));
        assert_eq!(
            t(b"\0\0\0\x18ftypqt  0000", "a.mov"),
            Some("video/quicktime")
        );
        assert_eq!(t(b"\0\0\0\x18ftypM4A 0000", "a.m4a"), Some("audio/mp4"));
        assert_eq!(t(b"\0\0\0\x18ftypheic0000", "a.heic"), None);
        assert_eq!(t(b"\x1A\x45\xDF\xA3....webm", "a.webm"), Some("video/webm"));
        assert_eq!(t(b"\x1A\x45\xDF\xA3....matroska", "a.mkv"), None);
        assert_eq!(t(b"OggS....", "a.ogg"), Some("audio/ogg"));
        assert_eq!(t(b"RIFF0000WAVEfmt ", "a.wav"), Some("audio/wav"));
        assert_eq!(t(b"ID3\x04", "a.mp3"), Some("audio/mpeg"));
        assert_eq!(t(b"\xFF\xFB\x90", "a.mp3"), Some("audio/mpeg"));
        assert_eq!(t(b"\x1F\x8B\x08\0", "a.gz"), Some("application/gzip"));
        assert_eq!(t(b"PK\x03\x04plain", "a.zip"), Some("application/zip"));
        assert_eq!(
            sniff(b"PK\x03\x04", b"[Content_Types].xml word/", "a.docx"),
            Some(DOCX)
        );
        assert_eq!(
            t(b"\x89PNG\r\n\x1a\n", "renamed.exe"),
            Some("image/png"),
            "the name does not matter"
        );
        assert_eq!(t(b"MZ\x90", "a.pdf"), None);
        assert_eq!(t(b"<html>", "a.html"), None);
    }

    #[test]
    fn kinds_and_formats_follow_the_type() {
        for (key, mime, _) in FORMATS {
            assert!(KINDS.contains(&kind_of(mime)));
            assert_eq!(format_of(mime), Some(*key));
        }
        assert_eq!(promised("Photo.JPEG"), Some("image/jpeg"));
        assert_eq!(promised("noextension"), None);
        assert!(needs_whole("a.csv") && !needs_whole("a.png"));
        assert!(previews("video/mp4") && previews("application/pdf") && !previews("text/csv"));
        assert_eq!(format_of("text/html"), None);
    }
}
