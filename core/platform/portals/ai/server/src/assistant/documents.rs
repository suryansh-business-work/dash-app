//! The text of a PDF or a Word file. Both come from people and may be broken or made to grow without end when they
//! are unpacked, so every part is unpacked with a limit and reading stops once there is enough text.

use lopdf::{Document, LoadOptions};
use quick_xml::events::Event;
use std::io::{Cursor, Read};

/// Bytes one part of a file may unpack to.
const UNPACKED: usize = 16 * 1024 * 1024;
/// Pages that are read of a PDF.
const PAGES: usize = 200;

/// The text of a PDF, page by page, until there are `enough` characters, and whether some was left.
pub fn pdf(bytes: &[u8], enough: usize) -> Result<(String, bool), String> {
    let options = LoadOptions {
        max_decompressed_size: Some(UNPACKED),
        ..LoadOptions::default()
    };
    let doc = Document::load_mem_with_options(bytes, options)
        .map_err(|_| "this PDF cannot be opened. It may be broken or locked with a password.")?;
    let pages: Vec<u32> = doc.get_pages().into_keys().collect();
    let (mut text, mut words, mut read) = (String::new(), false, 0);
    for page in pages.iter().take(PAGES) {
        if text.chars().count() > enough {
            break;
        }
        // A piece in a font that cannot be read is left out, not the whole page.
        let pieces = doc.extract_text_chunks_with_limit(&[*page], UNPACKED);
        let said: String = pieces.into_iter().filter_map(Result::ok).collect();
        let lines: Vec<&str> = said.lines().map(str::trim).collect();
        let said = lines.join("\n");
        words |= said.chars().any(char::is_alphanumeric);
        text.push_str(&format!("[page {page}]\n{}\n", said.trim()));
        read += 1;
    }
    if !words {
        return Err(
            "there is no text in this PDF. If it is a scan, send a picture of the page.".into(),
        );
    }
    Ok((text.trim_end().to_owned(), read < pages.len()))
}

/// The text of a Word file: a line for each paragraph, the cells of a table one after the other.
pub fn word(bytes: &[u8]) -> Result<(String, bool), String> {
    let broken = || "this Word file cannot be read. It may be broken.".to_owned();
    let mut parts = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| broken())?;
    let part = parts.by_name("word/document.xml").map_err(|_| broken())?;
    let mut xml = Vec::new();
    part.take(UNPACKED as u64 + 1)
        .read_to_end(&mut xml)
        .map_err(|_| broken())?;
    let cut = xml.len() > UNPACKED;
    let xml = String::from_utf8_lossy(&xml);
    let mut reader = quick_xml::Reader::from_str(&xml);
    let (mut text, mut shown) = (String::new(), false);
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => shown = e.name().as_ref() == "w:t",
            Ok(Event::Text(e)) if shown => text.push_str(&e),
            Ok(Event::GeneralRef(e)) if shown => {
                let one = quick_xml::escape::unescape(&format!("&{};", &*e))
                    .map(std::borrow::Cow::into_owned)
                    .unwrap_or_default();
                text.push_str(&one);
            }
            Ok(Event::Empty(e)) => match e.name().as_ref() {
                "w:tab" => text.push('\t'),
                "w:br" | "w:cr" => text.push('\n'),
                _ => {}
            },
            Ok(Event::End(e)) => {
                shown = false;
                if e.name().as_ref() == "w:p" {
                    text.push('\n');
                }
            }
            Ok(Event::Eof) => break,
            // The end of a part that was cut is no mistake.
            Err(_) if cut => break,
            Err(_) => return Err(broken()),
            Ok(_) => {}
        }
    }
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let text = lines.join("\n").trim().to_owned();
    if text.is_empty() {
        return Err("there is no text in this Word file.".into());
    }
    Ok((text, cut))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use lopdf::{Stream, dictionary};
    use std::io::Write;

    /// A PDF with one line of text on each page.
    pub fn a_pdf(pages: &[&str]) -> Vec<u8> {
        let mut doc = Document::with_version("1.5");
        let tree = doc.new_object_id();
        let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica", "Encoding" => "WinAnsiEncoding" });
        let kids: Vec<lopdf::Object> = pages
            .iter()
            .map(|line| {
                let draw = format!("BT /F1 12 Tf 50 700 Td ({line}) Tj ET");
                let content = doc.add_object(Stream::new(dictionary! {}, draw.into_bytes()));
                doc.add_object(dictionary! {
                    "Type" => "Page", "Parent" => tree, "Contents" => content,
                    "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
                })
                .into()
            })
            .collect();
        let count = i64::try_from(pages.len()).unwrap();
        doc.objects.insert(
            tree,
            dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into(),
        );
        let root = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
        doc.trailer.set("Root", root);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    /// A Word file with this inside its body.
    pub fn a_word_file(body: &str) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let plain = zip::write::SimpleFileOptions::default();
        for (name, xml) in [
            ("[Content_Types].xml", "<Types/>".to_owned()),
            (
                "word/document.xml",
                format!("<w:document xmlns:w=\"w\"><w:body>{body}</w:body></w:document>"),
            ),
        ] {
            zip.start_file(name, plain).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn reads_a_pdf_page_by_page_until_there_is_enough() {
        let file = a_pdf(&["The rent is 120000", "Eleven months"]);
        assert_eq!(
            pdf(&file, 1000).unwrap(),
            (
                "[page 1]\nThe rent is 120000\n[page 2]\nEleven months".into(),
                false
            )
        );
        assert_eq!(
            pdf(&file, 5).unwrap(),
            ("[page 1]\nThe rent is 120000".into(), true)
        );
        assert!(pdf(&a_pdf(&[""]), 9).unwrap_err().contains("a scan"));
        assert!(
            pdf(b"%PDF-1.7\n", 9)
                .unwrap_err()
                .contains("cannot be opened")
        );
    }

    #[test]
    fn reads_the_words_of_a_word_file_and_nothing_else() {
        let file = a_word_file(
            "<w:p><w:pPr><w:jc/></w:pPr><w:r><w:t>Rent &amp; </w:t></w:r><w:r><w:t>deposit</w:t><w:tab/><w:t>3</w:t><w:br/><w:t>months</w:t></w:r></w:p>\
             <w:p><w:r><w:instrText>PAGE</w:instrText></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>Pune</w:t></w:r></w:p></w:tc></w:tr></w:tbl>",
        );
        assert_eq!(
            word(&file).unwrap(),
            ("Rent & deposit\t3\nmonths\n\nPune".into(), false)
        );
        assert!(
            word(&a_word_file("<w:p/>"))
                .unwrap_err()
                .contains("no text")
        );
        for bad in [
            b"PK\x03\x04".to_vec(),
            a_word_file("<w:p></w:r>"),
            a_word_file("").split_off(40),
        ] {
            assert!(word(&bad).unwrap_err().contains("cannot be read"));
        }
    }

    #[test]
    fn stops_where_a_part_unpacks_to_too_much() {
        let long = format!("<w:p><w:r><w:t>Start{}", " ".repeat(UNPACKED));
        let (text, cut) = word(&a_word_file(&long)).unwrap();
        assert!(text.starts_with("Start") && cut);
    }
}
