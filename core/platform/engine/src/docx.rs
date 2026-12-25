//! A small Word file (.docx) with nothing but headings, paragraphs and list items: a transcript, a contract to go on
//! working on. A .docx is a ZIP of XML parts; the parts here are stored without compression, so no library is needed
//! for either. Unlike the PDF writer it takes the letters of every script.

use crate::pdf::{Block, Kind};

const TYPES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
const RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;

/// The type Word files are served with.
pub const MIME: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";

/// Text as XML, without the control characters XML 1.0 forbids.
fn xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 0x20 && c != '\t' => {}
            '\u{fffe}' | '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

fn run(text: &str, bold: bool) -> String {
    let lines: Vec<String> = text
        .split('\n')
        .map(|l| format!("<w:t xml:space=\"preserve\">{}</w:t>", xml(l)))
        .collect();
    format!(
        "<w:r>{}{}</w:r>",
        if bold { "<w:rPr><w:b/></w:rPr>" } else { "" },
        lines.join("<w:br/>")
    )
}

/// One block as a paragraph: a heading is bold, an item starts with its marker and hangs behind it.
fn paragraph(block: &Block) -> String {
    let mut out = String::from("<w:p>");
    if let Kind::Item(marker) = &block.kind {
        out.push_str("<w:pPr><w:tabs><w:tab w:val=\"left\" w:pos=\"720\"/></w:tabs><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr>");
        out.push_str(&run(marker, false));
        out.push_str("<w:r><w:tab/></w:r>");
    }
    let heading = block.kind == Kind::Heading;
    for r in block.runs.iter().filter(|r| !r.text.is_empty()) {
        out.push_str(&run(&r.text, r.bold || heading));
    }
    out + "</w:p>"
}

fn document(title: &str, blocks: &[Block]) -> String {
    let mut body = format!(
        "<w:p><w:r><w:rPr><w:b/><w:sz w:val=\"32\"/></w:rPr><w:t>{}</w:t></w:r></w:p>",
        xml(title)
    );
    for block in blocks {
        body.push_str(&paragraph(block));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>{body}</w:body></w:document>"
    )
}

/// CRC-32 (IEEE), as ZIP wants it.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for b in bytes {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// A ZIP of stored (uncompressed) entries.
#[allow(clippy::cast_possible_truncation)]
fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut directory: Vec<u8> = Vec::new();
    for (name, bytes) in entries {
        let offset = out.len() as u32;
        // Version 2.0, no flags, stored, 1 January 1980; then the checksum, both sizes and the name's length.
        let mut common: Vec<u8> = Vec::new();
        for n in [20_u16, 0, 0, 0, 0x21] {
            common.extend(n.to_le_bytes());
        }
        for n in [crc32(bytes), bytes.len() as u32, bytes.len() as u32] {
            common.extend(n.to_le_bytes());
        }
        common.extend((name.len() as u16).to_le_bytes());
        common.extend(0_u16.to_le_bytes());
        out.extend(b"PK\x03\x04");
        out.extend(&common);
        out.extend(name.as_bytes());
        out.extend(*bytes);
        directory.extend(b"PK\x01\x02");
        directory.extend(20_u16.to_le_bytes());
        directory.extend(&common);
        // No comment, first disk, no attributes.
        directory.extend([0_u8; 10]);
        directory.extend(offset.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend(&directory);
    out.extend(b"PK\x05\x06");
    out.extend([0_u8; 4]);
    for _ in 0..2 {
        out.extend((entries.len() as u16).to_le_bytes());
    }
    out.extend((directory.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0_u8; 2]);
    out
}

/// The file: `title`, then one paragraph for each block.
pub fn word_file(title: &str, blocks: &[Block]) -> Vec<u8> {
    zip(&[
        ("[Content_Types].xml", TYPES.as_bytes()),
        ("_rels/.rels", RELS.as_bytes()),
        ("word/document.xml", document(title, blocks).as_bytes()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pdf::Run;

    #[test]
    fn the_checksum_is_crc_32() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn a_word_file_is_a_zip_with_escaped_text() {
        let block = |kind, runs: &[(&str, bool)]| Block {
            kind,
            runs: runs
                .iter()
                .map(|(text, bold)| Run {
                    text: (*text).into(),
                    bold: *bold,
                })
                .collect(),
        };
        let file = word_file(
            "Ticket <1>",
            &[
                block(
                    Kind::Text,
                    &[("Asha", true), ("Two\nlines & \u{1}more", false)],
                ),
                block(Kind::Text, &[("\"plain\"", false), ("", true)]),
                block(Kind::Heading, &[("Rent", false)]),
                block(Kind::Item("1.".into()), &[("किराया", false)]),
            ],
        );
        assert!(file.starts_with(b"PK\x03\x04"));
        let text = String::from_utf8_lossy(&file);
        assert!(text.contains("Ticket &lt;1&gt;"));
        assert!(text.contains("<w:br/>"), "a new line stays a new line");
        assert!(text.contains("lines &amp; more"));
        assert!(text.contains("&quot;plain&quot;"));
        assert!(text.contains("<w:b/></w:rPr><w:t xml:space=\"preserve\">Rent<"));
        assert!(text.contains(">1.</w:t></w:r><w:r><w:tab/></w:r>"));
        assert!(text.contains("किराया"), "every script is written");
        // The end record names the three parts and where their directory starts.
        let end = &file[file.len() - 22..];
        assert_eq!(&end[..4], b"PK\x05\x06");
        assert_eq!(u16::from_le_bytes([end[10], end[11]]), 3);
        let start = u32::from_le_bytes([end[16], end[17], end[18], end[19]]) as usize;
        assert_eq!(&file[start..start + 4], b"PK\x01\x02");
        let size = u32::from_le_bytes([end[12], end[13], end[14], end[15]]) as usize;
        assert_eq!(start + size + 22, file.len());
    }
}
