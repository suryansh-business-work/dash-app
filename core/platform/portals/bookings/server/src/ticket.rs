//! Tickets: a page for each person with their code as a QR code, as a PDF, and the visit as a calendar file.
//!
//! A ticket's code is 16 clear letters and digits, which is exactly what the smallest QR code (version 1, 21 by 21,
//! quarter of it may be unreadable) holds, so the encoder here knows that one size and nothing else.

use crate::bookings::Booking;
use crate::cx::{DAY, Read, Rec, iso};
use crate::notices;
use crate::price;
use crate::setup::Setup;
use portal_engine::error::ApiResult;
use portal_engine::pdf::{Pdf, or_print};

pub const SIZE: usize = 21;
/// Dark modules, row by row.
pub type Matrix = [[bool; SIZE]; SIZE];

const ALPHABET: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
/// Version 1 with level Q: 13 codewords of data and 13 to repair it.
const DATA: usize = 13;
const REPAIR: usize = 13;

/// Multiplies in the field the repair codewords are counted in.
fn times(a: u8, b: u8) -> u8 {
    let (mut a, mut out) = (u16::from(a), 0_u16);
    for bit in 0..8 {
        if b >> bit & 1 == 1 {
            out ^= a;
        }
        a <<= 1;
        if a & 0x100 != 0 {
            a ^= 0x11D;
        }
    }
    u8::try_from(out & 0xFF).unwrap_or(0)
}

/// The repair codewords of `data`.
fn repair(data: &[u8; DATA]) -> [u8; REPAIR] {
    // The polynomial (x - 1)(x - 2)(x - 4)… without its leading 1, highest power first.
    let mut poly = [0_u8; REPAIR];
    poly[REPAIR - 1] = 1;
    let mut root = 1_u8;
    for _ in 0..REPAIR {
        for i in 0..REPAIR {
            let next = poly.get(i + 1).copied().unwrap_or(0);
            poly[i] = times(poly[i], root) ^ next;
        }
        root = times(root, 2);
    }
    let mut rest = [0_u8; REPAIR];
    for d in data {
        let lead = d ^ rest[0];
        rest.rotate_left(1);
        rest[REPAIR - 1] = 0;
        for (r, p) in rest.iter_mut().zip(poly) {
            *r ^= times(p, lead);
        }
    }
    rest
}

/// The bits of a code of 16 letters and digits.
fn codewords(code: &str) -> [u8; DATA] {
    let digits: Vec<u32> = code
        .bytes()
        .map(|c| ALPHABET.iter().position(|a| *a == c).unwrap_or(0))
        .map(|i| u32::try_from(i).unwrap_or(0))
        .collect();
    let mut bits: Vec<bool> = Vec::with_capacity(DATA * 8);
    let mut put = |value: u32, n: u32| bits.extend((0..n).rev().map(|i| value >> i & 1 == 1));
    put(0b0010, 4);
    put(u32::try_from(digits.len()).unwrap_or(0), 9);
    for pair in digits.chunks(2) {
        match pair {
            [a, b] => put(a * 45 + b, 11),
            [a] => put(*a, 6),
            _ => {}
        }
    }
    put(0, 4);
    let mut out = [0_u8; DATA];
    let filled = bits.len().div_ceil(8).min(DATA);
    for (i, bit) in bits.iter().take(DATA * 8).enumerate() {
        out[i / 8] |= u8::from(*bit) << (7 - i % 8);
    }
    for (i, word) in out.iter_mut().skip(filled).enumerate() {
        *word = if i % 2 == 0 { 0xEC } else { 0x11 };
    }
    out
}

/// Level Q with mask 0 (every second module, like a chess board).
const FORMAT: u32 = 0b011_0101_0101_1111;

/// Is it part of the fixed picture: the corners with their rims, the dotted lines and the format?
fn fixed(y: usize, x: usize) -> bool {
    let corner = (y < 9 && x < 9) || (y < 9 && x > 12) || (y > 12 && x < 9);
    corner || y == 6 || x == 6
}

fn finder(m: &mut Matrix, top: usize, left: usize) {
    for y in 0..7 {
        for x in 0..7 {
            let ring = y == 0 || y == 6 || x == 0 || x == 6;
            let middle = (2..5).contains(&y) && (2..5).contains(&x);
            m[top + y][left + x] = ring || middle;
        }
    }
}

/// The QR code of a ticket's code.
pub fn qr(code: &str) -> Matrix {
    let data = codewords(code);
    let words: Vec<u8> = data.iter().copied().chain(repair(&data)).collect();
    let mut m: Matrix = [[false; SIZE]; SIZE];
    finder(&mut m, 0, 0);
    finder(&mut m, 0, SIZE - 7);
    finder(&mut m, SIZE - 7, 0);
    for i in (8..13).step_by(2) {
        m[6][i] = true;
        m[i][6] = true;
    }
    m[13][8] = true;
    for i in 0..15 {
        let bit = FORMAT >> (14 - i) & 1 == 1;
        // Beside the corner at the top left, then split between the other two.
        match i {
            0..=5 => m[8][i] = bit,
            6 => m[8][7] = bit,
            7 => m[8][8] = bit,
            8 => m[7][8] = bit,
            _ => m[14 - i][8] = bit,
        }
        if i < 7 {
            m[SIZE - 1 - i][8] = bit;
        } else {
            m[8][SIZE - 15 + i] = bit;
        }
    }
    // Two columns at a time from the right, up and down in turns, around the fixed picture.
    let mut bits = words
        .iter()
        .flat_map(|w| (0..8).rev().map(move |i| w >> i & 1 == 1));
    for (turn, right) in [20, 18, 16, 14, 12, 10, 8, 5, 3, 1].into_iter().enumerate() {
        for step in 0..SIZE {
            let y = if turn % 2 == 0 { SIZE - 1 - step } else { step };
            for x in [right, right - 1] {
                if !fixed(y, x) {
                    m[y][x] = bits.next().unwrap_or(false) ^ ((y + x) % 2 == 0);
                }
            }
        }
    }
    m
}

/// Bits of a JPEG, the first one on the left; a full byte of ones gets a zero after it.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    word: u32,
    n: u32,
}

impl Bits {
    fn put(&mut self, value: u32, n: u32) {
        for i in (0..n).rev() {
            self.word = self.word << 1 | (value >> i & 1);
            self.n += 1;
            if self.n == 8 {
                let byte = u8::try_from(self.word & 0xFF).unwrap_or(0);
                self.out.push(byte);
                if byte == 0xFF {
                    self.out.push(0);
                }
                (self.word, self.n) = (0, 0);
            }
        }
    }
}

/// The picture as a JPEG, which is what a PDF takes: each module is one block of 8 by 8 pixels, all black or all white,
/// so a block is only its brightness. A white rim of four modules is part of it.
pub fn jpeg(m: &Matrix) -> (Vec<u8>, u32, u32) {
    const RIM: usize = 4;
    let side = SIZE + 2 * RIM;
    let px = side * 8;
    let size = u16::try_from(px).unwrap_or(0).to_be_bytes();
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
    out.extend([1_u8; 64]);
    out.extend([0xFF, 0xC0, 0, 17, 8, size[0], size[1], size[0], size[1], 3]);
    out.extend([1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]);
    // Brightness: the length 0 is written as 0 and the length 11 as 10. The rest of a block: it ends, as 0.
    out.extend([0xFF, 0xC4, 0, 21, 0x00, 1, 1]);
    out.extend([0_u8; 14]);
    out.extend([0, 11]);
    out.extend([0xFF, 0xC4, 0, 20, 0x10, 1]);
    out.extend([0_u8; 15]);
    out.push(0);
    out.extend([0xFF, 0xDA, 0, 12, 3, 1, 0, 2, 0, 3, 0, 0, 63, 0]);
    let mut bits = Bits::default();
    // Black is -1023 and white 1024, each written as the step from the block before. It starts in the middle, so every
    // step that is not 0 has 11 bits.
    let mut last = 0_i32;
    for y in 0..side {
        for x in 0..side {
            let inside = (RIM..RIM + SIZE).contains(&y) && (RIM..RIM + SIZE).contains(&x);
            let level = if inside && m[y - RIM][x - RIM] {
                -1023
            } else {
                1024
            };
            let step = level - last;
            last = level;
            if step == 0 {
                bits.put(0, 1);
            } else {
                bits.put(0b10, 2);
                let shown = if step > 0 { step } else { step + 2047 };
                bits.put(u32::try_from(shown).unwrap_or(0), 11);
            }
            // Nothing else in this block, and no colour: five times the code 0.
            bits.put(0, 5);
        }
    }
    bits.put(0x7F, 7);
    out.append(&mut bits.out);
    out.extend([0xFF, 0xD9]);
    let px = u32::try_from(px).unwrap_or(0);
    (out, px, px)
}

/// A code as people read it: `ABCD EFGH JKLM NPQR`.
pub fn spaced(code: &str) -> String {
    let parts: Vec<&str> = (0..code.len())
        .step_by(4)
        .filter_map(|i| code.get(i..(i + 4).min(code.len())))
        .collect();
    parts.join(" ")
}

/// The price with the tax in it and the tax number of the organization; empty without tax.
fn tax_line(setup: &Setup, b: &Booking) -> String {
    let taxed = notices::taxed(setup, b);
    if taxed.is_empty() {
        return taxed;
    }
    let price = setup.money(b.rec.v.cents("price"));
    let number = match setup.settings.tax.number.as_str() {
        "" => String::new(),
        n => format!(" {} number: {n}.", price::word(&setup.currency)),
    };
    format!(
        "Price for the booking {price}, {} {taxed}.{number}",
        price::word(&setup.currency)
    )
}

/// One page for each person of a booking.
pub fn pdf(setup: &Setup, b: &Booking) -> ApiResult<Vec<u8>> {
    let v = &b.rec.v;
    let zone = setup.zone_of(v.s("place"));
    let place = setup.place(v.s("place"));
    let total = b.detail.guests.len();
    let tax = tax_line(setup, b);
    let mut pdf = Pdf::new();
    for (i, g) in b.detail.guests.iter().enumerate() {
        if i > 0 {
            pdf.turn();
        }
        let name = if g.name.is_empty() {
            v.s("name")
        } else {
            &g.name
        };
        let mut lines = vec![
            (setup.name.clone(), true, 12.0),
            (v.s("what").to_owned(), true, 20.0),
            (v.s("ticketType").to_owned(), true, 14.0),
            (Setup::when(&zone, v.at("startsAt")), false, 12.0),
        ];
        if let Some(p) = place {
            lines.push((p.v.s("name").to_owned(), false, 12.0));
            lines.push((p.v.s("address").to_owned(), false, 11.0));
        }
        lines.push((format!("{name}   ({} of {total})", i + 1), true, 13.0));
        for (text, bold, size) in lines.into_iter().filter(|l| !l.0.is_empty()) {
            or_print(pdf.line(&text, bold, size), "ticket")?;
        }
        pdf.down(12.0);
        pdf.image(&jpeg(&qr(&g.code)));
        or_print(pdf.line(&spaced(&g.code), true, 12.0), "ticket")?;
        pdf.rule();
        let mut under = vec![format!(
            "Booking {}. Show this code at the door.",
            v.s("number")
        )];
        // The booking is paid once, so its price is on the first page only.
        if i == 0 && v.cents("price") > 0 {
            under.push(if tax.is_empty() {
                format!("Price: {}", setup.money(v.cents("price")))
            } else {
                tax.clone()
            });
            let fee = crate::notices::fee_in_price(setup, b);
            if !fee.is_empty() {
                under.push(format!("Cleaning fee: {fee}"));
            }
        }
        under.push(b.detail.prepare.clone());
        for text in under {
            or_print(pdf.line(&text, false, 10.0), "ticket")?;
        }
    }
    or_print(pdf.finish(v.s("number"), ""), "ticket")
}

/// The visit for a calendar program.
pub fn ics(setup: &Setup, b: &Booking) -> String {
    let gone = b.rec.v.s("status") == "cancelled";
    let mut visit = entry(setup, &b.rec, b.rec.v.s("what"));
    visit.push(format!(
        "STATUS:{}",
        if gone { "CANCELLED" } else { "CONFIRMED" }
    ));
    calendar(&[], [visit])
}

/// Every one of these events as a calendar people subscribe to: programs read its address again and again, so it is
/// always as it is now. `address` gives the page of an event. The link to join is not in it.
pub fn feed(setup: &Setup, events: &[Rec], address: impl Fn(&Rec) -> String) -> String {
    let about = [
        "METHOD:PUBLISH".to_owned(),
        format!("X-WR-CALNAME:{}", safe(&setup.name)),
        "REFRESH-INTERVAL;VALUE=DURATION:PT1H".to_owned(),
        "X-PUBLISHED-TTL:PT1H".to_owned(),
    ];
    let one = |e: &Rec| {
        let page = address(e);
        let text: String = e.v.s("description").chars().take(1000).collect();
        let mut lines = entry(setup, e, e.v.s("title"));
        lines.push(format!(
            "DESCRIPTION:{}",
            safe(format!("{text}\n\n{page}").trim())
        ));
        lines.push(format!("URL:{page}"));
        lines.push("STATUS:CONFIRMED".to_owned());
        lines
    };
    calendar(&about, events.iter().map(one))
}

/// A text as a calendar file takes it.
fn safe(t: &str) -> String {
    t.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\r', "")
        .replace('\n', "\\n")
}

/// What both a booking and an event say: when, where and what.
fn entry(setup: &Setup, rec: &Rec, what: &str) -> Vec<String> {
    let v = &rec.v;
    let at = |ms: i64| iso(ms).replace(['-', ':'], "");
    let place = setup.place(v.s("place")).map_or(String::new(), |p| {
        format!("{}, {}", p.v.s("name"), p.v.s("address"))
    });
    let end = v.at("endsAt").min(v.at("startsAt") + 14 * DAY);
    vec![
        format!("UID:{}@bookings", rec.id),
        format!("SEQUENCE:{}", rec.version),
        format!("DTSTAMP:{}", at(crate::cx::now())),
        format!("DTSTART:{}", at(v.at("startsAt"))),
        format!("DTEND:{}", at(end)),
        format!("SUMMARY:{}", safe(what)),
        format!("LOCATION:{}", safe(&place)),
    ]
}

/// A calendar file: `about` it, then each entry. Lines of more than 75 bytes go on in the next one, as the standard asks.
fn calendar(about: &[String], entries: impl IntoIterator<Item = Vec<String>>) -> String {
    let word = |t: &str| t.to_owned();
    let mut lines = vec![
        word("BEGIN:VCALENDAR"),
        word("VERSION:2.0"),
        word("PRODID:-//DashApp//Bookings//EN"),
    ];
    lines.extend_from_slice(about);
    for one in entries {
        lines.push(word("BEGIN:VEVENT"));
        lines.extend(one);
        lines.push(word("END:VEVENT"));
    }
    lines.push(word("END:VCALENDAR"));
    let mut out = String::new();
    for line in lines {
        let mut used = 0;
        for c in line.chars() {
            if used + c.len_utf8() > 74 {
                out += "\r\n ";
                used = 1;
            }
            out.push(c);
            used += c.len_utf8();
        }
        out += "\r\n";
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads a code back the way a scanner does: the mask off, the bits in their order, the letters.
    fn scan(m: &Matrix) -> String {
        let mut bits = Vec::new();
        let mut up = true;
        let mut right = 20_usize;
        loop {
            for step in 0..SIZE {
                let y = if up { SIZE - 1 - step } else { step };
                for x in [right, right - 1] {
                    if !fixed(y, x) {
                        bits.push(m[y][x] ^ ((y + x) % 2 == 0));
                    }
                }
            }
            up = !up;
            right = match right {
                1 => break,
                8 => 5,
                n => n - 2,
            };
        }
        assert_eq!(bits.len(), 26 * 8, "room for all codewords");
        let words: Vec<u8> = bits
            .chunks(8)
            .map(|b| b.iter().fold(0, |n, x| n << 1 | u8::from(*x)))
            .collect();
        let data: [u8; DATA] = words[..DATA].try_into().unwrap();
        assert_eq!(
            words[DATA..],
            repair(&data),
            "the repair words belong to the data"
        );
        let mut at = 13;
        let mut take = |n: usize| {
            let v = bits[at..at + n]
                .iter()
                .fold(0_usize, |v, b| v << 1 | usize::from(*b));
            at += n;
            v
        };
        let mut out = String::new();
        for _ in 0..8 {
            let pair = take(11);
            out.push(char::from(ALPHABET[pair / 45]));
            out.push(char::from(ALPHABET[pair % 45]));
        }
        out
    }

    #[test]
    fn counts_repair_words_like_the_standard() {
        // "HELLO WORLD" as version 1 with level Q, the example every description of QR codes uses.
        let data = [32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236];
        assert_eq!(codewords("HELLO WORLD"), data);
        assert_eq!(
            repair(&data),
            [168, 72, 22, 82, 217, 54, 156, 0, 46, 15, 180, 122, 16]
        );
    }

    #[test]
    fn a_ticket_can_be_read_back() {
        let code = crate::cx::code(16);
        let m = qr(&code);
        assert_eq!(scan(&m), code);
        for (y, x) in [(0, 0), (0, 14), (14, 0)] {
            assert!(
                m[y][x] && !m[y + 1][x + 1] && m[y + 3][x + 3],
                "a corner at {y},{x}"
            );
        }
        let left: u32 = (0..15)
            .map(|i| match i {
                0..=5 => m[8][i],
                6 => m[8][7],
                7 => m[8][8],
                8 => m[7][8],
                _ => m[14 - i][8],
            })
            .fold(0, |n, b| n << 1 | u32::from(b));
        assert_eq!(left, FORMAT);
        assert_eq!(spaced("ABCDEFGHJKLMNPQR"), "ABCD EFGH JKLM NPQR");
    }

    #[test]
    fn the_picture_is_a_jpeg() {
        let (bytes, w, h) = jpeg(&qr("ABCDEFGHJKLMNPQR"));
        assert_eq!((w, h), (232, 232));
        assert_eq!(portal_engine::pdf::colour_jpeg(&bytes), Some((232, 232)));
        assert!(bytes.ends_with(&[0xFF, 0xD9]));
    }
}
