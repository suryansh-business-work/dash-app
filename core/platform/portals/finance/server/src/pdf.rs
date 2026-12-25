//! A small PDF writer: A4 pages of text and lines in the two Helvetica fonts every reader has, so no font or library
//! is shipped. It writes Western letters only; a document with others (a Hindi or Arabic name) is refused with a
//! message that says to print the page instead, never printed with wrong letters.

use crate::billing::minor;
use crate::documents::{Paper, Party};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use portal_engine::error::{ApiError, ApiResult};
use portal_engine::money::money;

/// How wide each letter from the space to `~` is, in thousandths of the size.
const REGULAR: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];
const BOLD: [u16; 95] = [
    278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722, 722, 667,
    611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611, 611, 278, 278, 556,
    278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556, 500, 389, 280, 389, 584,
];
pub const CANNOT: &str = "This document has letters a PDF made here cannot show. Open it and use Print, then save it as PDF.";

/// A character's byte in the fonts' encoding (WinAnsi), if it has one.
fn byte(c: char) -> Option<u8> {
    Some(match c {
        '\u{20}'..='\u{7e}' | '\u{a1}'..='\u{ff}' => u8::try_from(u32::from(c)).ok()?,
        '\u{a0}' | '\t' | '\u{202f}' => b' ',
        '€' => 0x80,
        '…' => 0x85,
        'Š' => 0x8a,
        'Œ' => 0x8c,
        'Ž' => 0x8e,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' | '−' => 0x96,
        '—' => 0x97,
        '™' => 0x99,
        'š' => 0x9a,
        'œ' => 0x9c,
        'ž' => 0x9e,
        'Ÿ' => 0x9f,
        _ => return None,
    })
}

fn encode(s: &str) -> Vec<u8> {
    // The rupee sign is not in the fonts; "Rs." is how it is written without one.
    s.replace('₹', "Rs. ")
        .chars()
        .map(|c| byte(c).unwrap_or(b'?'))
        .collect()
}

/// Can every letter of `s` be written?
pub fn fits(s: &str) -> bool {
    s.chars()
        .all(|c| matches!(c, '₹' | '\n' | '\r') || byte(c).is_some())
}

#[allow(clippy::cast_precision_loss)]
fn width(bytes: &[u8], size: f32, bold: bool) -> f32 {
    let table = if bold { &BOLD } else { &REGULAR };
    let units: u32 = bytes
        .iter()
        .map(|b| {
            let known = b.checked_sub(32).and_then(|i| table.get(usize::from(i)));
            u32::from(*known.unwrap_or(&600))
        })
        .sum();
    units as f32 * size / 1000.0
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Right,
}

/// Text as it is set: its size, weight and which side of its x it stands on.
#[derive(Clone, Copy)]
struct Type {
    size: f32,
    bold: bool,
    align: Align,
}

const fn left(size: f32, bold: bool) -> Type {
    Type {
        size,
        bold,
        align: Align::Left,
    }
}

const fn right(size: f32, bold: bool) -> Type {
    Type {
        size,
        bold,
        align: Align::Right,
    }
}

const MARGIN: f32 = 40.0;

/// Pages being drawn. `y` goes down from the top, in points.
struct Pdf {
    w: f32,
    h: f32,
    pages: Vec<Vec<u8>>,
    y: f32,
}

impl Pdf {
    fn new(landscape: bool) -> Self {
        let (w, h) = if landscape {
            (842.0, 595.0)
        } else {
            (595.0, 842.0)
        };
        Self {
            w,
            h,
            pages: vec![Vec::new()],
            y: 52.0,
        }
    }

    fn put(&mut self, s: &[u8]) {
        if let Some(p) = self.pages.last_mut() {
            p.extend_from_slice(s);
        }
    }

    /// Starts a new page when `need` points do not fit above the bottom margin; says whether it did.
    fn room(&mut self, need: f32) -> bool {
        if self.y + need <= self.h - MARGIN - 16.0 {
            return false;
        }
        self.pages.push(Vec::new());
        self.y = MARGIN;
        true
    }

    /// One line of text whose baseline is at `self.y`, cut to `max` points.
    fn text(&mut self, x: f32, s: &str, t: Type, max: f32) {
        let mut b = encode(s);
        if width(&b, t.size, t.bold) > max {
            while !b.is_empty() && width(&b, t.size, t.bold) + t.size > max {
                b.pop();
            }
            b.push(0x85);
        }
        let x = if t.align == Align::Right {
            x - width(&b, t.size, t.bold)
        } else {
            x
        };
        let font = if t.bold { 2 } else { 1 };
        let y = self.h - self.y;
        let mut out = format!("BT /F{font} {} Tf {x:.2} {y:.2} Td (", t.size).into_bytes();
        for c in b {
            match c {
                b'(' | b')' | b'\\' => out.extend_from_slice(&[b'\\', c]),
                0x20..=0x7e => out.push(c),
                _ => out.extend_from_slice(format!("\\{c:03o}").as_bytes()),
            }
        }
        out.extend_from_slice(b") Tj ET\n");
        self.put(&out);
    }

    /// Text wrapped to `max` points from `self.y` down, a new page when needed.
    fn paragraph(&mut self, x: f32, s: &str, size: f32, bold: bool, max: f32) {
        for line in wrap(s, size, max) {
            self.room(size + 3.0);
            self.y += size + 3.0;
            self.text(x, &line, left(size, bold), max * 1.2);
        }
    }

    fn rule(&mut self) {
        let y = self.h - self.y;
        let end = self.w - MARGIN;
        self.put(format!("0.8 G 0.6 w {MARGIN} {y:.2} m {end} {y:.2} l S 0 G\n").as_bytes());
    }

    /// The file: every page with "Page x of y" at its foot.
    fn finish(mut self) -> Vec<u8> {
        let count = self.pages.len();
        for i in 0..count {
            let rest = self.pages.split_off(i + 1);
            self.y = self.h - 24.0;
            let label = format!("Page {} of {count}", i + 1);
            self.text(self.w - MARGIN, &label, right(8.0, false), 200.0);
            self.pages.extend(rest);
        }
        let kids: Vec<String> = (0..count).map(|i| format!("{} 0 R", 5 + i * 2)).collect();
        let font = |name: &str| {
            format!(
                "<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>"
            )
            .into_bytes()
        };
        let mut objects: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            format!(
                "<< /Type /Pages /Kids [{}] /Count {count} >>",
                kids.join(" ")
            )
            .into_bytes(),
            font("Helvetica"),
            font("Helvetica-Bold"),
        ];
        for (i, page) in self.pages.iter().enumerate() {
            objects.push(
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",
                    self.w,
                    self.h,
                    6 + i * 2
                )
                .into_bytes(),
            );
            let mut stream = format!("<< /Length {} >>\nstream\n", page.len()).into_bytes();
            stream.extend_from_slice(page);
            stream.extend_from_slice(b"endstream");
            objects.push(stream);
        }
        let mut out: Vec<u8> = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
        for (i, o) in objects.iter().enumerate() {
            table.push_str(&format!("{:010} 00000 n \n", out.len()));
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(o);
            out.extend_from_slice(b"\nendobj\n");
        }
        let at = out.len();
        out.extend_from_slice(table.as_bytes());
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{at}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }
}

/// Breaks text into lines of at most `max` points, between words, or inside a word that is too long on its own.
fn wrap(s: &str, size: f32, max: f32) -> Vec<String> {
    let wide = |t: &str| width(&encode(t), size, false) > max;
    let mut out = Vec::new();
    for para in s.lines() {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let joined = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if !wide(&joined) {
                line = joined;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            for c in word.chars() {
                line.push(c);
                if wide(&line) {
                    line.pop();
                    out.push(std::mem::take(&mut line));
                    line.push(c);
                }
            }
        }
        out.push(line);
    }
    out
}

/// A number without needless zeros: 2, 1.5.
fn plain(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn labelled(label: &str, v: &str) -> String {
    if v.is_empty() {
        String::new()
    } else {
        format!("{label}: {v}")
    }
}

/// The PDF of a document, or [`CANNOT`] when it has letters the fonts lack.
pub fn paper(p: &Paper) -> ApiResult<Vec<u8>> {
    let all = serde_json::to_string(p).map_err(|e| ApiError::internal(&e))?;
    if !fits(&all) {
        return Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, CANNOT));
    }
    let mut d = Pdf::new(false);
    let end = d.w - MARGIN;
    d.y = 58.0;
    d.text(MARGIN, &p.from.name, left(15.0, true), 300.0);
    d.text(end, &p.heading, right(15.0, true), 210.0);
    let top = d.y;
    let void = if p.status == "cancelled" {
        "CANCELLED"
    } else {
        ""
    };
    for (bold, line) in [
        (true, p.number.clone()),
        (false, labelled("Date", &p.issue_date)),
        (false, labelled("Due", &p.due_date)),
        (false, labelled("Reference", &p.reference)),
        (false, labelled("Place of supply", &p.place_of_supply)),
        (true, void.to_owned()),
    ] {
        if !line.is_empty() {
            d.y += 13.0;
            d.text(end, &line, right(9.5, bold), 240.0);
        }
    }
    let aside = d.y;
    d.y = top + 2.0;
    party(&mut d, &p.from);
    d.y = d.y.max(aside) + 14.0;
    d.rule();
    d.y += 14.0;
    d.text(MARGIN, "To", left(8.5, true), 100.0);
    d.y += 14.0;
    d.text(MARGIN, &p.to.name, left(11.0, true), 500.0);
    party(&mut d, &p.to);
    d.y += 20.0;
    lines(&mut d, p);
    sums(&mut d, p);
    for (label, body) in [
        ("How to pay", p.pay_instructions.as_str()),
        ("Pay online", p.payment_url.as_str()),
        ("Notes", p.notes.as_str()),
        ("Terms", p.terms.as_str()),
    ] {
        if !body.trim().is_empty() {
            d.room(34.0);
            d.y += 12.0;
            d.paragraph(MARGIN, label, 9.0, true, 500.0);
            d.paragraph(MARGIN, body.trim(), 9.0, false, end - MARGIN);
        }
    }
    if !p.footer.trim().is_empty() {
        d.room(26.0);
        d.y += 12.0;
        d.paragraph(MARGIN, p.footer.trim(), 8.5, false, end - MARGIN);
    }
    Ok(d.finish())
}

fn party(d: &mut Pdf, p: &Party) {
    let tax = labelled(&p.tax_label, &p.tax_number);
    for line in [&p.address, &p.email, &p.phone, &tax] {
        if !line.is_empty() {
            d.paragraph(MARGIN, line, 9.5, false, 290.0);
        }
    }
}

fn head(d: &mut Pdf, inclusive: bool) {
    d.y += 4.0;
    let end = d.w - MARGIN;
    d.text(MARGIN, "Description", left(8.5, true), 200.0);
    for (x, label) in [
        (310.0, "Qty"),
        (390.0, "Price"),
        (430.0, "Off"),
        (475.0, "Tax"),
        (
            end,
            if inclusive {
                "Amount (tax in)"
            } else {
                "Amount"
            },
        ),
    ] {
        d.text(x, label, right(8.5, true), 90.0);
    }
    d.y += 5.0;
    d.rule();
}

fn lines(d: &mut Pdf, p: &Paper) {
    let end = d.w - MARGIN;
    head(d, p.inclusive);
    for l in &p.lines {
        let name = if l.unit.is_empty() {
            l.description.clone()
        } else {
            format!("{} ({})", l.description, l.unit)
        };
        let name = if l.hsn.is_empty() {
            name
        } else {
            format!("{name}, HSN/SAC {}", l.hsn)
        };
        let rows = wrap(&name, 9.5, 205.0);
        if d.room(rows.iter().map(|_| 12.5).sum::<f32>() + 8.0) {
            head(d, p.inclusive);
        }
        d.y += 14.0;
        let pct = |v: f64| {
            if v > 0.0 {
                format!("{}%", plain(v))
            } else {
                String::new()
            }
        };
        for (x, cell, max) in [
            (310.0, plain(l.quantity), 56.0),
            (390.0, money(l.unit_price, &p.currency), 76.0),
            (430.0, pct(l.discount_pct), 38.0),
            (475.0, pct(l.tax_pct), 42.0),
            (end, money(l.amount, &p.currency), 78.0),
        ] {
            d.text(x, &cell, right(9.5, false), max);
        }
        for (i, row) in rows.iter().enumerate() {
            if i > 0 {
                d.y += 12.5;
            }
            d.text(MARGIN, row, left(9.5, false), 215.0);
        }
        d.y += 4.0;
        d.rule();
    }
}

fn sums(d: &mut Pdf, p: &Paper) {
    let mut rows = vec![("Before tax".to_owned(), p.subtotal, false)];
    if p.discount > 0.0 {
        rows.push(("Discount given".into(), p.discount, false));
    }
    for t in &p.taxes {
        rows.push((format!("{} ({}%)", t.name, plain(t.pct)), t.amount, false));
    }
    if minor(p.round_off) != 0 {
        rows.push(("Round-off".into(), p.round_off, false));
    }
    rows.push(("Total".into(), p.total, true));
    if p.paid > 0.0 {
        rows.push(("Paid".into(), p.paid, false));
        rows.push(("Still due".into(), p.balance, true));
    }
    d.room(rows.iter().map(|_| 15.0).sum::<f32>() + 10.0);
    d.y += 8.0;
    for (label, v, bold) in rows {
        d.y += 15.0;
        d.text(440.0, &label, right(10.0, bold), 200.0);
        let cash = money(v, &p.currency);
        d.text(d.w - MARGIN, &cash, right(10.0, bold), 110.0);
    }
}

/// A column of [`table`]: its heading, its width in points and the side its cells stand on.
pub type Column<'a> = (&'a str, f32, Align);

/// A list on landscape pages: a title, lines of facts, and a table whose header repeats on every page. Letters the
/// fonts lack print as "?": a list is for reading along with the portal, not a document to hand over.
pub fn table(
    title: &str,
    facts: &[String],
    columns: &[Column<'_>],
    rows: &[Vec<String>],
) -> Vec<u8> {
    let mut d = Pdf::new(true);
    d.text(MARGIN, title, left(15.0, true), 700.0);
    for f in facts {
        d.paragraph(MARGIN, f, 9.0, false, 760.0);
    }
    d.y += 10.0;
    let cells = |d: &mut Pdf, texts: &[String], bold: bool| {
        d.y += 13.0;
        let mut x = MARGIN;
        for ((_, w, align), t) in columns.iter().zip(texts) {
            match align {
                Align::Left => d.text(x, t, left(8.5, bold), w - 8.0),
                Align::Right => d.text(x + w - 6.0, t, right(8.5, bold), w - 8.0),
            }
            x += w;
        }
        d.y += 4.0;
        d.rule();
    };
    let header: Vec<String> = columns.iter().map(|(h, _, _)| (*h).to_owned()).collect();
    cells(&mut d, &header, true);
    for r in rows {
        if d.room(17.0) {
            cells(&mut d, &header, true);
        }
        cells(&mut d, r, false);
    }
    d.finish()
}

/// A PDF as a download.
pub fn download(name: &str, bytes: Vec<u8>) -> Response {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    (
        [
            (header::CONTENT_TYPE, "application/pdf".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{safe}.pdf\""),
            ),
            (header::CACHE_CONTROL, "private, no-store".to_owned()),
        ],
        bytes,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::billing::{Line, TaxLine};

    fn sample(lines: usize) -> Paper {
        Paper {
            heading: "TAX INVOICE".into(),
            number: "INV/2627/0001".into(),
            currency: "INR".into(),
            issue_date: "2026-12-19".into(),
            from: Party {
                name: "Acme (India)".into(),
                address: "1 Main Road\nPune".into(),
                email: "hi@acme.com".into(),
                tax_label: "GST number".into(),
                tax_number: "27AAAAA0000A1Z5".into(),
                ..Party::default()
            },
            to: Party {
                name: "Café Zoë".into(),
                ..Party::default()
            },
            lines: (0..lines)
                .map(|i| Line {
                    description: format!(
                        "Line {i} with a name that is long enough to need a second row"
                    ),
                    unit: "h".into(),
                    quantity: 1.5,
                    unit_price: 100.0,
                    discount_pct: 10.0,
                    amount: 135.0,
                    ..Line::default()
                })
                .collect(),
            subtotal: 135.0,
            discount: 15.0,
            taxes: vec![TaxLine {
                name: "GST".into(),
                pct: 18.0,
                taxable: 135.0,
                amount: 24.3,
            }],
            round_off: -0.3,
            total: 159.0,
            paid: 59.0,
            balance: 100.0,
            pay_instructions: "Bank: 1234".into(),
            terms: "Pay in 15 days.".into(),
            footer: "Thank you".into(),
            status: "cancelled".into(),
            ..Paper::default()
        }
    }

    fn text_of(b: &[u8]) -> String {
        b.iter().map(|c| char::from(*c)).collect()
    }

    /// Every offset in the cross-reference table points at its object, so strict readers open the file.
    fn sound(b: &[u8]) {
        let s = text_of(b);
        assert!(s.starts_with("%PDF-1.4") && s.ends_with("%%EOF\n"));
        let bytes_at = |n: usize| text_of(&b[n..(n + 12).min(b.len())]);
        let xref: usize = s
            .rsplit("startxref\n")
            .next()
            .and_then(|t| t.lines().next())
            .and_then(|n| n.parse().ok())
            .unwrap();
        assert!(bytes_at(xref).starts_with("xref"));
        let rows: Vec<String> = text_of(&b[xref..])
            .lines()
            .filter(|l| l.ends_with(" n "))
            .map(str::to_owned)
            .collect();
        assert!(rows.len() >= 6);
        for (i, row) in rows.iter().enumerate() {
            let at: usize = row[..10].parse().unwrap();
            assert!(bytes_at(at).starts_with(&format!("{} 0 obj", i + 1)), "{i}");
        }
    }

    #[test]
    fn draws_a_document() {
        let b = paper(&sample(2)).unwrap();
        sound(&b);
        let s = text_of(&b);
        for part in [
            "(TAX INVOICE)",
            "(INV/2627/0001)",
            "(Acme \\(India\\))",
            "(Caf\\351 Zo\\353)",
            "(Rs. 159)",
            "(-Rs. 0.30)",
            "(Still due)",
            "(CANCELLED)",
            "(GST number: 27AAAAA0000A1Z5)",
            "(Page 1 of 1)",
        ] {
            assert!(s.contains(part), "{part}");
        }
    }

    #[test]
    fn long_documents_go_on_with_their_heading() {
        let b = paper(&sample(60)).unwrap();
        sound(&b);
        let s = text_of(&b);
        assert!(s.matches("(Description)").count() > 2);
        assert!(s.contains("(Page 2 of "));
    }

    #[test]
    fn refuses_letters_it_cannot_write() {
        let mut p = sample(1);
        p.to.name = "आशा".into();
        assert_eq!(paper(&p).unwrap_err().message, CANNOT);
        assert!(fits("€ – “x” …\tŠŒŽ‘’•™šœžŸ—") && !fits("漢"));
        assert_eq!(encode("漢"), b"?");
    }

    #[test]
    fn tables_cut_wide_cells_and_repeat_the_header() {
        let rows = vec![vec!["a".repeat(200), "₹5".into()]; 60];
        let b = table(
            "Payments",
            &["60 payments".into()],
            &[("Who", 200.0, Align::Left), ("Total", 100.0, Align::Right)],
            &rows,
        );
        sound(&b);
        assert!(text_of(&b).matches("(Who)").count() > 1);
        assert_eq!(wrap(&"w".repeat(50), 10.0, 60.0).concat().len(), 50);
        let r = download("INV/1 \"x\"", vec![1]);
        assert_eq!(
            r.headers()["content-disposition"],
            "attachment; filename=\"INV-1--x-.pdf\""
        );
    }
}
