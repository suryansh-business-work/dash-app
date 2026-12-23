//! What a video file says about itself, read from its bytes and never from its name: the kind of file, its length and
//! its picture size. MP4, QuickTime and M4V keep them in a `moov` box (found by walking the top-level boxes), WebM in
//! the `Info` and `Tracks` parts at its start. A phone that records upright stores the picture sideways and turns it
//! with a matrix: the size returned is the one people see.

/// The kinds of video file taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Mp4,
    Quicktime,
    Webm,
}

impl Kind {
    pub fn mime(self) -> &'static str {
        match self {
            Self::Mp4 => "video/mp4",
            Self::Quicktime => "video/quicktime",
            Self::Webm => "video/webm",
        }
    }

    pub fn of_mime(mime: &str) -> Option<Self> {
        [Self::Mp4, Self::Quicktime, Self::Webm]
            .into_iter()
            .find(|k| k.mime() == mime)
    }

    /// The file extensions that name this kind.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Mp4 => &["mp4", "m4v"],
            Self::Quicktime => &["mov"],
            Self::Webm => &["webm"],
        }
    }
}

/// The kind of a file from its first bytes.
pub fn kind_of(head: &[u8]) -> Option<Kind> {
    if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some(Kind::Webm);
    }
    if head.get(4..8)? != b"ftyp" {
        return None;
    }
    Some(if head.get(8..12) == Some(b"qt  ") {
        Kind::Quicktime
    } else {
        Kind::Mp4
    })
}

/// How long the video runs and how large its picture is, when the file says so.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Facts {
    pub seconds: Option<f64>,
    pub size: Option<(u32, u32)>,
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn be64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// What a box header says: (header length, whole length, type), for the bytes at the start of `b`; a whole length of 0
/// means "to the end of the file" and is `None`.
pub fn box_head(b: &[u8]) -> Option<(u64, Option<u64>, [u8; 4])> {
    let kind: [u8; 4] = b.get(4..8)?.try_into().ok()?;
    match be32(b, 0)? {
        0 => Some((8, None, kind)),
        1 => Some((16, Some(be64(b, 8)?), kind)),
        n => Some((8, Some(u64::from(n)), kind)),
    }
}

/// The boxes one after the other in `data`: (type, what is inside). A box cut short ends the walk.
fn boxes(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut at = 0_usize;
    while let Some((head, whole, kind)) = data.get(at..).and_then(box_head) {
        let rest = u64::try_from(data.len() - at).unwrap_or(0);
        let whole = whole.unwrap_or(rest);
        let (Ok(head), Ok(whole)) = (usize::try_from(head), usize::try_from(whole)) else {
            break;
        };
        if whole < head || whole > data.len() - at {
            break;
        }
        out.push((kind, &data[at + head..at + whole]));
        at += whole;
    }
    out
}

fn child<'a>(data: &'a [u8], kind: &[u8; 4]) -> Vec<&'a [u8]> {
    boxes(data)
        .into_iter()
        .filter(|(k, _)| k == kind)
        .map(|(_, d)| d)
        .collect()
}

/// A 16.16 fixed point number, as it is in the track header.
fn fixed(b: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The picture size of a track header; None for a track without a picture (sound).
fn track_size(tkhd: &[u8]) -> Option<(u32, u32)> {
    let (matrix, at) = if *tkhd.first()? == 1 {
        (52, 88)
    } else {
        (40, 76)
    };
    let (w, h) = (be32(tkhd, at)? >> 16, be32(tkhd, at + 4)? >> 16);
    if w == 0 || h == 0 {
        return None;
    }
    // The matrix turns the picture: a quarter turn swaps the sides.
    let (a, d) = (fixed(tkhd, matrix)?, fixed(tkhd, matrix + 16)?);
    Some(if a == 0 && d == 0 { (h, w) } else { (w, h) })
}

/// The length and picture size from the inside of a `moov` box.
pub fn moov_facts(moov: &[u8]) -> Facts {
    let seconds = child(moov, b"mvhd").first().and_then(|h| {
        let (scale, length) = if *h.first()? == 1 {
            (be32(h, 20)?, be64(h, 24)?)
        } else {
            (be32(h, 12)?, u64::from(be32(h, 16)?))
        };
        // A length of all ones is "not known".
        (scale > 0 && length != u64::MAX && length != u64::from(u32::MAX))
            .then(|| length as f64 / f64::from(scale))
    });
    let size = child(moov, b"trak")
        .into_iter()
        .flat_map(|t| child(t, b"tkhd"))
        .find_map(track_size);
    Facts { seconds, size }
}

// ---- WebM: EBML ----

/// An id with its marker bits, and the bytes it took.
fn ebml_id(b: &[u8]) -> Option<(u32, usize)> {
    let n = usize::try_from(b.first()?.leading_zeros()).ok()? + 1;
    if n > 4 {
        return None;
    }
    let id = b
        .get(..n)?
        .iter()
        .fold(0_u32, |a, x| (a << 8) | u32::from(*x));
    Some((id, n))
}

/// A size, and the bytes it took; None for "unknown size" (all ones).
fn ebml_size(b: &[u8]) -> Option<(Option<u64>, usize)> {
    let n = usize::try_from(b.first()?.leading_zeros()).ok()? + 1;
    if n > 8 {
        return None;
    }
    let bytes = b.get(..n)?;
    let first = u64::from(bytes[0]) & ((1 << (8 - n)) - 1);
    let value = bytes[1..]
        .iter()
        .fold(first, |a, x| (a << 8) | u64::from(*x));
    let ones = (1_u64 << (7 * n)) - 1;
    Some(((value != ones).then_some(value), n))
}

fn ebml_uint(b: &[u8]) -> u64 {
    b.iter().fold(0, |a, x| (a << 8) | u64::from(*x))
}

fn ebml_float(b: &[u8]) -> Option<f64> {
    match b.len() {
        4 => Some(f64::from(f32::from_be_bytes(b.try_into().ok()?))),
        8 => Some(f64::from_be_bytes(b.try_into().ok()?)),
        _ => None,
    }
}

const SEGMENT: u32 = 0x1853_8067;
const INFO: u32 = 0x1549_A966;
const TRACKS: u32 = 0x1654_AE6B;
const TRACK_ENTRY: u32 = 0xAE;
const VIDEO: u32 = 0xE0;
const SCALE: u32 = 0x2A_D7B1;
const DURATION: u32 = 0x4489;
const WIDTH: u32 = 0xB0;
const HEIGHT: u32 = 0xBA;

#[derive(Default)]
struct Ebml {
    scale: Option<u64>,
    duration: Option<f64>,
    width: Option<u32>,
    height: Option<u32>,
}

fn walk(data: &[u8], found: &mut Ebml) {
    let mut at = 0;
    while let Some(rest) = data.get(at..).filter(|r| !r.is_empty()) {
        let Some((id, a)) = ebml_id(rest) else { return };
        let Some((size, b)) = rest.get(a..).and_then(ebml_size) else {
            return;
        };
        let start = at + a + b;
        // An element that runs past what was read (or has no size) is entered as far as it goes.
        let end = size
            .and_then(|s| usize::try_from(s).ok())
            .and_then(|s| start.checked_add(s))
            .map_or(data.len(), |e| e.min(data.len()));
        let inner = &data[start.min(data.len())..end];
        match id {
            SEGMENT | INFO | TRACKS | TRACK_ENTRY | VIDEO => walk(inner, found),
            SCALE => found.scale = Some(ebml_uint(inner)),
            DURATION => found.duration = ebml_float(inner),
            WIDTH => found.width = u32::try_from(ebml_uint(inner)).ok(),
            HEIGHT => found.height = u32::try_from(ebml_uint(inner)).ok(),
            _ => {}
        }
        at = end;
    }
}

/// The length and picture size from the start of a WebM file (its first megabyte holds both).
pub fn webm_facts(start: &[u8]) -> Facts {
    let mut found = Ebml::default();
    walk(start, &mut found);
    let scale = found.scale.unwrap_or(1_000_000);
    let seconds = found
        .duration
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(|d| d * scale as f64 / 1e9);
    let size = found
        .width
        .zip(found.height)
        .filter(|(w, h)| *w > 0 && *h > 0);
    Facts { seconds, size }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn mp4_box(kind: &[u8; 4], inner: &[u8]) -> Vec<u8> {
        let mut out = u32::try_from(inner.len() + 8)
            .unwrap()
            .to_be_bytes()
            .to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(inner);
        out
    }

    fn mvhd(scale: u32, length: u32) -> Vec<u8> {
        let mut b = vec![0; 12];
        b.extend(scale.to_be_bytes());
        b.extend(length.to_be_bytes());
        mp4_box(b"mvhd", &b)
    }

    fn tkhd(w: u32, h: u32, turned: bool) -> Vec<u8> {
        let mut b = vec![0; 40];
        let (a, d) = if turned {
            (0_i32, 0_i32)
        } else {
            (0x1_0000, 0x1_0000)
        };
        for v in [
            a,
            if turned { 0x1_0000 } else { 0 },
            0,
            if turned { -0x1_0000 } else { 0 },
            d,
            0,
            0,
            0,
            0x4000_0000,
        ] {
            b.extend(v.to_be_bytes());
        }
        b.extend((w << 16).to_be_bytes());
        b.extend((h << 16).to_be_bytes());
        mp4_box(b"tkhd", &b)
    }

    /// A small MP4 file: ftyp, the media data and a moov that says 12.5 seconds and the given size.
    pub fn mp4(w: u32, h: u32, turned: bool) -> Vec<u8> {
        let sound = mp4_box(b"trak", &tkhd(0, 0, false));
        let picture = mp4_box(b"trak", &tkhd(w, h, turned));
        let mut moov = mvhd(1000, 12_500);
        moov.extend(sound);
        moov.extend(picture);
        let mut file = mp4_box(b"ftyp", b"isom\0\0\0\0isom");
        file.extend(mp4_box(b"mdat", &[7; 300]));
        file.extend(mp4_box(b"moov", &moov));
        file
    }

    fn element(id: &[u8], inner: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.push(0x80 | u8::try_from(inner.len()).unwrap());
        out.extend_from_slice(inner);
        out
    }

    /// A small WebM start: 8.5 seconds (a float in milliseconds) and a picture of the given size.
    pub fn webm(w: u16, h: u16) -> Vec<u8> {
        let duration = element(&[0x44, 0x89], &8500.0_f32.to_be_bytes());
        let info = element(&[0x15, 0x49, 0xA9, 0x66], &duration);
        let video = [
            element(&[0xB0], &w.to_be_bytes()),
            element(&[0xBA], &h.to_be_bytes()),
        ]
        .concat();
        let entry = element(&[0xAE], &element(&[0xE0], &video));
        let tracks = element(&[0x16, 0x54, 0xAE, 0x6B], &entry);
        let mut file = element(
            &[0x1A, 0x45, 0xDF, 0xA3],
            &[0x42, 0x82, 0x84, b'w', b'e', b'b', b'm'],
        );
        let segment = [info, tracks].concat();
        file.extend(element(&[0x18, 0x53, 0x80, 0x67], &segment));
        file
    }

    #[test]
    fn knows_the_kind_from_the_bytes() {
        assert_eq!(kind_of(&mp4(1, 1, false)), Some(Kind::Mp4));
        assert_eq!(
            kind_of(b"\0\0\0\x14ftypqt  \0\0\0\0"),
            Some(Kind::Quicktime)
        );
        assert_eq!(kind_of(&webm(1, 1)), Some(Kind::Webm));
        assert_eq!(kind_of(b"%PDF-1.7 and more"), None);
        assert_eq!(kind_of(b"abc"), None);
        assert_eq!(Kind::Mp4.mime(), "video/mp4");
        assert_eq!(Kind::Webm.extensions(), ["webm"]);
    }

    fn moov_of(file: &[u8]) -> &[u8] {
        boxes(file)
            .into_iter()
            .find(|(k, _)| k == b"moov")
            .unwrap()
            .1
    }

    #[test]
    fn reads_length_and_size_of_an_mp4() {
        let facts = moov_facts(moov_of(&mp4(1280, 720, false)));
        assert_eq!(
            facts,
            Facts {
                seconds: Some(12.5),
                size: Some((1280, 720))
            }
        );
    }

    #[test]
    fn a_turned_picture_is_read_as_people_see_it() {
        assert_eq!(
            moov_facts(moov_of(&mp4(1920, 1080, true))).size,
            Some((1080, 1920))
        );
    }

    #[test]
    fn long_boxes_and_cut_boxes_are_handled() {
        // A box with a 64-bit size, then one that runs to the end of the file, then a cut one.
        let mut big = 1_u32.to_be_bytes().to_vec();
        big.extend(b"free");
        big.extend(20_u64.to_be_bytes());
        big.extend([0; 4]);
        assert_eq!(box_head(&big), Some((16, Some(20), *b"free")));
        assert_eq!(
            box_head(&[0, 0, 0, 0, b'm', b'd', b'a', b't']),
            Some((8, None, *b"mdat"))
        );
        assert_eq!(box_head(b"abc"), None);
        let mut data = mp4_box(b"free", &[1, 2]);
        data.extend([0, 0, 0, 99, b'm', b'o', b'o', b'v']);
        assert_eq!(boxes(&data).len(), 1);
        assert_eq!(moov_facts(&[]), Facts::default());
        // A version 1 header with a 64-bit length.
        let mut v1 = vec![1_u8, 0, 0, 0];
        v1.extend([0; 16]);
        v1.extend(1000_u32.to_be_bytes());
        v1.extend(5000_u64.to_be_bytes());
        let moov = mp4_box(b"mvhd", &v1);
        assert_eq!(moov_facts(&moov).seconds, Some(5.0));
        // "Not known" lengths say nothing.
        let mut unknown = vec![0_u8; 12];
        unknown.extend(1000_u32.to_be_bytes());
        unknown.extend(u32::MAX.to_be_bytes());
        assert_eq!(moov_facts(&mp4_box(b"mvhd", &unknown)).seconds, None);
    }

    #[test]
    fn reads_length_and_size_of_a_webm() {
        let facts = webm_facts(&webm(640, 1136));
        assert_eq!(facts.size, Some((640, 1136)));
        assert!((facts.seconds.unwrap() - 8.5).abs() < 1e-6);
        // Cut short, without a length, with a size of nothing: nothing is invented.
        assert_eq!(webm_facts(&webm(640, 1136)[..14]), Facts::default());
        assert_eq!(webm_facts(&[]), Facts::default());
        assert_eq!(webm_facts(&[0x00]), Facts::default());
        assert_eq!(webm_facts(&webm(0, 0)).size, None);
        let unknown_size = [0x18, 0x53, 0x80, 0x67, 0xFF, 0xAE, 0x80];
        assert_eq!(webm_facts(&unknown_size), Facts::default());
    }

    #[test]
    fn reads_ebml_numbers() {
        assert_eq!(ebml_id(&[0x1A, 0x45, 0xDF, 0xA3]), Some((0x1A45_DFA3, 4)));
        assert_eq!(ebml_id(&[0x08]), None);
        assert_eq!(ebml_size(&[0x81]), Some((Some(1), 1)));
        assert_eq!(ebml_size(&[0x40, 0x02]), Some((Some(2), 2)));
        assert_eq!(ebml_size(&[0xFF]), Some((None, 1)));
        assert_eq!(ebml_size(&[0x00]), None);
        assert_eq!(ebml_float(&1.5_f64.to_be_bytes()), Some(1.5));
        assert_eq!(ebml_float(&[1, 2, 3]), None);
    }
}
