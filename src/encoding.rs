use encoding_rs::Encoding as InnerEncoding;
use lazy_static::lazy_static;
use std::collections::HashMap;

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// Character encoding of the data area of an ISO 2709 record.
///
/// - `Iso5426`: ISO 646 (G0) + ISO 5426 extended Latin (G1), the usual UNIMARC
///   set (100$a/26-29 = `0103`). Diacritics precede the base letter.
/// - `Marc8`: MARC-8 (ASCII + ANSEL extended Latin, plus the subscript, superscript
///   and Greek symbol sets reached by escape sequences). Diacritics precede the base letter.
///   Other MARC-8 sets (Cyrillic, Greek, Hebrew, Arabic, CJK) decode to U+FFFD.
#[derive(Clone, Copy, Debug)]
pub enum Encoding {
    Utf8,
    Marc8,
    Iso5426,
    Other(&'static InnerEncoding),
}

impl Encoding {
    pub fn decode<'a>(&self, bytes: &'a [u8]) -> Result<std::borrow::Cow<'a, str>, crate::MarcError> {
        match self {
            Encoding::Utf8 => std::str::from_utf8(bytes).map(std::borrow::Cow::Borrowed).map_err(|_| crate::MarcError::Encoding),
            Encoding::Marc8 => Ok(std::borrow::Cow::Owned(decode_marc8(bytes))),
            Encoding::Iso5426 => Ok(std::borrow::Cow::Owned(decode_iso5426(bytes))),
            Encoding::Other(enc) => {
                let (cow, _, had_errors) = enc.decode(bytes);
                if had_errors {
                    Err(crate::MarcError::Encoding)
                } else {
                    Ok(cow)
                }
            }
        }
    }

    pub fn encode(&self, text: &str) -> Result<Vec<u8>, crate::MarcError> {
        match self {
            Encoding::Utf8 => Ok(text.as_bytes().to_vec()),
            Encoding::Marc8 => encode_prefix_diacritics(text, &MARC8_FROM_UNICODE).map_err(|_| crate::MarcError::Encoding),
            Encoding::Iso5426 => encode_prefix_diacritics(text, &ISO5426_FROM_UNICODE).map_err(|_| crate::MarcError::Encoding),
            Encoding::Other(enc) => {
                let (cow, _, had_errors) = enc.encode(text);
                if had_errors {
                    Err(crate::MarcError::Encoding)
                } else {
                    Ok(cow.into_owned())
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Code tables
// ---------------------------------------------------------------------------

/// ISO 5426 G1 spacing characters (source: Index Data YAZ `codetables-iso5426.xml`, cross-checked with marc4j).
const ISO5426_SPACING: &[(u8, char)] = &[
    (0xA1, '\u{00A1}'), // ¡
    (0xA2, '\u{201E}'), // „
    (0xA3, '\u{00A3}'), // £
    (0xA4, '\u{0024}'), // $
    (0xA5, '\u{00A5}'), // ¥
    (0xA6, '\u{2020}'), // †
    (0xA7, '\u{00A7}'), // §
    (0xA8, '\u{2032}'), // ′
    (0xA9, '\u{2018}'), // ‘
    (0xAA, '\u{201C}'), // “
    (0xAB, '\u{00AB}'), // «
    (0xAC, '\u{266D}'), // ♭
    (0xAD, '\u{00A9}'), // ©
    (0xAE, '\u{2117}'), // ℗
    (0xAF, '\u{00AE}'), // ®
    (0xB0, '\u{02BB}'), // ʻ ayn
    (0xB1, '\u{02BC}'), // ʼ alif
    (0xB2, '\u{201A}'), // ‚
    (0xB6, '\u{2021}'), // ‡
    (0xB7, '\u{00B7}'), // ·
    (0xB8, '\u{2033}'), // ″
    (0xB9, '\u{2019}'), // ’
    (0xBA, '\u{201D}'), // ”
    (0xBB, '\u{00BB}'), // »
    (0xBC, '\u{266F}'), // ♯
    (0xBD, '\u{02B9}'), // ʹ
    (0xBE, '\u{02BA}'), // ʺ
    (0xBF, '\u{00BF}'), // ¿
    (0xE1, '\u{00C6}'), // Æ
    (0xE2, '\u{0110}'), // Đ
    (0xE6, '\u{0132}'), // Ĳ
    (0xE8, '\u{0141}'), // Ł
    (0xE9, '\u{00D8}'), // Ø
    (0xEA, '\u{0152}'), // Œ
    (0xEC, '\u{00DE}'), // Þ
    (0xF1, '\u{00E6}'), // æ
    (0xF2, '\u{0111}'), // đ
    (0xF3, '\u{00F0}'), // ð
    (0xF5, '\u{0131}'), // ı
    (0xF6, '\u{0133}'), // ĳ
    (0xF8, '\u{0142}'), // ł
    (0xF9, '\u{00F8}'), // ø
    (0xFA, '\u{0153}'), // œ
    (0xFB, '\u{00DF}'), // ß
    (0xFC, '\u{00FE}'), // þ
];

/// ISO 5426 non-spacing diacritics (0xC0-0xDF); they precede the base letter.
/// 0xDE / 0xDF (second halves of double marks) have no Unicode equivalent and are dropped.
/// When encoding, the diaeresis is written as 0xC8 (tréma), the first entry for U+0308.
const ISO5426_COMBINING: &[(u8, char)] = &[
    (0xC0, '\u{0309}'), // hook above
    (0xC1, '\u{0300}'), // grave
    (0xC2, '\u{0301}'), // acute
    (0xC3, '\u{0302}'), // circumflex
    (0xC4, '\u{0303}'), // tilde
    (0xC5, '\u{0304}'), // macron
    (0xC6, '\u{0306}'), // breve
    (0xC7, '\u{0307}'), // dot above
    (0xC8, '\u{0308}'), // diaeresis (tréma)
    (0xC9, '\u{0308}'), // umlaut
    (0xCA, '\u{030A}'), // ring above
    (0xCB, '\u{0315}'), // comma above right
    (0xCC, '\u{0313}'), // comma above
    (0xCD, '\u{030B}'), // double acute
    (0xCE, '\u{031B}'), // horn
    (0xCF, '\u{030C}'), // caron
    (0xD0, '\u{0327}'), // cedilla
    (0xD1, '\u{031C}'), // left half ring below
    (0xD2, '\u{0326}'), // comma below
    (0xD3, '\u{0328}'), // ogonek
    (0xD4, '\u{0325}'), // ring below
    (0xD5, '\u{032E}'), // breve below
    (0xD6, '\u{0323}'), // dot below
    (0xD7, '\u{0324}'), // diaeresis below
    (0xD8, '\u{0332}'), // low line
    (0xD9, '\u{0333}'), // double low line
    (0xDA, '\u{0329}'), // vertical line below
    (0xDB, '\u{032D}'), // circumflex below
    (0xDD, '\u{0360}'), // double tilde (first half)
];

/// MARC-8 ANSEL G1 spacing characters (source: LoC "Code Table Extended Latin (ANSEL)").
const ANSEL_SPACING: &[(u8, char)] = &[
    (0xA1, '\u{0141}'), // Ł
    (0xA2, '\u{00D8}'), // Ø
    (0xA3, '\u{0110}'), // Đ
    (0xA4, '\u{00DE}'), // Þ
    (0xA5, '\u{00C6}'), // Æ
    (0xA6, '\u{0152}'), // Œ
    (0xA7, '\u{02B9}'), // ʹ
    (0xA8, '\u{00B7}'), // ·
    (0xA9, '\u{266D}'), // ♭
    (0xAA, '\u{00AE}'), // ®
    (0xAB, '\u{00B1}'), // ±
    (0xAC, '\u{01A0}'), // Ơ
    (0xAD, '\u{01AF}'), // Ư
    (0xAE, '\u{02BC}'), // ʼ alif
    (0xB0, '\u{02BB}'), // ʻ ayn
    (0xB1, '\u{0142}'), // ł
    (0xB2, '\u{00F8}'), // ø
    (0xB3, '\u{0111}'), // đ
    (0xB4, '\u{00FE}'), // þ
    (0xB5, '\u{00E6}'), // æ
    (0xB6, '\u{0153}'), // œ
    (0xB7, '\u{02BA}'), // ʺ
    (0xB8, '\u{0131}'), // ı
    (0xB9, '\u{00A3}'), // £
    (0xBA, '\u{00F0}'), // ð
    (0xBC, '\u{01A1}'), // ơ
    (0xBD, '\u{01B0}'), // ư
    (0xC0, '\u{00B0}'), // °
    (0xC1, '\u{2113}'), // ℓ
    (0xC2, '\u{2117}'), // ℗
    (0xC3, '\u{00A9}'), // ©
    (0xC4, '\u{266F}'), // ♯
    (0xC5, '\u{00BF}'), // ¿
    (0xC6, '\u{00A1}'), // ¡
    (0xC7, '\u{00DF}'), // ß
    (0xC8, '\u{20AC}'), // €
];

/// MARC-8 ANSEL non-spacing diacritics (0xE0-0xFE); they precede the base letter.
/// 0xEC / 0xFB (second halves of the ligature / double tilde) are dropped: Unicode uses
/// a single spanning mark (U+0361 / U+0360) after the first letter.
const ANSEL_COMBINING: &[(u8, char)] = &[
    (0xE0, '\u{0309}'), // hook above
    (0xE1, '\u{0300}'), // grave
    (0xE2, '\u{0301}'), // acute
    (0xE3, '\u{0302}'), // circumflex
    (0xE4, '\u{0303}'), // tilde
    (0xE5, '\u{0304}'), // macron
    (0xE6, '\u{0306}'), // breve
    (0xE7, '\u{0307}'), // dot above
    (0xE8, '\u{0308}'), // umlaut, diaeresis
    (0xE9, '\u{030C}'), // caron
    (0xEA, '\u{030A}'), // ring above
    (0xEB, '\u{0361}'), // ligature (first half)
    (0xED, '\u{0315}'), // comma above right
    (0xEE, '\u{030B}'), // double acute
    (0xEF, '\u{0310}'), // candrabindu
    (0xF0, '\u{0327}'), // cedilla
    (0xF1, '\u{0328}'), // ogonek
    (0xF2, '\u{0323}'), // dot below
    (0xF3, '\u{0324}'), // diaeresis below
    (0xF4, '\u{0325}'), // ring below
    (0xF5, '\u{0333}'), // double low line
    (0xF6, '\u{0332}'), // low line
    (0xF7, '\u{0326}'), // comma below
    (0xF8, '\u{031C}'), // right cedilla
    (0xF9, '\u{032E}'), // breve below
    (0xFA, '\u{0360}'), // double tilde (first half)
    (0xFE, '\u{0313}'), // comma above
];

/// Second halves of double diacritics: consumed without output.
const ISO5426_DROPPED: &[u8] = &[0xDE, 0xDF];
const ANSEL_DROPPED: &[u8] = &[0xEC, 0xFB];

/// MARC-8 subscript set (ESC b).
const MARC8_SUBSCRIPT: &[(u8, char)] = &[
    (b'0', '\u{2080}'),
    (b'1', '\u{2081}'),
    (b'2', '\u{2082}'),
    (b'3', '\u{2083}'),
    (b'4', '\u{2084}'),
    (b'5', '\u{2085}'),
    (b'6', '\u{2086}'),
    (b'7', '\u{2087}'),
    (b'8', '\u{2088}'),
    (b'9', '\u{2089}'),
    (b'+', '\u{208A}'),
    (b'-', '\u{208B}'),
    (b'(', '\u{208D}'),
    (b')', '\u{208E}'),
];

/// MARC-8 superscript set (ESC p).
const MARC8_SUPERSCRIPT: &[(u8, char)] = &[
    (b'0', '\u{2070}'),
    (b'1', '\u{00B9}'),
    (b'2', '\u{00B2}'),
    (b'3', '\u{00B3}'),
    (b'4', '\u{2074}'),
    (b'5', '\u{2075}'),
    (b'6', '\u{2076}'),
    (b'7', '\u{2077}'),
    (b'8', '\u{2078}'),
    (b'9', '\u{2079}'),
    (b'+', '\u{207A}'),
    (b'-', '\u{207B}'),
    (b'(', '\u{207D}'),
    (b')', '\u{207E}'),
];

/// MARC-8 Greek symbol set (ESC g).
const MARC8_GREEK_SYMBOLS: &[(u8, char)] = &[(b'a', '\u{03B1}'), (b'b', '\u{03B2}'), (b'c', '\u{03B3}')];

fn lookup(table: &[(u8, char)], byte: u8) -> Option<char> {
    table.iter().find(|(b, _)| *b == byte).map(|(_, c)| *c)
}

/// Reverse table for encoding: first byte wins when several map to the same character.
fn reverse(tables: &[&[(u8, char)]]) -> HashMap<char, u8> {
    let mut m = HashMap::new();
    for table in tables {
        for (byte, ch) in table.iter() {
            m.entry(*ch).or_insert(*byte);
        }
    }
    m
}

lazy_static! {
    /// ISO 5426 byte (> 0x7F) to Unicode code point, spacing characters and diacritics.
    pub static ref ISO5426_CORRECT: HashMap<u32, u32> = ISO5426_SPACING
        .iter()
        .chain(ISO5426_COMBINING.iter())
        .map(|(b, c)| (*b as u32, *c as u32))
        .collect();

    static ref ISO5426_FROM_UNICODE: HashMap<char, u8> = reverse(&[ISO5426_SPACING, ISO5426_COMBINING]);
    static ref MARC8_FROM_UNICODE: HashMap<char, u8> = reverse(&[ANSEL_SPACING, ANSEL_COMBINING]);
}

// ---------------------------------------------------------------------------
// Decoding
// ---------------------------------------------------------------------------

/// Builds the output string: diacritics read before a letter are emitted after it (Unicode order).
struct PrefixDiacriticsOutput {
    out: String,
    pending: Vec<char>,
}

impl PrefixDiacriticsOutput {
    fn new(capacity: usize) -> Self {
        Self {
            out: String::with_capacity(capacity),
            pending: Vec::new(),
        }
    }

    fn mark(&mut self, mark: char) {
        self.pending.push(mark);
    }

    fn base(&mut self, ch: char) {
        self.out.push(ch);
        self.out.extend(self.pending.drain(..));
    }

    fn finish(mut self) -> String {
        // A trailing diacritic with no letter after it is kept as a bare mark.
        self.out.extend(self.pending.drain(..));
        self.out.nfc().collect()
    }
}

/// C1 range (0x80-0x9F) is not part of ISO 5426 / MARC-8; exports often leak
/// Windows-1252 punctuation there (e.g. 0x92 ’), so it is read leniently.
fn windows_1252_char(byte: u8) -> char {
    let (cow, _, _) = encoding_rs::WINDOWS_1252.decode(std::slice::from_ref(&byte));
    cow.chars().next().unwrap_or('\u{FFFD}')
}

/// Control characters kept in decoded text; other C0 controls are dropped.
fn is_kept_control(byte: u8) -> bool {
    matches!(byte, 0x09 | 0x0A | 0x0D)
}

/// Length of an ISO 2022 escape sequence starting at `bytes[0] == ESC`
/// (intermediate bytes 0x20-0x2F, then one final byte 0x30-0x7E).
fn escape_len(bytes: &[u8]) -> usize {
    let mut len = 1;
    while len < bytes.len() && (0x20..=0x2F).contains(&bytes[len]) {
        len += 1;
    }
    if len < bytes.len() && (0x30..=0x7E).contains(&bytes[len]) {
        len += 1;
    }
    len
}

fn decode_iso5426(data: &[u8]) -> String {
    let mut out = PrefixDiacriticsOutput::new(data.len());
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        match b {
            0x1B => {
                i += escape_len(&data[i..]);
                continue;
            }
            0x20..=0x7E => out.base(b as char),
            0x00..=0x1F | 0x7F => {
                if is_kept_control(b) {
                    out.base(b as char);
                }
            }
            0x80..=0x9F => out.base(windows_1252_char(b)),
            0xA0 => out.base('\u{00A0}'),
            _ if ISO5426_DROPPED.contains(&b) => {}
            _ => {
                if let Some(mark) = lookup(ISO5426_COMBINING, b) {
                    out.mark(mark);
                } else {
                    out.base(lookup(ISO5426_SPACING, b).unwrap_or('\u{FFFD}'));
                }
            }
        }
        i += 1;
    }
    out.finish()
}

/// Graphic set currently designated as G0 / G1 in a MARC-8 string.
#[derive(Clone, Copy, PartialEq)]
enum Marc8Set {
    Ascii,
    Ansel,
    Subscript,
    Superscript,
    GreekSymbols,
    /// A MARC-8 set this decoder does not map (Cyrillic, Greek, Hebrew, Arabic, CJK).
    Unsupported {
        multibyte: bool,
    },
}

/// Set designated by an escape sequence (ESC + intermediates + final).
/// Returns `(is_g1, set)`, or `None` for an unknown sequence (ignored).
fn marc8_designation(seq: &[u8]) -> Option<(bool, Marc8Set)> {
    match seq {
        [0x1B, b's'] | [0x1B, b'(', b'B'] | [0x1B, b',', b'B'] => Some((false, Marc8Set::Ascii)),
        [0x1B, b'b'] => Some((false, Marc8Set::Subscript)),
        [0x1B, b'p'] => Some((false, Marc8Set::Superscript)),
        [0x1B, b'g'] => Some((false, Marc8Set::GreekSymbols)),
        [0x1B, b'(', b'!', b'E'] | [0x1B, b',', b'!', b'E'] => Some((false, Marc8Set::Ansel)),
        [0x1B, b')', b'!', b'E'] | [0x1B, b'-', b'!', b'E'] => Some((true, Marc8Set::Ansel)),
        [0x1B, b'$', b'1'] | [0x1B, b'$', b',', b'1'] => Some((false, Marc8Set::Unsupported { multibyte: true })),
        [0x1B, b'$', b')', b'1'] | [0x1B, b'$', b'-', b'1'] => Some((true, Marc8Set::Unsupported { multibyte: true })),
        [0x1B, b'(' | b',', _] => Some((false, Marc8Set::Unsupported { multibyte: false })),
        [0x1B, b')' | b'-', _] => Some((true, Marc8Set::Unsupported { multibyte: false })),
        _ => None,
    }
}

fn decode_marc8(data: &[u8]) -> String {
    let mut out = PrefixDiacriticsOutput::new(data.len());
    let mut g0 = Marc8Set::Ascii;
    let mut g1 = Marc8Set::Ansel;
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        if b == 0x1B {
            let len = escape_len(&data[i..]);
            if let Some((is_g1, set)) = marc8_designation(&data[i..i + len]) {
                if is_g1 {
                    g1 = set;
                } else {
                    g0 = set;
                }
            }
            i += len;
            continue;
        }
        // Space is never replaced by an escape sequence, whatever set is designated.
        if b == 0x20 {
            out.base(' ');
            i += 1;
            continue;
        }
        let set = match b {
            0x21..=0x7E => g0,
            0xA1..=0xFE => g1,
            _ => {
                match b {
                    0x00..=0x1F | 0x7F if is_kept_control(b) => out.base(b as char),
                    0x88 | 0x89 => {} // non-sort begin / end
                    0x8D => out.base('\u{200D}'),
                    0x8E => out.base('\u{200C}'),
                    0x80..=0x9F => out.base(windows_1252_char(b)),
                    _ => {}
                }
                i += 1;
                continue;
            }
        };
        let low = b & 0x7F;
        match set {
            Marc8Set::Ascii => out.base(low as char),
            Marc8Set::Ansel => {
                let byte = low | 0x80;
                if ANSEL_DROPPED.contains(&byte) {
                } else if let Some(mark) = lookup(ANSEL_COMBINING, byte) {
                    out.mark(mark);
                } else {
                    out.base(lookup(ANSEL_SPACING, byte).unwrap_or('\u{FFFD}'));
                }
            }
            Marc8Set::Subscript => out.base(lookup(MARC8_SUBSCRIPT, low).unwrap_or(low as char)),
            Marc8Set::Superscript => out.base(lookup(MARC8_SUPERSCRIPT, low).unwrap_or(low as char)),
            Marc8Set::GreekSymbols => out.base(lookup(MARC8_GREEK_SYMBOLS, low).unwrap_or(low as char)),
            Marc8Set::Unsupported { multibyte } => {
                out.base('\u{FFFD}');
                if multibyte {
                    // EACC characters are three bytes long.
                    i += 2;
                }
            }
        }
        i += 1;
    }
    out.finish()
}

// ---------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------

/// Encode to a "diacritics before the letter" charset (ISO 5426, MARC-8 ANSEL).
fn encode_prefix_diacritics(text: &str, table: &HashMap<char, u8>) -> Result<Vec<u8>, String> {
    let mut result = Vec::with_capacity(text.len());
    let chars: Vec<char> = text.nfd().collect();
    let mut i = 0;
    while i < chars.len() {
        let base = chars[i];
        let mut end = i + 1;
        while end < chars.len() && is_combining_mark(chars[end]) {
            end += 1;
        }
        for &mark in &chars[i + 1..end] {
            let byte = table.get(&mark).ok_or_else(|| format!("Diacritic not supported: U+{:04X}", mark as u32))?;
            result.push(*byte);
        }
        let cp = base as u32;
        if cp <= 0x7E {
            result.push(cp as u8);
        } else if base == '\u{00A0}' {
            result.push(b' ');
        } else if let Some(&byte) = table.get(&base) {
            result.push(byte);
        } else {
            return Err(format!("Character not supported: {}", base));
        }
        i = end;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iso(bytes: &[u8]) -> String {
        Encoding::Iso5426.decode(bytes).unwrap().into_owned()
    }

    fn marc8(bytes: &[u8]) -> String {
        Encoding::Marc8.decode(bytes).unwrap().into_owned()
    }

    #[test]
    fn iso5426_french_diacritics() {
        // Bytes as found in BnF / Electre UNIMARC exports (100$a/26-29 = "0103").
        assert_eq!(iso(b"Fran\xD0cois"), "François");
        assert_eq!(iso(b"\xC2etude \xC1a l'\xC2ecole"), "étude à l'école");
        assert_eq!(iso(b"Rapha\xC8elle, No\xC9el, ma\xC3itre"), "Raphaëlle, Noël, maître");
        assert_eq!(iso(b"\xC2Ecole"), "École");
    }

    #[test]
    fn iso5426_spacing_characters() {
        assert_eq!(iso(b"\xABs\xFAur\xBB"), "«sœur»");
        assert_eq!(iso(b"\xEAuvre, \xE1sop, \xE8\xF3d\xFB"), "Œuvre, Æsop, Łðdß");
        assert_eq!(iso(b"l\xB9ami"), "l’ami");
        assert_eq!(iso(b"\xADEditions"), "©Editions");
    }

    #[test]
    fn iso5426_other_diacritics() {
        assert_eq!(iso(b"\xCFcesky"), "česky");
        assert_eq!(iso(b"Erd\xCDos"), "Erdős");
        assert_eq!(iso(b"\xD3a"), "ą");
        assert_eq!(iso(b"Iba\xC4nez"), "Ibañez");
        assert_eq!(iso(b"\xCAA"), "Å");
        assert_eq!(iso(b"\xD6t"), "ṭ");
    }

    #[test]
    fn iso5426_lenient_bytes() {
        // Windows-1252 apostrophe leaked into an ISO 5426 export.
        assert_eq!(iso(b"qu\x92il"), "qu’il");
        // Unassigned byte is visible instead of silently mangled.
        assert_eq!(iso(b"a\xE4b"), "a\u{FFFD}b");
        // Escape sequences are not text.
        assert_eq!(iso(b"a\x1B(Bb"), "ab");
    }

    #[test]
    fn iso5426_roundtrip() {
        for text in ["François, élève à l'École", "Œuvres complètes « Noël »", "Łódź, Erdős, česky", "l’été"] {
            let bytes = Encoding::Iso5426.encode(text).unwrap();
            assert_eq!(iso(&bytes), text, "roundtrip of {text}");
        }
        assert_eq!(Encoding::Iso5426.encode("ç").unwrap(), b"\xD0c");
        assert_eq!(Encoding::Iso5426.encode("ë").unwrap(), b"\xC8e");
        assert_eq!(Encoding::Iso5426.encode("œ").unwrap(), b"\xFA");
        assert!(Encoding::Iso5426.encode("Ω").is_err());
    }

    #[test]
    fn marc8_ansel() {
        assert_eq!(marc8(b"Fran\xF0cois"), "François");
        assert_eq!(marc8(b"\xE2etude \xE1a"), "étude à");
        assert_eq!(marc8(b"L\xE8owe, Bj\xE8orn"), "Löwe, Björn");
        assert_eq!(marc8(b"\xA1\xB2d\xC7"), "Łødß");
        assert_eq!(marc8(b"\xC3 2004"), "© 2004");
        assert_eq!(marc8(b"Espa\xE4na"), "España");
    }

    #[test]
    fn marc8_escape_sets() {
        assert_eq!(marc8(b"H\x1Bb2\x1BsO"), "H₂O");
        assert_eq!(marc8(b"m\x1Bp2\x1Bs"), "m²");
        assert_eq!(marc8(b"\x1Bga\x1Bs-rays"), "α-rays");
        // Unsupported set (basic Cyrillic): visible replacement, then back to ASCII.
        assert_eq!(marc8(b"\x1B(Nab\x1B(B ok"), "\u{FFFD}\u{FFFD} ok");
    }

    #[test]
    fn marc8_double_marks() {
        // Ligature halves EB/EC around "ts" → t + U+0361 + s.
        assert_eq!(marc8(b"\xEBt\xECs"), "t\u{0361}s");
    }

    #[test]
    fn marc8_roundtrip() {
        for text in ["François, élève à l'École", "Łódź, Björn, España", "© 2004 Œuvres"] {
            let bytes = Encoding::Marc8.encode(text).unwrap();
            assert_eq!(marc8(&bytes), text, "roundtrip of {text}");
        }
        assert_eq!(Encoding::Marc8.encode("é").unwrap(), b"\xE2e");
    }

    #[test]
    fn iso5426_table_has_no_ansel_positions() {
        // Regression: the table used to carry ANSEL positions (A1 = Ł, B6 = œ, C2 = acute…).
        assert_eq!(ISO5426_CORRECT.get(&0xA1), Some(&0x00A1));
        assert_eq!(ISO5426_CORRECT.get(&0xB6), Some(&0x2021));
        assert_eq!(ISO5426_CORRECT.get(&0xD0), Some(&0x0327));
        assert_eq!(ISO5426_CORRECT.get(&0xC9), Some(&0x0308));
        assert_eq!(ISO5426_CORRECT.get(&0xCF), Some(&0x030C));
    }
}
