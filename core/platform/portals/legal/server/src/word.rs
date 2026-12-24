//! A legal text as a Word file: the same paper as the PDF, without the pictures of the signatures.

use crate::pdf::Sheet;
use portal_engine::docx::word_file;
use portal_engine::pdf::{Block, Kind, Run};

fn block(kind: Kind, text: &str) -> Block {
    let run = Run {
        text: text.to_owned(),
        bold: false,
    };
    Block {
        kind,
        runs: vec![run],
    }
}

fn line(text: &str) -> Block {
    block(Kind::Text, text)
}

pub fn render(s: &Sheet) -> Vec<u8> {
    let facts = [&s.organization, &s.number, &s.banner].into_iter();
    let mut all: Vec<Block> = facts
        .chain(&s.facts)
        .filter(|t| !t.is_empty())
        .map(|t| line(t))
        .collect();
    all.extend(s.body.iter().cloned());
    if !s.signatures.is_empty() {
        all.push(block(Kind::Heading, "Signatures"));
        all.extend(s.signatures.iter().map(|p| line(&p.lines.join("\n"))));
        all.push(line(&s.proof));
    }
    word_file(&s.title, &all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html::blocks;
    use crate::pdf::Signed;

    #[test]
    fn the_word_file_has_the_facts_the_wording_and_who_signed() {
        let mut s = Sheet {
            organization: "Acme".into(),
            title: "Office lease".into(),
            number: "CTR-000001".into(),
            facts: vec!["With: Landlord LLP".into()],
            banner: "Draft, not signed".into(),
            body: blocks("<h2>Rent</h2><ol><li>1000 a month</li></ol>"),
            proof: "SHA-256 of what was signed: abc".into(),
            ..Sheet::default()
        };
        let read = |s: &Sheet| String::from_utf8_lossy(&render(s)).into_owned();
        let draft = read(&s);
        for part in [
            "Office lease",
            "Acme",
            "With: Landlord LLP",
            "Draft, not signed",
            "Rent",
            "1000 a month",
        ] {
            assert!(draft.contains(part), "{part}");
        }
        assert!(!draft.contains("Signatures"));
        s.banner = String::new();
        s.signatures = vec![Signed {
            image: None,
            lines: vec!["Nisha Rao".into(), "Counsel".into()],
        }];
        let signed = read(&s);
        for part in ["Signatures", "Nisha Rao", "Counsel", "SHA-256"] {
            assert!(signed.contains(part), "{part}");
        }
        assert!(!signed.contains("Draft"));
    }
}
