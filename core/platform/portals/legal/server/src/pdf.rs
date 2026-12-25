//! A legal text as a PDF: the organization, the title and number, the wording, and a signature page with who
//! signed, when and how, written with the engine's PDF writer.

use portal_engine::pdf::{Block, Image, Pdf, Printed};

/// One person's row on the signature page.
#[derive(Debug, Clone, Default)]
pub struct Signed {
    pub image: Option<Image>,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Sheet {
    pub organization: String,
    pub title: String,
    pub number: String,
    /// Facts under the title: "With: Landlord LLP".
    pub facts: Vec<String>,
    /// Printed at the foot of every page ("Draft, not signed"); empty for none.
    pub banner: String,
    pub body: Vec<Block>,
    pub signatures: Vec<Signed>,
    /// Printed under the signatures: the wording's fingerprint.
    pub proof: String,
}

fn signatures(p: &mut Pdf, s: &Sheet) -> Printed {
    p.turn();
    p.line("Signatures", true, 14.0)?;
    p.line(&format!("{} {}", s.title, s.number), false, 10.0)?;
    for person in &s.signatures {
        p.rule();
        if let Some(image) = &person.image {
            p.image(image);
        }
        for (i, text) in person.lines.iter().enumerate() {
            p.line(text, i == 0, 10.0)?;
        }
    }
    p.rule();
    p.line(&s.proof, false, 8.0)
}

/// The PDF's bytes, or the first letter it cannot print.
pub fn render(s: &Sheet) -> Printed<Vec<u8>> {
    let mut p = Pdf::new();
    p.line(&s.organization, false, 10.0)?;
    p.line(&s.title, true, 18.0)?;
    for fact in std::iter::once(&s.number).chain(&s.facts) {
        p.line(fact, false, 10.0)?;
    }
    p.rule();
    for block in &s.body {
        p.block(block)?;
    }
    if !s.signatures.is_empty() {
        signatures(&mut p, s)?;
    }
    p.finish(&s.number, &s.banner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::blocks;

    fn sheet(body: &str) -> Sheet {
        Sheet {
            organization: "Acme".into(),
            title: "Office lease (2026)".into(),
            number: "CTR-000001".into(),
            facts: vec!["With: Landlord LLP".into()],
            body: blocks(body),
            ..Sheet::default()
        }
    }

    fn pages(pdf: &[u8]) -> usize {
        pdf.windows(12).filter(|w| w == b"/Type /Page ").count()
    }

    fn has(pdf: &[u8], text: &str) -> bool {
        pdf.windows(text.len()).any(|w| w == text.as_bytes())
    }

    #[test]
    fn prints_the_wording_under_its_title_and_facts() {
        let pdf = render(&sheet("<h2>Rent</h2><p>Rs (100) a <b>month</b></p>")).unwrap();
        assert_eq!(pages(&pdf), 1);
        for text in [
            "(Acme) Tj",
            "(Office) Tj",
            "(Landlord) Tj",
            "(month) Tj",
            "Page 1 of 1",
        ] {
            assert!(has(&pdf, text), "{text}");
        }
        assert_eq!(render(&sheet("नमस्ते")), Err('न'));
    }

    #[test]
    fn adds_a_signature_page_with_the_images() {
        let mut s = sheet("Text");
        s.banner = "Draft, not signed".into();
        s.proof = "Fingerprint abc".into();
        s.signatures = vec![Signed {
            image: Some((b"\xFF\xD8\xFFJPEGDATA".to_vec(), 520, 160)),
            lines: vec!["Asha Rao".into(), "Signed 2026-01-02".into()],
        }];
        let pdf = render(&s).unwrap();
        assert_eq!(pages(&pdf), 2);
        for text in ["/DCTDecode", "JPEGDATA", "/I1 Do", "(Draft, not signed) Tj"] {
            assert!(has(&pdf, text), "{text}");
        }
    }
}
