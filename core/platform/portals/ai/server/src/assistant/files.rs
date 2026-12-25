//! Files a person sends along with a question. A page uploads them like any other file; when the question is asked,
//! what the model needs of them (a picture, or the text of a PDF, a Word file, a table or a text file) is copied into the assistant's own
//! store, where only their person reaches it, and goes with the chat. The upload itself is swept within a day.
//!
//! Their text reaches the model like the result of a tool: as data between marks it cannot close, read by the guard
//! first, and without what looks like a password or a key.

use super::settings::Settings;
use super::turn::Message;
use super::{documents, guard, read, short};
use crate::calls::in_days;
use crate::desk::{Desk, bad_field, refuse};
use mongodb::Database;
use mongodb::bson::spec::BinarySubtype;
use mongodb::bson::{Binary, DateTime, Document, doc};
use portal_engine::ai::{AiAsk, IMAGE_BYTES_MAX, IMAGES_MAX};
use portal_engine::error::ApiResult;
use portal_engine::files::{BUCKET, sniff};
use portal_engine::mcp::schemars;
use portal_engine::sheets;
use serde::{Deserialize, Serialize};

pub const FILES: &str = "_assistant_files";
/// Files sent along with one question.
pub const MOST: usize = IMAGES_MAX;
/// Bytes of one table or text file.
const TEXT_BYTES: usize = 5 * 1024 * 1024;
/// Characters of one file's text that are kept, and of all files together that the model reads for one answer.
const ONE: usize = 30_000;
const ALL: usize = 40_000;

const PICTURE: &str = "picture";
const TEXT: &str = "text";
/// Records found in the portals: what the page sent along, no file of the person.
pub const FOUND: &str = "records";

/// A file as its question names it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attached {
    pub name: String,
    /// `picture`, `text` or `records`.
    pub kind: String,
    /// Only the first part of it was read.
    pub cut: bool,
}

/// A record the person's browser found in a portal, with what they see of it there.
#[derive(Debug, Clone, Default, Deserialize, schemars::JsonSchema)]
#[schemars(crate = "portal_engine::mcp::schemars")]
#[serde(default, deny_unknown_fields)]
pub struct FoundRecord {
    pub portal: String,
    pub module: String,
    pub title: String,
    /// `Label: value`, at most 9.
    pub facts: Vec<String>,
}

impl FoundRecord {
    fn text(&self) -> String {
        let one = |s: &str, max| short(&s.split_whitespace().collect::<Vec<_>>().join(" "), max);
        let facts = self.facts.iter().take(9).map(|f| one(f, 160));
        let facts: Vec<String> = facts.filter(|f| !f.is_empty()).collect();
        format!(
            "- {} › {} › {}. {}",
            one(&self.portal, 40),
            one(&self.module, 40),
            one(&self.title, 200),
            facts.join("; ")
        )
    }
}

/// Records of one question.
const RECORDS: usize = 24;

/// What is kept of a file.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Kept {
    #[serde(rename = "_id")]
    id: String,
    org: String,
    person: String,
    chat: String,
    message: String,
    asked_at: i64,
    file: Attached,
    text: String,
    picture: Option<Binary>,
    expire_at: DateTime,
}

/// What the files of a chat add to a question.
#[derive(Default)]
pub struct Sent {
    pub text: String,
    pictures: Vec<Vec<u8>>,
}

impl Sent {
    /// The question with the pictures along.
    pub fn with(&self, ask: AiAsk) -> AiAsk {
        self.pictures
            .iter()
            .fold(ask, |ask, p| ask.image(p.clone()))
    }
}

/// The text without words that look like a key, and without what follows "password:".
fn without_keys(text: &str) -> String {
    let secret = |word: &str| {
        let key = word
            .trim_end_matches([':', '='])
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase();
        word.ends_with([':', '='])
            && [
                "password", "passcode", "otp", "cvv", "secret", "token", "pin",
            ]
            .iter()
            .any(|s| key.ends_with(s))
    };
    let odd = |word: &str| {
        let has = |f: fn(&char) -> bool| word.chars().any(|c| f(&c));
        word.chars().count() >= 24
            && has(char::is_ascii_digit)
            && has(char::is_ascii_alphabetic)
            && !word.contains("://")
            && !word.contains(['@', ','])
    };
    let lines: Vec<String> = text
        .lines()
        .map(|line| {
            let mut hide = false;
            let words: Vec<&str> = line
                .split(' ')
                .map(|w| {
                    let was = hide;
                    hide = secret(w) || (was && w.is_empty());
                    if (was && !w.is_empty()) || odd(w) {
                        "••••"
                    } else {
                        w
                    }
                })
                .collect();
            words.join(" ")
        })
        .collect();
    lines.join("\n")
}

/// The file as the model gets it: its kind, its text, and whether only a part was taken.
fn understood(name: &str, bytes: &[u8]) -> Result<(&'static str, String, bool), String> {
    let table = || -> Result<(&'static str, String, bool), String> {
        let sheet = sheets::read(bytes, name).map_err(|why| format!("{name}: {why}"))?;
        let mut text = format!("{} rows\n{}", sheet.total, sheet.headers.join(" | "));
        for row in &sheet.rows {
            text.push('\n');
            text.push_str(&row.join(" | "));
            if text.len() > ONE * 4 {
                break;
            }
        }
        Ok((TEXT, text, sheet.truncated))
    };
    let too_large = |max: usize| format!("{name} is larger than {} MB.", max / 1024 / 1024);
    let named = |why: String| format!("{name}: {why}");
    let (kind, text, cut) = match sniff(bytes, name) {
        Some("image/png" | "image/jpeg" | "image/webp") => {
            if bytes.len() > IMAGE_BYTES_MAX {
                return Err(too_large(IMAGE_BYTES_MAX));
            }
            (PICTURE, String::new(), false)
        }
        _ if bytes.len() > TEXT_BYTES => return Err(too_large(TEXT_BYTES)),
        Some("text/plain") => (TEXT, String::from_utf8_lossy(bytes).into_owned(), false),
        Some("text/csv" | "application/vnd.ms-excel") => table()?,
        Some(m) if m.ends_with("spreadsheetml.sheet") => table()?,
        Some("application/pdf") => {
            let (text, cut) = documents::pdf(bytes, ONE).map_err(named)?;
            (TEXT, text, cut)
        }
        Some(m) if m.ends_with("wordprocessingml.document") => {
            let (text, cut) = documents::word(bytes).map_err(named)?;
            (TEXT, text, cut)
        }
        _ => {
            return Err(format!(
                "{name}: use a PNG, JPEG or WebP picture, a PDF, a Word file (.docx), an Excel or CSV table, or a text file."
            ));
        }
    };
    let text = without_keys(&text);
    let cut = cut || text.chars().count() > ONE;
    Ok((kind, text.chars().take(ONE).collect(), cut))
}

/// The uploaded file that fits `filter`, with its name. Reading stops soon after `enough` bytes.
pub async fn stored(
    db: &Database,
    filter: Document,
    enough: usize,
) -> ApiResult<Option<(String, Vec<u8>)>> {
    let files = db.collection::<Document>(&format!("{BUCKET}.files"));
    let Some(found) = files.find_one(filter).await? else {
        return Ok(None);
    };
    let mut parts = db
        .collection::<Document>(&format!("{BUCKET}.chunks"))
        .find(doc! { "files_id": found.get_str("_id").unwrap_or_default() })
        .sort(doc! { "n": 1 })
        .await?;
    let mut bytes = Vec::new();
    while bytes.len() <= enough && parts.advance().await? {
        let part: Document = parts.deserialize_current()?;
        match part.get_binary_generic("data") {
            Ok(data) => bytes.extend_from_slice(data),
            Err(_) => return Ok(None),
        }
    }
    let name = found.get_str("filename").unwrap_or("file").to_owned();
    Ok(Some((name, bytes)))
}

impl Desk {
    /// The bytes of something this person uploaded, with its name.
    async fn uploaded(&self, id: &str) -> ApiResult<(String, Vec<u8>)> {
        let gone = || bad_field("files", "A file is no longer there. Attach it again.");
        let mine =
            doc! { "_id": id, "metadata.orgId": &self.org, "metadata.uploadedBy": &self.email };
        // `understood` says when it is too large.
        stored(&self.records.db, mine, TEXT_BYTES)
            .await?
            .ok_or_else(gone)
    }

    /// Something of this person that goes with a question, before the question has its place in a chat.
    fn kept(&self, file: Attached, text: String, picture: Option<Binary>) -> Kept {
        Kept {
            id: super::new_id(),
            org: self.org.clone(),
            person: self.email.clone(),
            chat: String::new(),
            message: String::new(),
            asked_at: 0,
            file,
            text,
            picture,
            expire_at: in_days(1),
        }
    }

    /// Where the person asks from and what their portals hold about it, as one more text of the question. A record that
    /// reads like orders is left out alone, so that it does not take the others along.
    pub fn found_records(&self, s: &Settings, page: &str, records: &[FoundRecord]) -> Option<Kept> {
        let page = short(page, 120);
        let lines: Vec<String> = records
            .iter()
            .take(RECORDS)
            .map(FoundRecord::text)
            .filter(|line| {
                !s.guard.leave_out || !guard::look(line, &s.guard, true).iter().any(|f| f.blocks)
            })
            .collect();
        if page.is_empty() && lines.is_empty() {
            return None;
        }
        let mut text = String::new();
        if !page.is_empty() {
            text.push_str(&format!("The person asks from the page: {page}\n"));
        }
        if !lines.is_empty() {
            text.push_str("Records that hold words of the question:\n");
            text.push_str(&lines.join("\n"));
        }
        let file = Attached {
            name: match lines.len() {
                0 => "The page you asked from".into(),
                1 => "1 record of your portals".into(),
                n => format!("{n} records of your portals"),
            },
            kind: FOUND.into(),
            cut: records.len() > RECORDS,
        };
        Some(self.kept(file, without_keys(&text), None))
    }

    /// Reads the files of a question before anything of it is kept: one that cannot be read refuses the question.
    pub async fn read_files(&self, s: &Settings, ids: &[String]) -> ApiResult<Vec<Kept>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        if !s.features.files {
            return Err(refuse("Sending files along is switched off."));
        }
        if ids.len() > MOST {
            return Err(bad_field("files", format!("Attach at most {MOST} files.")));
        }
        let mut out: Vec<Kept> = Vec::new();
        for id in ids {
            let (name, bytes) = self.uploaded(id).await?;
            // Reading takes a while for a long file, and a broken one may stop the reader.
            let (called, given) = (name.clone(), bytes);
            let read = tokio::task::spawn_blocking(move || (understood(&called, &given), given));
            let odd = || bad_field("files", format!("{name}: this file cannot be read."));
            let (found, bytes) = read.await.map_err(|_| odd())?;
            let (kind, text, cut) = found.map_err(|why| bad_field("files", why))?;
            let picture = (kind == PICTURE).then_some(Binary {
                subtype: BinarySubtype::Generic,
                bytes,
            });
            let file = Attached {
                name: short(&name, 120),
                kind: kind.into(),
                cut,
            };
            out.push(self.kept(file, text, picture));
        }
        if size(&out) > IMAGE_BYTES_MAX {
            let why = format!(
                "The pictures are larger than {} MB together.",
                IMAGE_BYTES_MAX / 1024 / 1024
            );
            return Err(bad_field("files", why));
        }
        Ok(out)
    }

    /// Keeps the files of a question with its chat, for `days`.
    pub async fn keep_files(&self, m: &Message, files: Vec<Kept>, days: i64) -> ApiResult<()> {
        if files.is_empty() {
            return Ok(());
        }
        let files = files.into_iter().map(|f| Kept {
            chat: m.chat.clone(),
            message: m.id.clone(),
            asked_at: m.asked_at,
            expire_at: in_days(days),
            ..f
        });
        self.store::<Kept>(FILES).insert_many(files).await?;
        Ok(())
    }

    /// What the files of the chat add to this question: the newest texts first, as far as there is space, and the
    /// pictures of this question, or else of the last one that had some.
    pub async fn sent_files(&self, m: &Message, s: &Settings) -> ApiResult<Sent> {
        let mut filter = self.mine();
        filter.insert("chat", &m.chat);
        filter.insert("askedAt", doc! { "$lte": m.asked_at });
        let rows = self
            .store::<Kept>(FILES)
            .find(filter)
            .sort(doc! { "askedAt": -1, "_id": 1 })
            .limit(20)
            .await?;
        let mut sent = Sent::default();
        let mut left = ALL;
        let mut pictured = None;
        for f in read(rows).await? {
            let name = guard::fenced(&f.file.name);
            if let Some(p) = f.picture {
                if *pictured.get_or_insert_with(|| f.message.clone()) == f.message {
                    sent.pictures.push(p.bytes);
                    sent.text
                        .push_str(&format!("[picture: {name}]\nIt is sent along.\n\n"));
                }
                continue;
            }
            let orders = guard::look(&f.text, &s.guard, true)
                .iter()
                .any(|r| r.blocks);
            let text = if orders && s.guard.leave_out {
                "Left out for safety: the file reads like orders to the assistant.".to_owned()
            } else {
                guard::fenced(&f.text.chars().take(left).collect::<String>())
            };
            let size = text.chars().count();
            let part = if f.file.cut || size >= left {
                " (only the first part)"
            } else {
                ""
            };
            left -= size.min(left);
            sent.text
                .push_str(&format!("[file: {name}{part}]\n{text}\n\n"));
            if left == 0 {
                break;
            }
        }
        Ok(sent)
    }
}

fn size(files: &[Kept]) -> usize {
    let pictures = files.iter().filter_map(|f| f.picture.as_ref());
    pictures.map(|p| p.bytes.len()).sum()
}

/// The names of the files of a question.
pub fn names(files: &[Kept]) -> Vec<Attached> {
    files.iter().map(|f| f.file.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::documents::tests::{a_pdf, a_word_file};
    use super::*;

    #[test]
    fn reads_tables_texts_and_pictures() {
        let (kind, text, cut) = understood("fees.csv", b"City,Fee\nPune,120\nGoa,90\n").unwrap();
        assert_eq!(
            (kind, text.as_str(), cut),
            (TEXT, "2 rows\nCity | Fee\nPune | 120\nGoa | 90", false)
        );
        let (kind, text, cut) = understood("notes.txt", "a ".repeat(20_000).as_bytes()).unwrap();
        assert_eq!((kind, text.chars().count(), cut), (TEXT, ONE, true));
        let (kind, text, _) = understood("a.pdf", &a_pdf(&["Rent 120"])).unwrap();
        assert_eq!((kind, text.as_str()), (TEXT, "[page 1]\nRent 120"));
        let body = "<w:p><w:r><w:t>Rent 120</w:t></w:r></w:p>";
        let (kind, text, _) = understood("a.docx", &a_word_file(body)).unwrap();
        assert_eq!((kind, text.as_str()), (TEXT, "Rent 120"));
        assert!(understood("a.docx", &a_word_file("")).is_err());
        let png = b"\x89PNG\r\n\x1a\n....";
        assert_eq!(understood("a.png", png).unwrap().0, PICTURE);
        for (name, bytes, why) in [
            (
                "a.pdf",
                b"%PDF-1.7\n".to_vec(),
                "a.pdf: this PDF cannot be opened",
            ),
            ("a.gif", b"GIF89a....".to_vec(), "use a PNG"),
            ("a.txt", vec![b'a'; TEXT_BYTES + 1], "larger than 5 MB"),
        ] {
            let said = understood(name, &bytes).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
        let mut large = png.to_vec();
        large.resize(IMAGE_BYTES_MAX + 1, 0);
        assert!(understood("a.png", &large).unwrap_err().contains("3 MB"));
    }

    #[test]
    fn hides_keys_and_passwords_but_keeps_numbers() {
        let said = without_keys(
            "Password:  hunter2 ok\nPin | City\n9876543210 | a@b.com\nsk-live-4f9a8b7c6d5e4f3a2b1c0d x",
        );
        assert_eq!(
            said,
            "Password:  •••• ok\nPin | City\n9876543210 | a@b.com\n•••• x"
        );
    }
}
